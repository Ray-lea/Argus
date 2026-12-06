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

/// A hardware overlay contains only foreground ink. Changing a readout in
/// it leaves the scrolling sheets and the pixels they were blended over valid.
pub(super) struct Overlay {
    pub ink: scene_cache::Snapshot,
    bitmap: IDCompositionSurface,
    scratch: Option<ForegroundTexture>,
    pub(super) readouts: readout::Readouts,
}

impl Overlay {
    pub fn new(
        scene: &Scene,
        batches: &[PrimitiveBatch],
        bitmap: Option<&(FrameKey, IDCompositionSurface)>,
        readouts: readout::Readouts,
    ) -> Option<Self> {
        Some(Self {
            ink: scene_cache::Snapshot::new(scene, batches)?,
            bitmap: bitmap?.1.clone(),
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
                PrimitiveBatch::Quads(range) => layers += range.len(),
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
                .unwrap_or((foreground, Vec::new()));
        let ink = Snapshot::new(scene, &foreground)?;
        let dirty = match ink.repair(&overlay.ink, w, h, fresh)? {
            Repair::Unchanged => None,
            Repair::Region(rect) => Some(RECT {
                left: rect.left.max(bounds.left),
                top: rect.top.max(bounds.top),
                right: rect.right.min(bounds.right),
                bottom: rect.bottom.min(bounds.bottom),
            })
            .filter(|r| r.left < r.right && r.top < r.bottom),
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

impl DirectXRenderer {
    pub(super) fn patch_chart_overlay(
        &mut self,
        patch: &OverlayPatch,
        scene: &Scene,
        overlay: &mut Overlay,
    ) -> Result<()> {
        if diagnostics() {
            println!(
                "{{\"event\":\"gpu-chart-overlay-patch\",\"foregroundPixels\":{},\"backdropPixels\":{},\"readoutDots\":{}}}",
                patch.dirty.map_or(0, pixels),
                patch.backdrop.map_or(0, pixels),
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
            .or_else(|| charts.foreground.take().map(|(_, f)| f));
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
    let mut regions = Vec::new();
    for batch in moving {
        match batch {
            PrimitiveBatch::Quads(range) => regions.extend(range.clone().map(|i| {
                let q = &scene.quads[i];
                ((q.order, rank::QUAD, i), q.content_mask.bounds)
            })),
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
            // Subpixel glyphs need an opaque destination. Keep other primitive
            // types and non-solid fills on the regular presentation path.
            _ => return None,
        }
    }
    (plan.near.is_some() || plan.detached.is_some()).then(|| plan.finish(motion))
}

#[cfg(test)]
mod tests {
    use super::{Foreground, RECT, overlay_bounds};

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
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
    fn ink_drawn_after_a_moving_bar_at_its_order_stays_above_it() {
        use gpui::{Bounds, ContentMask, PrimitiveBatch, Quad, ScaledPixels, Scene, point, size};
        let bounds = |x, y, w, h| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        // Two batches handed in at one draw order, filled in by hand: the
        // later one is drawn above the other (`DrawStep`), as the scroll copy
        // compares them. Charts in use giving foreground and moving ink one
        // order is not established: a retained bar takes a layer of its own
        // (`paint_reserved_layer`), and a label painted over it a later order.
        let quad = |x, y, w, h| Quad {
            order: 1,
            bounds: bounds(x, y, w, h),
            content_mask: ContentMask {
                bounds: bounds(0., 0., 200., 100.),
            },
            background: gpui::white().into(),
            ..Default::default()
        };
        let mut scene = Scene::default();
        scene.quads = vec![quad(10., 10., 100., 20.), quad(20., 15., 30., 10.)];
        let (bar, label) = ([PrimitiveBatch::Quads(0..1)], [PrimitiveBatch::Quads(1..2)]);
        assert!(super::plan(&scene, &bar, &label, 200, 100).is_some());
        // Ink drawn before a moving bar it overlaps stays under it.
        assert!(super::plan(&scene, &label, &bar, 200, 100).is_none());
    }
}
