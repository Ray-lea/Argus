//! Keep ink over moving charts in a foreground texture. A separate island of
//! stationary ink can be copied from the frame already drawn for this scene.
use super::*;

#[derive(Default, Debug)]
pub(super) struct Foreground {
    pub near: Option<RECT>,
    pub detached: Option<RECT>,
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

fn intersection(a: RECT, b: RECT) -> Option<RECT> {
    frame_damage::overlaps(&a, &b).then_some(RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    })
}

fn baked_damage(baked: &[RECT], dirty: RECT) -> impl Iterator<Item = RECT> + '_ {
    baked.iter().filter_map(move |&r| intersection(dirty, r))
}

fn pixels(rect: RECT) -> u64 {
    (rect.right - rect.left) as u64 * (rect.bottom - rect.top) as u64
}

/// Give a moving tooltip room to cross nearby pixels on the same surface.
/// Keep the additional scratch and composition storage within one MiB.
fn overlay_bounds(ink: RECT, width: u32, height: u32) -> RECT {
    const CELL: i32 = 64;
    let padded = RECT {
        left: ink.left / CELL * CELL,
        top: ink.top / CELL * CELL,
        right: ((ink.right + CELL - 1) / CELL * CELL).min(width as i32),
        bottom: ((ink.bottom + CELL - 1) / CELL * CELL).min(height as i32),
    };
    if (pixels(padded) - pixels(ink)) * 8 <= 1 << 20 {
        padded
    } else {
        ink
    }
}

/// Changing a readout in a foreground overlay leaves the underlying
/// scrolling sheets and their backdrop valid.
pub(super) struct Overlay {
    pub ink: scene_cache::Snapshot,
    bitmap: IDCompositionSurface,
    /// WARP blends the ink outside the moving clips into the backdrop.
    baked: Vec<RECT>,
    scratch: Option<ForegroundTexture>,
    pub(super) readouts: readout::Readouts,
}

impl Overlay {
    pub fn new(
        scene: &Scene,
        batches: &[PrimitiveBatch],
        bitmap: Option<&(FrameKey, RECT, IDCompositionSurface)>,
        baked: Vec<RECT>,
        readouts: readout::Readouts,
    ) -> Option<Self> {
        Some(Self {
            ink: scene_cache::Snapshot::new(scene, batches)?,
            bitmap: bitmap?.2.clone(),
            baked,
            scratch: None,
            readouts,
        })
    }
}

pub(super) struct OverlayPatch {
    pub backdrop: Option<RECT>,
    pub prefix: Option<scene_cache::Snapshot>,
    pub ink: scene_cache::Snapshot,
    dirty: Option<RECT>,
    batches: Vec<PrimitiveBatch>,
    pub(super) dots: Vec<readout::Dot>,
}

impl OverlayPatch {
    fn rejected(reason: &'static str) -> Option<Self> {
        if diagnostics() {
            println!("{{\"event\":\"gpu-chart-overlay-reject\",\"reason\":\"{reason}\"}}");
        }
        None
    }

    pub fn plan(
        scene: &Scene,
        tree: &Tree,
        resources: &DirectXResources,
        key: FrameKey,
        fresh: &scene_cache::FreshTiles,
    ) -> Option<Self> {
        use scene_cache::{Repair, Snapshot};
        let overlay = tree.overlay.as_ref()?;
        let bounds = tree.overlay_bounds?;
        if resources.prefix_key != Some((tree.key.revision, tree.key.boundary, tree.key.opaque)) {
            return Self::rejected("prefix-key");
        }
        let (w, h) = key.size;
        let mut batches = split_batches(scene, Some(key.boundary.order));
        let end = batches
            .iter()
            .position(|b| key.boundary.starts_suffix(scene, b))?;
        let (moving, foreground) = separate_foreground(scene, batches.split_off(end));
        // Every animated primitive must still have a compatible layer. An
        // added image, or an atlas slot uploaded again, needs fresh sheets.
        let mut layers = 0;
        for batch in &moving {
            match batch {
                PrimitiveBatch::PolychromeSprites { range, .. } => {
                    if scene.polychrome_sprites[range.clone()]
                        .iter()
                        .any(|s| fresh.contains(&(s.tile.texture_id, s.tile.tile_id.0)))
                    {
                        return Self::rejected("fresh-image");
                    }
                    layers += range.len();
                }
                _ => return None,
            }
        }
        if layers != tree.layers.len() {
            return Self::rejected("layers");
        }
        let placement = plan(scene, &moving, &foreground, w, h)?;
        if placement.detached.is_some() || union(bounds, placement.near?) != bounds {
            return Self::rejected("placement");
        }
        let prefix = Snapshot::new(scene, &batches)?;
        let previous = resources.prefix_snapshot.as_ref()?;
        let backdrop = match prefix.repair(previous, w, h, fresh)? {
            Repair::Unchanged => None,
            // A plain prefix copy would erase foreground pixels already
            // blended into the backdrop. Reinstall the split tree instead.
            Repair::Region(_) if !overlay.baked.is_empty() => {
                return Self::rejected("split-prefix");
            }
            Repair::Region(rect)
                if backdrop_patch_clear(rect, &tree.clips, None)
                    || prefix.matches_in(previous, &tree.clips, w, h, fresh) =>
            {
                Some(rect)
            }
            _ => return Self::rejected("prefix-damage"),
        };
        let (foreground, dots) =
            readout::split(scene, &foreground, bounds, &overlay.readouts, fresh)
                .filter(|(_, dots)| {
                    dots.iter()
                        .all(|dot| backdrop_patch_clear(dot.rect, &overlay.baked, None))
                })
                .unwrap_or((foreground, Vec::new()));
        let ink = Snapshot::new(scene, &foreground)?;
        let dirty = match ink.repair(&overlay.ink, w, h, fresh)? {
            Repair::Unchanged => None,
            Repair::Region(rect) => intersection(rect, bounds),
        };
        Some(Self {
            backdrop,
            prefix: backdrop.map(|_| prefix),
            ink,
            dirty,
            batches: foreground,
            dots,
        })
    }
}

impl D3D11Renderer {
    pub(super) fn patch_chart_overlay(
        &mut self,
        patch: &OverlayPatch,
        scene: &Scene,
        overlay: &mut Overlay,
    ) -> Result<()> {
        if diagnostics() {
            println!(
                "{{\"event\":\"gpu-chart-overlay-patch\",\"foregroundPixels\":{},\"backdropPixels\":{},\"bakedPixels\":{},\"readoutDots\":{}}}",
                patch.dirty.map_or(0, pixels),
                patch.backdrop.map_or(0, pixels),
                patch.dirty.map_or(0, |r| baked_damage(&overlay.baked, r)
                    .map(pixels)
                    .sum::<u64>()),
                patch.dots.len(),
            );
        }
        let Some(dirty) = patch.dirty else {
            return Ok(());
        };
        let charts = &mut self
            .direct_composition
            .as_mut()
            .context("chart compositor")?
            .charts;
        let tree = charts.tree.as_mut().context("chart tree")?;
        let bounds = tree.overlay_bounds.context("chart foreground bounds")?;
        let bitmap = overlay.bitmap.clone();
        let scratch = overlay
            .scratch
            .take()
            .or_else(|| charts.foreground.take().map(|(_, _, f)| f));
        charts.foreground_overlay = None;
        // A moving dot often covers only a few hundred pixels. Upload just
        // the line, dot and other ink that can reach this piece of the overlay.
        let mut local = std::mem::take(&mut self.local);
        let painted = if scene_cache::local_scene(&mut local, scene, &patch.batches, &[dirty]) {
            let batches = local.batches().collect::<Vec<_>>();
            self.paint_foreground(&local, &batches, dirty, scratch, None)
        } else {
            self.paint_foreground(scene, &patch.batches, dirty, scratch, None)
        };
        self.local = local;
        let scratch = painted?;
        let target = RECT {
            left: dirty.left - bounds.left,
            top: dirty.top - bounds.top,
            right: dirty.right - bounds.left,
            bottom: dirty.bottom - bounds.top,
        };
        let source = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            right: (dirty.right - dirty.left) as u32,
            bottom: (dirty.bottom - dirty.top) as u32,
            back: 1,
        };
        let devices = self.devices.as_ref().context("chart foreground device")?;
        draw_surface(&bitmap, devices, Some(target), |texture, at| {
            unsafe {
                devices.device_context.CopySubresourceRegion(
                    texture,
                    0,
                    at.x as u32,
                    at.y as u32,
                    0,
                    &scratch.texture,
                    0,
                    Some(&source),
                );
            }
            Ok(())
        })?;
        // The tooltip can cross a chart edge. Draw its other half into
        // the backdrop from the same clean prefix used to install the tree.
        // The baked regions are already in the bitmap's handoff damage.
        for rect in baked_damage(&overlay.baked, dirty) {
            let charts = &self
                .direct_composition
                .as_ref()
                .context("chart compositor")?
                .charts;
            let prefix = self
                .resources
                .as_ref()
                .and_then(|r| r.prefix_view.as_ref())
                .context("chart prefix view")?;
            let output = charts.output.as_ref().context("chart backdrop output")?;
            charts.filter.as_ref().context("chart filter")?.foreground(
                &output.bitmap.surface,
                devices,
                prefix,
                &scratch.view,
                scratch.origin,
                rect,
            )?;
        }
        overlay.scratch = Some(scratch);
        Ok(())
    }
}

impl Foreground {
    pub(super) fn paint_bounds(
        &self,
        reuse_overlay: bool,
        width: u32,
        height: u32,
    ) -> Option<RECT> {
        let ink = self.near?;
        Some(if reuse_overlay && self.detached.is_none() {
            overlay_bounds(ink, width, height)
        } else {
            ink
        })
    }

    /// Separating a distant rectangle can make a hardware visual tree fit
    /// where the flat path previously used less process-local video memory.
    /// If a whole overlay already exceeds the available budget, admit the
    /// tree only when the original inline strips would also have fit. The
    /// distant ink is outside their clips, so the same scan serves both.
    pub(super) fn inline_admission(
        &self,
        charts: RECT,
        has_group: bool,
        available: u64,
    ) -> Option<ChartArea> {
        let whole = Some(union(self.near?, self.detached?));
        (ChartArea::new(charts, whole, true, false, has_group).bytes() > available)
            .then(|| ChartArea::new(charts, whole, false, false, has_group))
    }

    pub(super) fn copy_background(
        &self,
        bitmap: &WindowBitmap,
        devices: &DirectXRendererDevices,
        prefix: &ID3D11Texture2D,
        completed: Option<&ID3D11Texture2D>,
        mut damage: Option<Damage>,
    ) -> Result<()> {
        let island = match self.detached {
            Some(rect) => Some((rect, completed.context("completed chart frame")?)),
            None => None,
        };
        if let (Some(d), Some((rect, _))) = (&mut damage, island) {
            d.add(rect);
        }
        let rects = bitmap.partial(damage.as_ref());
        bitmap.trace_copy("tree", rects);
        if let Some(rects) = rects {
            for &rect in rects {
                bitmap.copy(devices, prefix, Some(rect), island)?;
            }
            Ok(())
        } else {
            bitmap.copy(devices, prefix, None, island)
        }
    }

    fn include(&mut self, ink: RECT, motion: RECT) {
        // Keep labels next to a narrow curve in the same chart band. Grouping
        // by two-dimensional overlap would put a label to its left in the
        // same distant rectangle as a notification below the table.
        let over_chart = if motion.right - motion.left >= motion.bottom - motion.top {
            ink.top < motion.bottom && motion.top < ink.bottom
        } else {
            ink.left < motion.right && motion.left < ink.right
        };
        let region = if over_chart {
            &mut self.near
        } else {
            &mut self.detached
        };
        *region = Some(region.map_or(ink, |r| union(r, ink)));
    }

    fn finish(mut self, motion: RECT) -> Self {
        let Some(far) = self.detached else {
            return self;
        };
        let overlaps_motion = frame_damage::overlaps(&far, &motion);
        let combined = self.near.map_or(far, |near| union(near, far));
        // Copying the rectangular island also copies any gaps in it. Never
        // bake moving pixels or ink to be blended by the foreground again.
        // Keep one surface when the empty gap saves less than the extra copy.
        if overlaps_motion
            || self.near.is_some_and(|near| {
                frame_damage::overlaps(&far, &near)
                    || pixels(combined) - pixels(near) <= pixels(far)
            })
        {
            self.near = Some(combined);
            self.detached = None;
        }
        self
    }
}

/// The pixels a quad leaves opaque in the layer, as two rectangles that can
/// overlap or be empty: a solid opaque fill covers the whole pixels inside
/// its bounds and mask, without the squares of its rounded corners. That is
/// the rows between the corners and the columns between them. The quad
/// shader antialiases the pixels its edge passes through and those in a
/// corner; a border blends over the fill and leaves its alpha.
fn opaque_rects(quad: &Quad, width: u32, height: u32) -> [RECT; 2] {
    if !quad.background.as_solid().is_some_and(|c| c.a >= 1.) {
        return Default::default();
    }
    let mask = clip(quad.content_mask.bounds, width, height);
    let part = |left: f32, top: f32, right: f32, bottom: f32| RECT {
        left: mask.left.max(left.ceil() as i32),
        top: mask.top.max(top.ceil() as i32),
        right: mask.right.min(right.floor() as i32),
        bottom: mask.bottom.min(bottom.floor() as i32),
    };
    let (bounds, radii) = (quad.bounds, quad.corner_radii);
    let (left, top) = (bounds.left().0, bounds.top().0);
    let (right, bottom) = (bounds.right().0, bounds.bottom().0);
    [
        part(
            left,
            top + radii.top_left.0.max(radii.top_right.0),
            right,
            bottom - radii.bottom_left.0.max(radii.bottom_right.0),
        ),
        part(
            left + radii.top_left.0.max(radii.bottom_left.0),
            top,
            right - radii.top_right.0.max(radii.bottom_right.0),
            bottom,
        ),
    ]
}

pub(super) fn plan(
    scene: &Scene,
    moving: &[PrimitiveBatch],
    foreground: &[PrimitiveBatch],
    width: u32,
    height: u32,
) -> Option<Foreground> {
    use scene_cache::{DrawStep, rank};
    if foreground.is_empty() {
        return Some(Foreground::default());
    }
    // What a subpixel glyph can lie on, gathered when there is one: the
    // opaque pixels of the foreground's quads, each with when it is drawn.
    let mut boxes = Vec::<(DrawStep, RECT)>::new();
    if foreground
        .iter()
        .any(|b| matches!(b, PrimitiveBatch::SubpixelSprites { .. }))
    {
        for batch in foreground {
            let PrimitiveBatch::Quads(range) = batch else {
                continue;
            };
            for i in range.clone() {
                let q = &scene.quads[i];
                let [rows, columns] = opaque_rects(q, width, height);
                for r in [Some(rows), (columns != rows).then_some(columns)] {
                    if let Some(r) = r.filter(|r| r.left < r.right && r.top < r.bottom) {
                        boxes.push(((q.order, rank::QUAD, i), r));
                    }
                }
            }
        }
    }
    // Neighbouring glyphs lie on one box: try the last that held one first.
    let mut held = 0;
    let mut regions = Vec::new();
    for batch in moving {
        match batch {
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                regions.extend(range.clone().map(|i| {
                    let s = &scene.polychrome_sprites[i];
                    ((s.order, rank::POLYCHROME, i), s.content_mask.bounds)
                }))
            }
            _ => return None,
        }
    }
    let motion = regions
        .iter()
        .map(|(_, b)| clip(*b, width, height))
        .filter(|r| r.left < r.right && r.top < r.bottom)
        .reduce(union)?;
    let mut plan = Foreground::default();
    // Foreground ink is composed above the moving ink: each must be drawn
    // after all it overlaps of that. Batches handed in at one draw order are
    // judged by when they are drawn (`DrawStep`), as the scroll copy judges
    // them; charts in use giving foreground and moving ink one order is not
    // established.
    let mut include =
        |step: DrawStep, bounds: Bounds<ScaledPixels>, mask: ContentMask<ScaledPixels>| {
            let bounds = bounds.intersect(&mask.bounds);
            if regions
                .iter()
                .any(|(other, region)| step < *other && !bounds.intersect(region).is_empty())
            {
                return None;
            }
            let r = clip(bounds, width, height);
            if r.left < r.right && r.top < r.bottom {
                plan.include(r, motion);
            }
            Some(())
        };
    for batch in foreground {
        match batch {
            PrimitiveBatch::Quads(range) => {
                for i in range.clone() {
                    let q = &scene.quads[i];
                    q.background.as_solid()?;
                    include((q.order, rank::QUAD, i), q.bounds, q.content_mask)?;
                }
            }
            PrimitiveBatch::Underlines(range) => {
                for i in range.clone() {
                    let u = &scene.underlines[i];
                    include((u.order, rank::UNDERLINE, i), u.bounds, u.content_mask)?;
                }
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                for i in range.clone() {
                    let s = &scene.monochrome_sprites[i];
                    include(
                        (s.order, rank::MONOCHROME, i),
                        scene_cache::glyph_bounds(s.bounds, s.transformation),
                        s.content_mask,
                    )?;
                }
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                for i in range.clone() {
                    let s = &scene.polychrome_sprites[i];
                    include((s.order, rank::POLYCHROME, i), s.bounds, s.content_mask)?;
                }
            }
            PrimitiveBatch::SubpixelSprites { range, .. } => {
                // A subpixel glyph blends each colour channel by a coverage
                // of its own and writes no alpha, and the layer has one alpha
                // for a pixel. Over opaque ink of the layer the glyph leaves
                // the colours of a complete paint, and the layer covers what
                // is under it: the text of a tooltip lies on its box so.
                for i in range.clone() {
                    let s = &scene.subpixel_sprites[i];
                    let step = (s.order, rank::SUBPIXEL, i);
                    let bounds = scene_cache::glyph_bounds(s.bounds, s.transformation);
                    let ink = clip(bounds.intersect(&s.content_mask.bounds), width, height);
                    if ink.left < ink.right && ink.top < ink.bottom {
                        let holds = |&(at, r): &(DrawStep, RECT)| {
                            at < step
                                && r.left <= ink.left
                                && r.top <= ink.top
                                && ink.right <= r.right
                                && ink.bottom <= r.bottom
                        };
                        if !boxes.get(held).is_some_and(holds) {
                            if let Some(found) = boxes.iter().position(holds) {
                                held = found;
                            } else {
                                // GPUI draws a box with a border or rounded
                                // corners as an interior and four strips
                                // around it (`Window::insert_quad`), and a
                                // glyph near the box's edge lies across them.
                                let mut bare = vec![ink];
                                for &(at, r) in &boxes {
                                    if at < step && !bare.is_empty() {
                                        bare = bare
                                            .into_iter()
                                            .flat_map(|piece| subtract_rect(piece, r))
                                            .collect();
                                    }
                                }
                                if !bare.is_empty() {
                                    if diagnostics() {
                                        println!(
                                            "{{\"event\":\"gpu-chart-foreground-subpixel\",\"ink\":[{},{},{},{}]}}",
                                            ink.left, ink.top, ink.right, ink.bottom
                                        );
                                    }
                                    return None;
                                }
                            }
                        }
                    }
                    include(step, bounds, s.content_mask)?;
                }
            }
            // Keep other primitive types and non-solid fills on the regular
            // presentation path.
            _ => return None,
        }
    }
    (plan.near.is_some() || plan.detached.is_some()).then(|| plan.finish(motion))
}

/// A chart that moves between paints and fills its clip.
#[cfg(test)]
pub(super) fn moving_chart(order: u32, bounds: Bounds<ScaledPixels>) -> PolychromeSprite {
    PolychromeSprite {
        order,
        pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
        grayscale: false.into(),
        coverage_tint: 0,
        opacity: 1.,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Default::default(),
        tile: AtlasTile {
            texture_id: AtlasTextureId {
                index: 0,
                kind: gpui::AtlasTextureKind::Polychrome,
            },
            tile_id: gpui::TileId(0),
            padding: 0,
            bounds: Default::default(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{Foreground, RECT, baked_damage, moving_chart, overlay_bounds};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn split_foreground_repairs_only_the_baked_part_of_a_tooltip() {
        let bounds = rect(0, 0, 200, 100);
        let clips = [rect(20, 30, 100, 90), rect(120, 30, 200, 90)];
        let (_, baked) = super::split_by_clips(bounds, &clips, 64).unwrap();
        let changes = |dirty| baked_damage(&baked, dirty).collect::<Vec<_>>();
        assert!(changes(clips[0]).is_empty());
        // Both corners are in charts, but the erased span crosses a gap.
        assert_eq!(changes(rect(95, 40, 125, 50)), [rect(100, 40, 120, 50)]);
        assert_eq!(changes(rect(120, 29, 140, 50)), [rect(120, 29, 140, 30)]);
    }

    #[test]
    fn overlay_room_follows_the_pointer_within_one_cell_and_stays_in_budget() {
        let ink = rect(135, 65, 341, 229);
        let moved = rect(143, 70, 350, 231);
        assert_eq!(
            overlay_bounds(ink, 370, 245),
            overlay_bounds(moved, 370, 245)
        );
        assert_eq!(overlay_bounds(ink, 370, 245), rect(128, 64, 370, 245));
        let tall = rect(63, 0, 129, 4000);
        assert_eq!(overlay_bounds(tall, 300, 4000), tall);
    }

    #[test]
    fn tray_notice_is_separate_from_overview_but_a_crossing_box_stays() {
        let charts = rect(224, 130, 3821, 307);
        let face = rect(19, 130, 3577, 319);
        let toast = rect(3240, 1966, 3810, 2100);
        let mut grouped = Foreground::default();
        grouped.include(rect(43, 154, 52, 163), charts);
        grouped.include(face, charts);
        grouped.include(toast, charts);
        let grouped = grouped.finish(charts);
        assert_eq!(grouped.near, Some(face));
        assert_eq!(grouped.detached, Some(toast));
        // Budget available after the 4K backdrop. Only the tighter adapter
        // has to qualify the inline strips before promoting the window.
        let backdrop = 3840 * 2160 * 4;
        assert!(
            grouped
                .inline_admission(charts, true, (250 << 20) - backdrop)
                .is_none()
        );
        let inline = grouped
            .inline_admission(charts, true, (125 << 20) - backdrop)
            .unwrap();
        assert!(inline.foreground_bytes > 28 << 20);
        // Two disconnected groups on either side of the charts can enclose
        // moving ink in their union. A rectangular copy would leave a ghost.
        let spans_charts = rect(300, 10, 400, 1000);
        let fallback = Foreground {
            near: Some(face),
            detached: Some(spans_charts),
        }
        .finish(charts);
        assert_eq!(fallback.detached, None);
        assert_eq!(fallback.near, Some(rect(19, 10, 3577, 1000)));
    }

    #[test]
    fn ink_drawn_after_a_moving_chart_at_its_order_stays_above_it() {
        use gpui::{
            Bounds, PolychromeSprite, PrimitiveBatch, Quad, ScaledPixels, Scene, point, size,
        };
        let bounds = |x, y, w, h| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        // Two batches handed in at one draw order, filled in by hand: the
        // later one is drawn above the other (`DrawStep`), as the scroll copy
        // compares them. Charts in use giving foreground and moving ink one
        // order is not established: a moving chart takes a layer of its own
        // (`paint_reserved_layer`), and an icon painted over it a later order.
        let image = |pad, bounds| PolychromeSprite {
            pad,
            ..moving_chart(1, bounds)
        };
        let mut scene = Scene::default();
        scene.polychrome_sprites = vec![
            image(
                PolychromeSprite::IN_SCENE_AREA_FILTER,
                bounds(10., 10., 100., 20.),
            ),
            image(0, bounds(20., 15., 30., 10.)),
        ];
        let batch = |range| PrimitiveBatch::PolychromeSprites {
            texture_id: scene.polychrome_sprites[0].tile.texture_id,
            range,
        };
        let (chart, icon) = ([batch(0..1)], [batch(1..2)]);
        assert!(super::plan(&scene, &chart, &icon, 200, 100).is_some());
        // Ink drawn before a moving chart it overlaps stays under it: an
        // earlier image, and any quad, which is drawn before the images.
        assert!(super::plan(&scene, &icon, &chart, 200, 100).is_none());
        let mask = scene.polychrome_sprites[1].content_mask;
        scene.quads = vec![Quad {
            order: 1,
            bounds: mask.bounds,
            content_mask: mask,
            background: gpui::white().into(),
            ..Default::default()
        }];
        assert!(super::plan(&scene, &chart, &[PrimitiveBatch::Quads(0..1)], 200, 100).is_none());
    }

    #[test]
    fn a_subpixel_glyph_stays_only_on_opaque_ink_of_the_layer() {
        use gpui::{
            AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds, ContentMask, Corners,
            PolychromeSprite, PrimitiveBatch, Quad, ScaledPixels, Scene, SubpixelSprite, TileId,
            TransformationMatrix, hsla, point, size,
        };
        let bounds = |x, y, w, h| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        let window = ContentMask {
            bounds: bounds(0., 0., 200., 100.),
        };
        let texture_id = AtlasTextureId {
            index: 0,
            kind: AtlasTextureKind::Subpixel,
        };
        // A moving chart, the quads of a tooltip's box drawn after it and one
        // glyph of the tooltip's text.
        let planned = |tooltip: Vec<Quad>, order, x, y| {
            let mut scene = Scene::default();
            let chart = PolychromeSprite {
                content_mask: window,
                ..moving_chart(1, bounds(10., 60., 100., 20.))
            };
            scene.polychrome_sprites = vec![chart];
            scene.quads = tooltip
                .into_iter()
                .map(|quad| Quad { order: 2, ..quad })
                .collect();
            let quads = scene.quads.len();
            scene.subpixel_sprites = vec![SubpixelSprite {
                order,
                pad: 0,
                tile: AtlasTile {
                    texture_id,
                    tile_id: TileId(0),
                    padding: 0,
                    bounds: Default::default(),
                },
                bounds: bounds(x, y, 8., 12.),
                content_mask: window,
                color: gpui::white(),
                transformation: TransformationMatrix::unit(),
            }];
            let text = PrimitiveBatch::SubpixelSprites {
                texture_id,
                range: 0..1,
            };
            let chart = [PrimitiveBatch::PolychromeSprites {
                texture_id: chart.tile.texture_id,
                range: 0..1,
            }];
            let foreground = [PrimitiveBatch::Quads(0..quads), text];
            super::plan(&scene, &chart, &foreground, 200, 100).is_some()
        };
        let tooltip = |alpha, left: f32, radius| Quad {
            bounds: bounds(left, 10., 100., 40.),
            content_mask: window,
            background: hsla(0., 0., 0.2, alpha).into(),
            corner_radii: Corners::all(ScaledPixels(radius)),
            ..Default::default()
        };
        assert!(planned(vec![tooltip(1., 20., 0.)], 2, 30., 20.));
        // Past the box's edge the glyph would blend with what the layer
        // covers, and a translucent box lets that through everywhere.
        assert!(!planned(vec![tooltip(1., 20., 0.)], 2, 115., 20.));
        assert!(!planned(vec![tooltip(0.9, 20., 0.)], 2, 30., 20.));
        // The box antialiases the pixels in a rounded corner and those its
        // edge passes through.
        assert!(!planned(vec![tooltip(1., 20., 6.)], 2, 21., 11.));
        assert!(planned(vec![tooltip(1., 20., 6.)], 2, 26., 11.));
        assert!(!planned(vec![tooltip(1., 20.5, 0.)], 2, 20., 20.));
        assert!(planned(vec![tooltip(1., 20.5, 0.)], 2, 21., 20.));
        // A box drawn after the glyph is not under it.
        assert!(!planned(vec![tooltip(1., 20., 0.)], 1, 30., 20.));
        // GPUI draws a rounded box as its interior and four strips of the
        // whole box, each in a mask of its own (`Window::insert_quad`). A
        // glyph across them is on opaque ink but for the corners.
        let split = |alpha| {
            let masked = |x, y, w, h, radius| Quad {
                content_mask: ContentMask {
                    bounds: bounds(x, y, w, h),
                },
                ..tooltip(alpha, 20., radius)
            };
            vec![
                masked(27., 13., 86., 34., 0.),
                masked(20., 10., 100., 3., 6.),
                masked(20., 47., 100., 3., 6.),
                masked(20., 13., 7., 34., 6.),
                masked(113., 13., 7., 34., 6.),
            ]
        };
        assert!(planned(split(1.), 2, 30., 20.));
        assert!(planned(split(1.), 2, 24., 20.));
        assert!(planned(split(1.), 2, 40., 11.));
        assert!(!planned(split(1.), 2, 21., 11.));
        assert!(!planned(split(0.9), 2, 24., 20.));
    }
}
