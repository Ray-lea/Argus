//! Compare the actual static draws across paints before repairing their cached pixels.
use super::*;

/// Atlas tiles uploaded since the last frame was drawn, by texture and tile
/// id. A removed tile's id goes to the next image of its size, so an
/// unchanged primitive can still draw other pixels when its tile is here.
pub(super) type FreshTiles = std::collections::HashSet<(AtlasTextureId, u32)>;

/// The bounds of a glyph drawn through `transformation`.
pub(super) fn glyph_bounds(
    bounds: Bounds<ScaledPixels>,
    transformation: TransformationMatrix,
) -> Bounds<ScaledPixels> {
    if transformation == TransformationMatrix::unit() {
        return bounds;
    }
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for (x, y) in [
        (bounds.left(), bounds.top()),
        (bounds.right(), bounds.top()),
        (bounds.left(), bounds.bottom()),
        (bounds.right(), bounds.bottom()),
    ] {
        let p = transformation.apply(point(gpui::px(x.0), gpui::px(y.0)));
        for (i, value) in [f32::from(p.x), f32::from(p.y)].into_iter().enumerate() {
            low[i] = low[i].min(value);
            high[i] = high[i].max(value);
        }
    }
    Bounds::from_corners(
        point(ScaledPixels(low[0]), ScaledPixels(low[1])),
        point(ScaledPixels(high[0]), ScaledPixels(high[1])),
    )
}

/// When a primitive is drawn: by draw order, then by kind, then by its place
/// in its kind's sorted list, as `BatchIterator` in gpui's scene.rs batches
/// them. Since GPUI 0.3.15 a primitive painted over another can share its
/// draw order when its kind is drawn later at one order
/// (`PrimitiveKind::max_shared_kind`): the order alone no longer tells which
/// of two overlapping primitives is drawn first.
pub(super) type DrawStep = (DrawOrder, u8, usize);

/// Where each kind of primitive comes among those drawn at one draw order:
/// its place in the declaration of `PrimitiveKind` in gpui's scene.rs, by
/// which `BatchIterator` sorts them. Paths, surfaces and native views never
/// compare here.
pub(super) mod rank {
    pub const SHADOW: u8 = 0;
    pub const QUAD: u8 = 1;
    pub const UNDERLINE: u8 = 3;
    pub const MONOCHROME: u8 = 4;
    pub const SUBPIXEL: u8 = 5;
    pub const POLYCHROME: u8 = 6;
}

/// A kind of primitive whose instances are compared across frames.
trait Ink: Copy + PartialEq {
    /// Where its kind comes at one draw order (`rank`).
    const KIND: u8;
    /// When it is drawn, at `index` in its kind's list.
    fn step(&self, index: usize) -> DrawStep {
        (self.order(), Self::KIND, index)
    }
    /// Where it can draw: its bounds within its mask.
    fn ink(&self) -> Bounds<ScaledPixels>;
    /// The atlas tile it shows.
    fn tile(&self) -> Option<&AtlasTile> {
        None
    }
    fn mask(&self) -> Bounds<ScaledPixels>;
    fn order(&self) -> DrawOrder;
    /// The same primitive moved by `by`, its mask too when `with_mask`;
    /// `None` when moving its bounds does not move its ink by `by`.
    fn shifted(&self, by: Point<ScaledPixels>, with_mask: bool) -> Option<Self>;
    fn bounds(&self) -> Bounds<ScaledPixels>;
    /// The same primitive within another mask.
    fn with_mask(&self, mask: Bounds<ScaledPixels>) -> Self;
    /// The same primitive within its ink: it draws the same pixels, since
    /// masks lie on whole device pixels and draws cover only their ink.
    /// Masks are snapped outward (`cover_bounds`), so an edge on a device
    /// pixel can land one pixel apart from frame to frame as a list moves:
    /// the clip of truncated text grows a pixel above or below its glyphs.
    /// Compared within their ink, those draws match.
    fn within_ink(&self) -> Self {
        self.with_mask(self.ink())
    }
    /// Largest corner radius and border width of a solid quad, and whether
    /// its interior is transparent.
    fn plain_fill(&self) -> Option<(f32, f32, bool)> {
        None
    }
}

/// The rows of the ordered dither a coverage image's ink is blended with
/// (`dithered_ink` in argus_sprites.hlsl): its pixels repeat only this far
/// apart.
const DITHER_ROWS: i32 = 256;

macro_rules! movable {
    () => {
        movable!(|_: &Self, _| true);
    };
    // `$moves`: whether its pixels move with its bounds, moved by `by`.
    ($moves:expr) => {
        fn mask(&self) -> Bounds<ScaledPixels> {
            self.content_mask.bounds
        }
        fn bounds(&self) -> Bounds<ScaledPixels> {
            self.bounds
        }
        fn with_mask(&self, mask: Bounds<ScaledPixels>) -> Self {
            let mut masked = *self;
            masked.content_mask.bounds = mask;
            masked
        }
        fn order(&self) -> DrawOrder {
            self.order
        }
        fn shifted(&self, by: Point<ScaledPixels>, with_mask: bool) -> Option<Self> {
            if !($moves)(self, by) {
                return None;
            }
            let mut moved = *self;
            moved.bounds.origin = moved.bounds.origin + by;
            if with_mask {
                moved.content_mask.bounds.origin = moved.content_mask.bounds.origin + by;
            }
            Some(moved)
        }
    };
}

macro_rules! movable_glyph {
    () => {
        fn mask(&self) -> Bounds<ScaledPixels> {
            self.content_mask.bounds
        }
        fn bounds(&self) -> Bounds<ScaledPixels> {
            self.bounds
        }
        fn with_mask(&self, mask: Bounds<ScaledPixels>) -> Self {
            let mut masked = *self;
            masked.content_mask.bounds = mask;
            masked
        }
        fn order(&self) -> DrawOrder {
            self.order
        }
        fn shifted(&self, by: Point<ScaledPixels>, with_mask: bool) -> Option<Self> {
            // A transformation turns or scales the move as well.
            if self.transformation != TransformationMatrix::unit() {
                return None;
            }
            let mut moved = *self;
            moved.bounds.origin = moved.bounds.origin + by;
            if with_mask {
                moved.content_mask.bounds.origin = moved.content_mask.bounds.origin + by;
            }
            Some(moved)
        }
    };
}

impl Ink for Quad {
    const KIND: u8 = rank::QUAD;
    fn ink(&self) -> Bounds<ScaledPixels> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
    // A gradient is dithered by screen position (`gradient_color`): moved,
    // it draws other pixels.
    movable!(|quad: &Self, _| quad.background.as_solid().is_some());
    fn plain_fill(&self) -> Option<(f32, f32, bool)> {
        let w = self.border_widths;
        let r = self.corner_radii;
        self.background.as_solid().map(|fill| {
            let corner = r
                .top_left
                .0
                .max(r.top_right.0)
                .max(r.bottom_left.0)
                .max(r.bottom_right.0);
            (
                corner,
                w.top.0.max(w.right.0).max(w.bottom.0).max(w.left.0),
                fill.a == 0.,
            )
        })
    }
}

impl Ink for Underline {
    const KIND: u8 = rank::UNDERLINE;
    fn ink(&self) -> Bounds<ScaledPixels> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
    movable!();
}

impl Ink for MonochromeSprite {
    const KIND: u8 = rank::MONOCHROME;
    fn ink(&self) -> Bounds<ScaledPixels> {
        glyph_bounds(self.bounds, self.transformation).intersect(&self.content_mask.bounds)
    }
    fn tile(&self) -> Option<&AtlasTile> {
        Some(&self.tile)
    }
    movable_glyph!();
}

impl Ink for SubpixelSprite {
    const KIND: u8 = rank::SUBPIXEL;
    fn ink(&self) -> Bounds<ScaledPixels> {
        glyph_bounds(self.bounds, self.transformation).intersect(&self.content_mask.bounds)
    }
    fn tile(&self) -> Option<&AtlasTile> {
        Some(&self.tile)
    }
    movable_glyph!();
}

impl Ink for PolychromeSprite {
    const KIND: u8 = rank::POLYCHROME;
    fn ink(&self) -> Bounds<ScaledPixels> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
    fn tile(&self) -> Option<&AtlasTile> {
        Some(&self.tile)
    }
    // A coverage image's ink is dithered by screen row: moved by other than
    // whole periods of the dither, it draws other pixels. Across columns its
    // pixels move.
    movable!(
        |image: &Self, by: Point<ScaledPixels>| image.coverage_tint == 0
            || (by.y.0 as i32).rem_euclid(DITHER_ROWS) == 0
    );
}

impl Ink for Shadow {
    const KIND: u8 = rank::SHADOW;
    fn ink(&self) -> Bounds<ScaledPixels> {
        self.bounds.intersect(&self.content_mask.bounds)
    }
    fn mask(&self) -> Bounds<ScaledPixels> {
        self.content_mask.bounds
    }
    fn order(&self) -> DrawOrder {
        self.order
    }
    fn bounds(&self) -> Bounds<ScaledPixels> {
        self.bounds
    }
    fn with_mask(&self, mask: Bounds<ScaledPixels>) -> Self {
        let mut masked = *self;
        masked.content_mask.bounds = mask;
        masked
    }
    fn shifted(&self, by: Point<ScaledPixels>, with_mask: bool) -> Option<Self> {
        let mut moved = *self;
        moved.bounds.origin = moved.bounds.origin + by;
        moved.shape_bounds.origin = moved.shape_bounds.origin + by;
        if with_mask {
            moved.content_mask.bounds.origin = moved.content_mask.bounds.origin + by;
        }
        Some(moved)
    }
}

/// The device pixels `ink` can touch, `None` when it has no area.
fn ink_rect(ink: Bounds<ScaledPixels>, width: u32, height: u32) -> Option<RECT> {
    let rect = RECT {
        left: ink.left().0.floor().clamp(0., width as f32) as i32,
        top: ink.top().0.floor().clamp(0., height as f32) as i32,
        right: ink.right().0.ceil().clamp(0., width as f32) as i32,
        bottom: ink.bottom().0.ceil().clamp(0., height as f32) as i32,
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

fn is_fresh<T: Ink>(item: &T, fresh: &FreshTiles) -> bool {
    item.tile()
        .is_some_and(|tile| fresh.contains(&(tile.texture_id, tile.tile_id.0)))
}

/// Puts into `local`, emptied first, the primitives of `batches` whose ink
/// can reach one of `rects`, in their order. Drawn under a scissor inside the
/// rects they give the same pixels as the complete scene: the rest cannot
/// touch them. False for paths and surfaces.
pub(super) fn local_scene(
    local: &mut Scene,
    scene: &Scene,
    batches: &[PrimitiveBatch],
    rects: &[RECT],
) -> bool {
    local.shadows.clear();
    local.quads.clear();
    local.underlines.clear();
    local.monochrome_sprites.clear();
    local.subpixel_sprites.clear();
    local.polychrome_sprites.clear();
    // Ink lies in both its bounds and its mask; two pixels of margin cover
    // the rounding out to whole pixels and the pixel to spare.
    let grown = rects
        .iter()
        .map(|r| {
            [
                r.left as f32 - 2.,
                r.top as f32 - 2.,
                r.right as f32 + 2.,
                r.bottom as f32 + 2.,
            ]
        })
        .collect::<Vec<_>>();
    let hull = grown.iter().fold(
        [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ],
        |a, r| {
            [
                a[0].min(r[0]),
                a[1].min(r[1]),
                a[2].max(r[2]),
                a[3].max(r[3]),
            ]
        },
    );
    let meets = |b: &Bounds<ScaledPixels>, r: &[f32; 4]| {
        b.origin.x.0 < r[2]
            && r[0] < b.origin.x.0 + b.size.width.0
            && b.origin.y.0 < r[3]
            && r[1] < b.origin.y.0 + b.size.height.0
    };
    let reaches = |b: &Bounds<ScaledPixels>| {
        meets(b, &hull) && (grown.len() == 1 || grown.iter().any(|r| meets(b, r)))
    };
    for batch in batches {
        match batch {
            PrimitiveBatch::Shadows(r) => local.shadows.extend(
                scene.shadows[r.clone()]
                    .iter()
                    .filter(|s| reaches(&s.content_mask.bounds) && reaches(&s.bounds)),
            ),
            PrimitiveBatch::Quads(r) => local.quads.extend(
                scene.quads[r.clone()]
                    .iter()
                    .filter(|q| reaches(&q.content_mask.bounds) && reaches(&q.bounds)),
            ),
            PrimitiveBatch::Underlines(r) => local.underlines.extend(
                scene.underlines[r.clone()]
                    .iter()
                    .filter(|u| reaches(&u.content_mask.bounds) && reaches(&u.bounds)),
            ),
            PrimitiveBatch::MonochromeSprites { range, .. } => local.monochrome_sprites.extend(
                scene.monochrome_sprites[range.clone()].iter().filter(|s| {
                    reaches(&s.content_mask.bounds)
                        && reaches(&glyph_bounds(s.bounds, s.transformation))
                }),
            ),
            PrimitiveBatch::SubpixelSprites { range, .. } => {
                local
                    .subpixel_sprites
                    .extend(scene.subpixel_sprites[range.clone()].iter().filter(|s| {
                        reaches(&s.content_mask.bounds)
                            && reaches(&glyph_bounds(s.bounds, s.transformation))
                    }))
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => local.polychrome_sprites.extend(
                scene.polychrome_sprites[range.clone()]
                    .iter()
                    .filter(|s| reaches(&s.content_mask.bounds) && reaches(&s.bounds)),
            ),
            _ => return false,
        }
    }
    true
}

/// Bitmask per batch (up to 8 scissor rectangles) indicating which `rects`
/// have at least one primitive in that batch reaching them.
pub(super) fn batch_rect_masks(
    scene: &Scene,
    batches: &[PrimitiveBatch],
    rects: &[RECT],
) -> Option<Vec<u8>> {
    if !(2..=8).contains(&rects.len()) {
        return None;
    }
    let mut grown = [[0.0f32; 4]; 8];
    for (dst, r) in grown.iter_mut().zip(rects) {
        *dst = [
            r.left as f32 - 2.,
            r.top as f32 - 2.,
            r.right as f32 + 2.,
            r.bottom as f32 + 2.,
        ];
    }
    let count = rects.len();
    let meets = |b: &Bounds<ScaledPixels>, r: &[f32; 4]| {
        b.origin.x.0 < r[2]
            && r[0] < b.origin.x.0 + b.size.width.0
            && b.origin.y.0 < r[3]
            && r[1] < b.origin.y.0 + b.size.height.0
    };
    let mask_of = |clip: &Bounds<ScaledPixels>, ink: &Bounds<ScaledPixels>| {
        let mut mask = 0u8;
        for (i, r) in grown[..count].iter().enumerate() {
            if meets(clip, r) && meets(ink, r) {
                mask |= 1u8 << i;
            }
        }
        mask
    };
    let all = ((1u16 << count) - 1) as u8;
    let mut masks = Vec::with_capacity(batches.len());
    for batch in batches {
        let mask = match batch {
            PrimitiveBatch::Shadows(r) => {
                let mut m = 0u8;
                for s in &scene.shadows[r.clone()] {
                    m |= mask_of(&s.content_mask.bounds, &s.bounds);
                    if m == all {
                        break;
                    }
                }
                m
            }
            PrimitiveBatch::Quads(r) => {
                let mut m = 0u8;
                for q in &scene.quads[r.clone()] {
                    m |= mask_of(&q.content_mask.bounds, &q.bounds);
                    if m == all {
                        break;
                    }
                }
                m
            }
            PrimitiveBatch::Underlines(r) => {
                let mut m = 0u8;
                for u in &scene.underlines[r.clone()] {
                    m |= mask_of(&u.content_mask.bounds, &u.bounds);
                    if m == all {
                        break;
                    }
                }
                m
            }
            PrimitiveBatch::MonochromeSprites { range, .. } => {
                let mut m = 0u8;
                for s in &scene.monochrome_sprites[range.clone()] {
                    m |= mask_of(
                        &s.content_mask.bounds,
                        &glyph_bounds(s.bounds, s.transformation),
                    );
                    if m == all {
                        break;
                    }
                }
                m
            }
            PrimitiveBatch::SubpixelSprites { range, .. } => {
                let mut m = 0u8;
                for s in &scene.subpixel_sprites[range.clone()] {
                    m |= mask_of(
                        &s.content_mask.bounds,
                        &glyph_bounds(s.bounds, s.transformation),
                    );
                    if m == all {
                        break;
                    }
                }
                m
            }
            PrimitiveBatch::PolychromeSprites { range, .. } => {
                let mut m = 0u8;
                for s in &scene.polychrome_sprites[range.clone()] {
                    m |= mask_of(&s.content_mask.bounds, &s.bounds);
                    if m == all {
                        break;
                    }
                }
                m
            }
            _ => all,
        };
        masks.push(mask);
    }
    Some(masks)
}

/// The ink of some batches of a scene, per kind of primitive in draw order.
/// Equal kinds draw the same pixels: their draw orders decide how the kinds
/// interleave, at one order in a fixed sequence (`DrawStep`).
#[derive(Clone, Default)]
pub(super) struct Snapshot {
    shadows: Vec<Shadow>,
    quads: Vec<Quad>,
    underlines: Vec<Underline>,
    mono: Vec<MonochromeSprite>,
    subpixel: Vec<SubpixelSprite>,
    images: Vec<PolychromeSprite>,
}

#[derive(Clone, Copy)]
pub(super) enum Repair {
    Unchanged,
    Region(RECT),
}

impl Snapshot {
    pub(super) fn stationary(scene: &Scene) -> Option<Self> {
        let (_, batches) = chart_composition::separate_foreground(scene, scene.batches().collect());
        Self::new(scene, &batches)
    }

    pub(super) fn new(scene: &Scene, batches: &[PrimitiveBatch]) -> Option<Self> {
        let mut snapshot = Self::default();
        snapshot.fill(scene, batches).then_some(snapshot)
    }

    /// Takes the ink of `batches` into the buffers of `self`. False for
    /// paths and external surfaces, which keep the complete paint
    /// path, and for scenes too large to compare.
    pub(super) fn fill(&mut self, scene: &Scene, batches: &[PrimitiveBatch]) -> bool {
        self.shadows.clear();
        self.quads.clear();
        self.underlines.clear();
        self.mono.clear();
        self.subpixel.clear();
        self.images.clear();
        // A few more glyphs in the last batch used to double a large
        // allocation in each recycled snapshot. Size the common large
        // buffers for these batches only, with room for changing counters.
        if self.subpixel.capacity() < scene.subpixel_sprites.len()
            || self.mono.capacity() < scene.monochrome_sprites.len()
            || self.quads.capacity() < scene.quads.len()
        {
            let (mut subpixel, mut mono, mut quads) = (0, 0, 0);
            for batch in batches {
                match batch {
                    PrimitiveBatch::SubpixelSprites { range, .. } => subpixel += range.len(),
                    PrimitiveBatch::MonochromeSprites { range, .. } => mono += range.len(),
                    PrimitiveBatch::Quads(range) => quads += range.len(),
                    _ => {}
                }
            }
            if subpixel + mono + quads > 20_000 {
                return false;
            }
            fn reserve<T>(items: &mut Vec<T>, count: usize) {
                if count > items.capacity() && count >= 64 {
                    items.reserve_exact(count + count / 8);
                }
            }
            reserve(&mut self.subpixel, subpixel);
            reserve(&mut self.mono, mono);
            reserve(&mut self.quads, quads);
        }
        for batch in batches {
            match batch {
                PrimitiveBatch::Shadows(r) => {
                    self.shadows.extend_from_slice(&scene.shadows[r.clone()])
                }
                PrimitiveBatch::Quads(r) => self.quads.extend_from_slice(&scene.quads[r.clone()]),
                PrimitiveBatch::Underlines(r) => self
                    .underlines
                    .extend_from_slice(&scene.underlines[r.clone()]),
                PrimitiveBatch::MonochromeSprites { range, .. } => self
                    .mono
                    .extend_from_slice(&scene.monochrome_sprites[range.clone()]),
                PrimitiveBatch::SubpixelSprites { range, .. } => self
                    .subpixel
                    .extend_from_slice(&scene.subpixel_sprites[range.clone()]),
                PrimitiveBatch::PolychromeSprites { range, .. } => self
                    .images
                    .extend_from_slice(&scene.polychrome_sprites[range.clone()]),
                _ => return false,
            }
        }
        self.shadows.len()
            + self.quads.len()
            + self.underlines.len()
            + self.mono.len()
            + self.subpixel.len()
            + self.images.len()
            <= 20_000
    }

    pub(super) fn matches(&self, other: &Self, fresh: &FreshTiles) -> bool {
        self.shadows == other.shadows
            && self.quads == other.quads
            && self.underlines == other.underlines
            && self.mono == other.mono
            && self.subpixel == other.subpixel
            && self.images == other.images
            && (fresh.is_empty()
                || !(self.mono.iter().any(|s| is_fresh(s, fresh))
                    || self.subpixel.iter().any(|s| is_fresh(s, fresh))
                    || self.images.iter().any(|s| is_fresh(s, fresh))))
    }

    /// Whether the sequence of draws in the protected chart clips is identical.
    /// Disjoint header and table changes can span a chart in their bounding box.
    pub(super) fn matches_in(
        &self,
        old: &Self,
        clips: &[RECT],
        width: u32,
        height: u32,
        fresh: &FreshTiles,
    ) -> bool {
        fn same<T: Ink>(
            new: &[T],
            old: &[T],
            clips: &[RECT],
            w: u32,
            h: u32,
            fresh: &FreshTiles,
        ) -> bool {
            let visible = |p: &&T| {
                ink_rect(p.ink(), w, h).is_some_and(|r| clips.iter().any(|clip| overlaps(&r, clip)))
            };
            let mut old = old.iter().filter(visible);
            new.iter()
                .filter(visible)
                .all(|p| old.next() == Some(p) && !is_fresh(p, fresh))
                && old.next().is_none()
        }
        macro_rules! unchanged {
            ($field:ident) => {
                same(&self.$field, &old.$field, clips, width, height, fresh)
            };
        }
        unchanged!(shadows)
            && unchanged!(quads)
            && unchanged!(underlines)
            && unchanged!(mono)
            && unchanged!(subpixel)
            && unchanged!(images)
    }

    fn changes(
        &self,
        previous: &Self,
        width: u32,
        height: u32,
        fresh: &FreshTiles,
        damage: &mut impl ChangedInk,
    ) {
        macro_rules! compare {
            ($field:ident) => {
                diff(&self.$field, &previous.$field, width, height, fresh, damage)
            };
        }
        compare!(shadows);
        compare!(quads);
        compare!(underlines);
        compare!(mono);
        compare!(subpixel);
        compare!(images);
    }

    pub(super) fn repair(
        &self,
        previous: &Self,
        width: u32,
        height: u32,
        fresh: &FreshTiles,
    ) -> Option<Repair> {
        let mut damage = None;
        self.changes(previous, width, height, fresh, &mut damage);
        match damage {
            None => Some(Repair::Unchanged),
            Some(r)
                if (r.right - r.left) as u64 * (r.bottom - r.top) as u64 * 4
                    < u64::from(width) * u64::from(height) * 3 =>
            {
                Some(Repair::Region(r))
            }
            _ => None,
        }
    }

    /// A header and a table can change together across an unchanged chart.
    /// After a complete repaint, keep just their changes for the other buffers.
    pub(super) fn sparse_changes(
        &self,
        previous: &Self,
        width: u32,
        height: u32,
        fresh: &FreshTiles,
    ) -> Option<Vec<RECT>> {
        let mut rects = Vec::with_capacity(4);
        self.changes(previous, width, height, fresh, &mut rects);
        let pixels: u64 = rects.iter().map(area).sum();
        (pixels > 0 && pixels * 4 < u64::from(width) * u64::from(height) * 3).then_some(rects)
    }

    /// What a frame must draw when the last frame's pixels inside `clip`,
    /// where a list scrolled by `by` whole device pixels, are copied there
    /// moved by `by`. Each primitive is matched with the last frame's, as it
    /// was or moved by `by`; whatever the copy cannot show is drawn. `None`
    /// when nothing of `clip` would be copied.
    #[cfg(test)]
    pub(super) fn scrolled(
        &self,
        previous: &Self,
        clip: RECT,
        by: (i32, i32),
        width: u32,
        height: u32,
        fresh: &FreshTiles,
    ) -> Option<Scrolled> {
        let mut scratch = ScrollScratch::default();
        self.scrolled_with_scratch(previous, clip, by, width, height, fresh, &mut scratch)
    }

    pub(super) fn scrolled_with_scratch(
        &self,
        previous: &Self,
        clip: RECT,
        by: (i32, i32),
        width: u32,
        height: u32,
        fresh: &FreshTiles,
        scratch: &mut ScrollScratch,
    ) -> Option<Scrolled> {
        let copied = RECT {
            left: clip.left.max(clip.left + by.0),
            top: clip.top.max(clip.top + by.1),
            right: clip.right.min(clip.right + by.0),
            bottom: clip.bottom.min(clip.bottom + by.1),
        };
        if copied.left >= copied.right || copied.top >= copied.bottom {
            return None;
        }
        scratch.fixed.clear();
        let mut pass = ScrollPass {
            clip,
            copied,
            by,
            width,
            height,
            fresh,
            damage: Vec::new(),
            scratch,
            first_moved: [(DrawOrder::MAX, u8::MAX, usize::MAX); 2],
            moved: 0,
        };
        // The strip that comes into view first: what lies in it then adds
        // no rectangle of its own when the damage is joined (`damage_passes`
        // gives up on too many).
        for piece in subtract_rect(clip, copied) {
            pass.include(piece);
        }
        pass.match_kind(&self.shadows, &previous.shadows);
        pass.match_kind(&self.quads, &previous.quads);
        pass.match_kind(&self.underlines, &previous.underlines);
        pass.match_kind(&self.mono, &previous.mono);
        pass.match_kind(&self.subpixel, &previous.subpixel);
        pass.match_kind(&self.images, &previous.images);
        // A fixed draw under the copied pixels must show the same one move
        // away: one color, without its edges or corners in `clip`, drawn
        // before all that moved, this frame and the last. Anything else there
        // is drawn again.
        let first_moved = pass.first_moved;
        for index in 0..pass.scratch.fixed.len() {
            let (steps, ink, interior) = pass.scratch.fixed[index];
            let below = steps[0] < first_moved[0] && steps[1] < first_moved[1];
            for rect in [ink, offset(ink, by)] {
                if let Some((uniform, transparent)) = interior
                    && (transparent || below)
                {
                    for edge in subtract_rect(rect, uniform) {
                        pass.include_copied(edge);
                    }
                } else {
                    pass.include_copied(rect);
                }
            }
        }
        Some(Scrolled {
            copied,
            damage: pass.damage,
            moved: pass.moved,
        })
    }
}

/// Reusable scratch allocations across scroll-copied frames.
#[derive(Default)]
pub(super) struct ScrollScratch {
    used: Vec<bool>,
    matches: Vec<Option<(usize, u8)>>,
    heads: gpui_util::collections::FxHashMap<u64, u32>,
    entries: Vec<(u32, u8, u32)>,
    /// Draws that stayed in place over the copied pixels: when they are
    /// drawn this frame and the last, their bounds, and the copied pixels
    /// where source and destination share one fill. A transparent interior
    /// is safe even above the moving rows.
    fixed: Vec<([DrawStep; 2], RECT, Option<(RECT, bool)>)>,
}

/// The plan for a frame that copies scrolled pixels (`Snapshot::scrolled`).
pub(super) struct Scrolled {
    /// Where the copied pixels land: the clip moved by the scroll, within it.
    pub copied: RECT,
    /// What must be drawn, in no particular order and possibly overlapping.
    pub damage: Vec<RECT>,
    /// The primitives the copy shows moved.
    pub moved: usize,
}

struct ScrollPass<'a> {
    clip: RECT,
    copied: RECT,
    by: (i32, i32),
    width: u32,
    height: u32,
    fresh: &'a FreshTiles,
    damage: Vec<RECT>,
    scratch: &'a mut ScrollScratch,
    /// When the first of the primitives that moved is drawn, this frame and
    /// the last.
    first_moved: [DrawStep; 2],
    moved: usize,
}

fn offset(rect: RECT, by: (i32, i32)) -> RECT {
    RECT {
        left: rect.left + by.0,
        top: rect.top + by.1,
        right: rect.right + by.0,
        bottom: rect.bottom + by.1,
    }
}

fn within(inner: RECT, outer: RECT) -> bool {
    inner.left >= outer.left
        && inner.top >= outer.top
        && inner.right <= outer.right
        && inner.bottom <= outer.bottom
}

/// The bytes of a primitive. The scene's primitives are `repr(C)` without
/// padding: they are uploaded to the GPU as these bytes.
fn bytes<T: Copy>(item: &T) -> &[u8] {
    // SAFETY: `T` is one of the scene's `repr(C)` primitive types, which have
    // no padding bytes, so every byte of the value is initialized.
    unsafe { std::slice::from_raw_parts((item as *const T).cast::<u8>(), size_of::<T>()) }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0u64;
    for chunk in bytes.chunks(8) {
        let mut word = [0u8; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        hash = (hash.rotate_left(5) ^ u64::from_le_bytes(word)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    hash
}

impl ScrollPass<'_> {
    fn include(&mut self, rect: RECT) {
        let rect = RECT {
            left: rect.left.max(0),
            top: rect.top.max(0),
            right: rect.right.min(self.width as i32),
            bottom: rect.bottom.min(self.height as i32),
        };
        if rect.left < rect.right && rect.top < rect.bottom {
            self.damage.push(rect);
        }
    }

    /// Includes the parts of `rect` the copy does not replace.
    fn include_uncopied(&mut self, rect: RECT) {
        for piece in subtract_rect(rect, self.copied) {
            self.include(piece);
        }
    }

    /// Includes the part of `rect` the copy covers.
    fn include_copied(&mut self, rect: RECT) {
        let c = self.copied;
        self.include(RECT {
            left: rect.left.max(c.left),
            top: rect.top.max(c.top),
            right: rect.right.min(c.right),
            bottom: rect.bottom.min(c.bottom),
        });
    }

    fn rect<T: Ink>(&self, item: &T) -> Option<RECT> {
        ink_rect(item.ink(), self.width, self.height)
    }

    /// Whether a fill with `corner` radii and a `border` shows its one
    /// color over every pixel of the clip: the clip stays a pixel clear of
    /// its edges, its border and the squares around its corners.
    fn uniform_over_clip<T: Ink>(&self, item: &T, corner: f32, border: f32) -> bool {
        let ink = item.ink();
        let edge = border.ceil() as i32 + 1;
        let inner = RECT {
            left: ink.left().0.ceil() as i32 + edge,
            top: ink.top().0.ceil() as i32 + edge,
            right: ink.right().0.floor() as i32 - edge,
            bottom: ink.bottom().0.floor() as i32 - edge,
        };
        let b = item.bounds();
        let reach = (corner + border).ceil() as i32 + 1;
        let (left, top) = (b.left().0.floor() as i32, b.top().0.floor() as i32);
        let (right, bottom) = (b.right().0.ceil() as i32, b.bottom().0.ceil() as i32);
        let square = |x: i32, y: i32| RECT {
            left: x,
            top: y,
            right: x + reach,
            bottom: y + reach,
        };
        within(self.clip, inner)
            && [
                square(left, top),
                square(right - reach, top),
                square(left, bottom - reach),
                square(right - reach, bottom - reach),
            ]
            .iter()
            .all(|corner| !overlaps(corner, &self.clip))
    }

    fn match_kind<T: Ink>(&mut self, now: &[T], old: &[T]) {
        if now.is_empty() && old.is_empty() {
            return;
        }
        let by = point(
            ScaledPixels(self.by.0 as f32),
            ScaledPixels(self.by.1 as f32),
        );
        let copied = Bounds::from_corners(
            point(
                ScaledPixels(self.copied.left as f32),
                ScaledPixels(self.copied.top as f32),
            ),
            point(
                ScaledPixels(self.copied.right as f32),
                ScaledPixels(self.copied.bottom as f32),
            ),
        );
        // Primitives compare within their ink (`Ink::within_ink`). One moved
        // into the copy compares with one now by their masks within the copy
        // only: there both show the same pixels, whether the mask moved
        // along, holds the whole clip or is cut by its edge. Elsewhere its
        // pixels are drawn (`scrolled`).
        let in_copy = |item: &T| {
            let item = item.within_ink();
            let mask = item.mask().intersect(&copied);
            (mask.size.width.0 > 0. && mask.size.height.0 > 0.).then(|| item.with_mask(mask))
        };
        // How an old primitive can appear now: in place (0) or moved (1).
        let form = |item: &T, kind: u8| match kind {
            0 => Some(item.within_ink()),
            _ => item.shifted(by, true).and_then(|moved| in_copy(&moved)),
        };
        self.scratch.used.clear();
        self.scratch.used.resize(old.len(), false);
        self.scratch.matches.clear();
        self.scratch.matches.resize(now.len(), None);
        let check = !self.fresh.is_empty();
        let fresh = |item: &T| check && is_fresh(item, self.fresh);
        // What each primitive now matches in the last frame, and how. A
        // scroll keeps the order of what it moves and of what stays, so the
        // match is most often the next unused primitive of the last frame, as
        // it was or moved: those few are compared directly first. When rows
        // scroll out of view (`> WINDOW` primitives skipped at once), a lazy
        // hash lookup finds the next surviving row and resyncs `next` to it so
        // the remaining moved primitives match linearly without hashing `now`.
        const WINDOW: usize = 8;
        const RESYNC_LIMIT: usize = 512;
        let mut next = 0;
        let mut indexed = false;
        {
            let used = &mut self.scratch.used;
            let matches = &mut self.scratch.matches;
            let heads = &mut self.scratch.heads;
            let entries = &mut self.scratch.entries;
            for (item, found) in now.iter().zip(matches.iter_mut()) {
                if fresh(item) {
                    continue;
                }
                let settled = item.within_ink();
                let own = bytes(&settled);
                let mut moved_own: Option<Option<T>> = None;
                for index in next..old.len().min(next + WINDOW) {
                    if used[index] {
                        continue;
                    }
                    let candidate = &old[index];
                    let kind = if form(candidate, 0).is_some_and(|seen| bytes(&seen) == own) {
                        Some(0)
                    } else {
                        let moved_own = moved_own.get_or_insert_with(|| in_copy(item));
                        moved_own
                            .as_ref()
                            .zip(form(candidate, 1))
                            .is_some_and(|(own, seen)| bytes(own) == bytes(&seen))
                            .then_some(1)
                    };
                    if let Some(kind) = kind {
                        used[index] = true;
                        *found = Some((index, kind));
                        next = index + 1;
                        break;
                    }
                }
                if found.is_some() {
                    continue;
                }
                if !indexed {
                    indexed = true;
                    heads.clear();
                    entries.clear();
                    // Reverse insertion order so singly-linked `heads` chains
                    // traverse ascending `old` indices, matching the two-pass scan.
                    for (index, old_item) in old.iter().enumerate().rev() {
                        if used[index] {
                            continue;
                        }
                        for kind in [1, 0] {
                            if let Some(seen) = form(old_item, kind) {
                                let key = hash_bytes(bytes(&seen));
                                let prev =
                                    heads.insert(key, entries.len() as u32).unwrap_or(u32::MAX);
                                entries.push((index as u32, kind, prev));
                            }
                        }
                    }
                }
                let moved_candidate = moved_own.unwrap_or_else(|| in_copy(item));
                for (kind, candidate_own) in [(0u8, Some(settled)), (1, moved_candidate)] {
                    let Some(candidate_own) = candidate_own else {
                        continue;
                    };
                    let own_bytes = bytes(&candidate_own);
                    let mut at = heads
                        .get(&hash_bytes(own_bytes))
                        .copied()
                        .unwrap_or(u32::MAX);
                    while at != u32::MAX {
                        let (index, entry, link) = entries[at as usize];
                        let index = index as usize;
                        if entry == kind
                            && !used[index]
                            && form(&old[index], kind).is_some_and(|seen| bytes(&seen) == own_bytes)
                        {
                            used[index] = true;
                            *found = Some((index, kind));
                            if kind == 1 && index > next && index <= next + RESYNC_LIMIT {
                                next = index + 1;
                            }
                            break;
                        }
                        at = link;
                    }
                    if found.is_some() {
                        break;
                    }
                }
            }
        }
        // Overlapping primitives of one kind may now share a draw order.
        // Damage a reordered match on both frames so the copied pixels cannot
        // retain its old stacking relative to items that crossed it.
        let mut next_ordered = 0;
        for (i, item) in now.iter().enumerate() {
            let found = self.scratch.matches[i].filter(|&(index, _)| {
                // Disjoint rows may be listed in a different order and still copy
                // exactly. Bound the overlap search if an entire grid was reordered.
                if index < next_ordered
                    && (next_ordered - index > 256
                        || old[index + 1..next_ordered].iter().any(|crossed| {
                            crossed.order() == item.order()
                                && crossed.ink().intersects(&old[index].ink())
                        }))
                {
                    self.scratch.used[index] = false;
                    false
                } else {
                    next_ordered = next_ordered.max(index + 1);
                    true
                }
            });
            let Some(rect) = self.rect(item) else {
                if let Some((index, _)) = found {
                    self.scratch.used[index] = true;
                }
                continue;
            };
            match found {
                Some((index, 0)) => {
                    self.scratch.used[index] = true;
                    // Over the copied pixels, or copied itself: one in the
                    // strip that comes into view has its old pixels copied
                    // next to it.
                    if overlaps(&rect, &self.copied)
                        || overlaps(&offset(rect, self.by), &self.copied)
                    {
                        let interior = item.plain_fill().map(|(corner, border, transparent)| {
                            let uniform = if self.uniform_over_clip(item, corner, border) {
                                self.copied
                            } else {
                                // A pane's separator or the workspace card can
                                // touch the clip. Only its edges change under
                                // a scroll when both pixels share the flat fill.
                                let ink = item.ink();
                                let inset = (corner + border).ceil() as i32 + 1;
                                let inner = RECT {
                                    left: ink.left().0.ceil() as i32 + inset,
                                    top: ink.top().0.ceil() as i32 + inset,
                                    right: ink.right().0.floor() as i32 - inset,
                                    bottom: ink.bottom().0.floor() as i32 - inset,
                                };
                                let source = offset(inner, self.by);
                                RECT {
                                    left: inner.left.max(source.left),
                                    top: inner.top.max(source.top),
                                    right: inner.right.min(source.right),
                                    bottom: inner.bottom.min(source.bottom),
                                }
                            };
                            (uniform, transparent)
                        });
                        let steps = [item.step(i), old[index].step(index)];
                        self.scratch.fixed.push((steps, rect, interior));
                    }
                }
                Some((index, _)) => {
                    self.scratch.used[index] = true;
                    self.moved += 1;
                    let steps = [item.step(i), old[index].step(index)];
                    for (first, step) in self.first_moved.iter_mut().zip(steps) {
                        *first = (*first).min(step);
                    }
                    // The copy brings it only from inside the clip to inside
                    // the clip; any part elsewhere is drawn in both places.
                    for piece in subtract_rect(rect, self.clip) {
                        self.include(piece);
                    }
                    if let Some(old_rect) = self.rect(&old[index]) {
                        self.include_uncopied(old_rect);
                    }
                }
                None => self.include(rect),
            }
        }
        for (index, item) in old.iter().enumerate() {
            if !self.scratch.used[index]
                && let Some(rect) = self.rect(item)
            {
                // Gone or changed: where it was, but for what the copy
                // replaces, and where the copy puts it.
                self.include_uncopied(rect);
                self.include_copied(offset(rect, self.by));
            }
        }
    }
}

fn sort_key<T: Ink>(item: &T) -> (DrawOrder, u32) {
    (item.order(), item.tile().map_or(0, |t| t.texture_id.index))
}

fn same_ink<T: Ink>(a: &T, b: &T, check: bool, fresh: &FreshTiles) -> bool {
    a == b && !(check && is_fresh(a, fresh))
}

/// Compares one `(order, texture_id)` run in monotonic paint order: trims the
/// unchanged prefix and suffix, then resyncs across local insertions/deletions
/// so an unchanged sibling region never shifts into `damage`.
fn diff_slice<T: Ink>(
    now: &[T],
    old: &[T],
    check: bool,
    fresh: &FreshTiles,
    include: &mut impl FnMut(&T),
) {
    let mut prefix = 0;
    let limit = now.len().min(old.len());
    while prefix < limit && same_ink(&now[prefix], &old[prefix], check, fresh) {
        prefix += 1;
    }
    let mut now_end = now.len();
    let mut old_end = old.len();
    while now_end > prefix
        && old_end > prefix
        && same_ink(&now[now_end - 1], &old[old_end - 1], check, fresh)
    {
        now_end -= 1;
        old_end -= 1;
    }
    let now = &now[prefix..now_end];
    let old = &old[prefix..old_end];
    const LOOKAHEAD: usize = 32;
    let mut i = 0;
    let mut j = 0;
    let mut misses = 0usize;
    while i < now.len() && j < old.len() {
        if same_ink(&now[i], &old[j], check, fresh) {
            i += 1;
            j += 1;
            misses = 0;
            continue;
        }
        // Decay the resync search window across consecutive mismatches so
        // localized insertions/deletions resync in O(1) while bulk changed
        // runs fall back to a linear scan instead of O(LOOKAHEAD * N).
        let window = LOOKAHEAD.checked_shr((misses / 2) as u32).unwrap_or(0);
        if window == 0 {
            include(&now[i]);
            include(&old[j]);
            i += 1;
            j += 1;
            continue;
        }
        let old_hit = (1..=window.min(old.len() - 1 - j))
            .find(|&k| same_ink(&now[i], &old[j + k], check, fresh));
        let now_limit = old_hit.map_or(window, |ko| ko - 1).min(now.len() - 1 - i);
        let now_hit = (1..=now_limit).find(|&k| same_ink(&now[i + k], &old[j], check, fresh));
        match (old_hit, now_hit) {
            (_, Some(kn)) => {
                now[i..i + kn].iter().for_each(&mut *include);
                i += kn + 1;
                j += 1;
                misses = 0;
            }
            (Some(ko), None) => {
                old[j..j + ko].iter().for_each(&mut *include);
                i += 1;
                j += ko + 1;
                misses = 0;
            }
            (None, None) => {
                include(&now[i]);
                include(&old[j]);
                i += 1;
                j += 1;
                misses += 1;
            }
        }
    }
    now[i..].iter().for_each(&mut *include);
    old[j..].iter().for_each(&mut *include);
}

fn area(r: &RECT) -> u64 {
    (r.right - r.left) as u64 * (r.bottom - r.top) as u64
}

fn joined(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

trait ChangedInk {
    fn include(&mut self, rect: RECT);
}

impl ChangedInk for Option<RECT> {
    fn include(&mut self, rect: RECT) {
        *self = Some(self.map_or(rect, |r| joined(r, rect)));
    }
}

impl ChangedInk for Vec<RECT> {
    fn include(&mut self, mut rect: RECT) {
        // Bound both the search per glyph and the number of copy commands.
        // Merge again after growing a region so copies stay disjoint.
        if self.len() == 4 {
            let closest = (0..4)
                .min_by_key(|&i| area(&joined(self[i], rect)) - area(&self[i]))
                .unwrap();
            rect = joined(self.swap_remove(closest), rect);
        }
        merge_damage(self, rect);
    }
}

/// Adds to `damage` where `now` and `old` differ: both places of a changed
/// primitive, and the primitives only one of them has, partitioned by the
/// scene's `(order, texture_id)` sort runs.
fn diff<T: Ink>(
    now: &[T],
    old: &[T],
    width: u32,
    height: u32,
    fresh: &FreshTiles,
    damage: &mut impl ChangedInk,
) {
    let mut include = |item: &T| {
        if let Some(rect) = ink_rect(item.ink(), width, height) {
            damage.include(rect);
        }
    };
    let check = !fresh.is_empty();
    let is_sorted = |items: &[T]| items.windows(2).all(|w| sort_key(&w[0]) <= sort_key(&w[1]));
    if !is_sorted(now) || !is_sorted(old) {
        diff_slice(now, old, check, fresh, &mut include);
        return;
    }
    let mut ni = 0;
    let mut oi = 0;
    while ni < now.len() && oi < old.len() {
        let nk = sort_key(&now[ni]);
        let ok = sort_key(&old[oi]);
        if nk < ok {
            let start = ni;
            ni += 1;
            while ni < now.len() && sort_key(&now[ni]) == nk {
                ni += 1;
            }
            now[start..ni].iter().for_each(&mut include);
        } else if ok < nk {
            let start = oi;
            oi += 1;
            while oi < old.len() && sort_key(&old[oi]) == ok {
                oi += 1;
            }
            old[start..oi].iter().for_each(&mut include);
        } else {
            let n_start = ni;
            ni += 1;
            while ni < now.len() && sort_key(&now[ni]) == nk {
                ni += 1;
            }
            let o_start = oi;
            oi += 1;
            while oi < old.len() && sort_key(&old[oi]) == ok {
                oi += 1;
            }
            diff_slice(
                &now[n_start..ni],
                &old[o_start..oi],
                check,
                fresh,
                &mut include,
            );
        }
    }
    now[ni..].iter().for_each(&mut include);
    old[oi..].iter().for_each(&mut include);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn quad(x: f32, y: f32) -> Quad {
        let bounds = Bounds::new(
            point(ScaledPixels(x), ScaledPixels(y)),
            size(ScaledPixels(20.), ScaledPixels(10.)),
        );
        Quad {
            bounds,
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(200.), ScaledPixels(100.)),
                ),
            },
            ..Default::default()
        }
    }

    #[::core::prelude::v1::test]
    fn distant_changes_cover_inserted_and_removed_pixels_without_copying_the_center() {
        let fresh = FreshTiles::default();
        let old = quads(vec![quad(1., 1.), quad(82., 47.), quad(179., 89.)]);
        let new = quads(vec![quad(9., 1.), quad(82., 47.), quad(159., 89.)]);
        assert!(new.repair(&old, 200, 100, &fresh).is_none());
        let rects = new.sparse_changes(&old, 200, 100, &fresh).unwrap();
        assert_eq!(rects.len(), 2);
        for (x, y) in [(1, 1), (28, 10), (159, 89), (198, 98)] {
            assert!(
                rects
                    .iter()
                    .any(|r| r.left <= x && x < r.right && r.top <= y && y < r.bottom)
            );
        }
        assert!(rects.iter().all(|r| r.bottom < 47 || r.top > 57));
    }

    #[::core::prelude::v1::test]
    fn scrolling_repaints_reordered_overlapping_quads() {
        let layers = |y, reverse| {
            let first = Quad {
                background: gpui::rgba(0xff0000ff).into(),
                ..quad(10., y)
            };
            let second = Quad {
                background: gpui::rgba(0x0000ffff).into(),
                ..first
            };
            quads(if reverse {
                vec![second, first]
            } else {
                vec![first, second]
            })
        };
        let clip = rect(0, 0, 100, 100);
        let plan = layers(30., true)
            .scrolled(
                &layers(40., false),
                clip,
                (0, -10),
                100,
                100,
                &FreshTiles::default(),
            )
            .expect("overlapping source and destination");
        assert!(
            plan.damage
                .iter()
                .any(|r| r.left <= 10 && r.top <= 30 && r.right >= 30 && r.bottom >= 40)
        );
    }

    fn quads(quads: Vec<Quad>) -> Snapshot {
        Snapshot {
            quads,
            ..Default::default()
        }
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[::core::prelude::v1::test]
    fn disjoint_prefix_changes_leave_the_chart_pixels_valid() {
        let chart = [rect(20, 35, 130, 60)];
        let fresh = FreshTiles::default();
        let original = quads(vec![quad(35., 5.), quad(50., 40.), quad(70., 75.)]);
        let moved = quads(vec![quad(45., 5.), quad(50., 40.), quad(75., 75.)]);
        assert!(matches!(moved.repair(&original, 200, 100, &fresh),
            Some(Repair::Region(bounds)) if overlaps(&bounds, &chart[0])));
        assert!(moved.matches_in(&original, &chart, 200, 100, &fresh));
        let changed = quads(vec![quad(45., 5.), quad(51., 40.), quad(75., 75.)]);
        assert!(!changed.matches_in(&original, &chart, 200, 100, &fresh));
    }

    /// Rows of a list in the clip (0, 20)–(200, 120), scrolled to `offset`,
    /// over a rounded card; each row its own color.
    fn list(offset: f32, card: Quad) -> Snapshot {
        let mask = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(20.)),
            size(ScaledPixels(200.), ScaledPixels(100.)),
        );
        let mut rows = vec![card];
        for index in 0..12 {
            let y = 20. + offset + index as f32 * 20.;
            rows.push(Quad {
                order: 2,
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(y)),
                    size(ScaledPixels(200.), ScaledPixels(20.)),
                ),
                content_mask: ContentMask { bounds: mask },
                background: hsla(index as f32 / 12., 0.5, 0.5, 1.).into(),
                ..Default::default()
            });
        }
        quads(rows)
    }

    fn card(corner: f32) -> Quad {
        Quad {
            order: 1,
            bounds: Bounds::new(
                point(ScaledPixels(-20.), ScaledPixels(0.)),
                size(ScaledPixels(240.), ScaledPixels(140.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(-100.), ScaledPixels(-100.)),
                    size(ScaledPixels(400.), ScaledPixels(400.)),
                ),
            },
            background: hsla(0., 0., 1., 0.04).into(),
            corner_radii: Corners::all(ScaledPixels(corner)),
            ..Default::default()
        }
    }

    fn drawn(plan: &Scrolled) -> Vec<RECT> {
        let mut damage = plan.damage.clone();
        damage.sort_by_key(|r| (r.top, r.left));
        damage.dedup_by(|a, b| a == b);
        damage
    }

    #[::core::prelude::v1::test]
    fn a_scrolled_list_draws_only_the_rows_that_came_into_view() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let before = list(0., card(8.));
        let after = list(-10., card(8.));
        let plan = after
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        assert_eq!(plan.copied, rect(0, 20, 200, 110));
        // The card's corners lie outside the clip: one color under the rows.
        assert_eq!(drawn(&plan), vec![rect(0, 110, 200, 120)]);
        assert!(plan.moved > 0);
        // Its corner reaching into the clip would show at a moved place.
        let near = card(30.);
        let plan = list(-10., near)
            .scrolled(&list(0., near), clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        assert!(drawn(&plan).len() > 1);
    }

    /// `list` with a label in each row, all at the card's draw order: since
    /// GPUI 0.3.15 a primitive painted over another shares its order when
    /// its kind is drawn later at one order (`PrimitiveKind::max_shared_kind`).
    fn shared_order_list(offset: f32) -> Snapshot {
        let mut snapshot = list(offset, card(8.));
        for quad in &mut snapshot.quads {
            quad.order = 1;
        }
        let mask = snapshot.quads[1].content_mask;
        snapshot.mono = (0..12u32)
            .map(|index| MonochromeSprite {
                order: 1,
                animation: Default::default(),
                tile: AtlasTile {
                    texture_id: AtlasTextureId {
                        index: 0,
                        kind: AtlasTextureKind::Monochrome,
                    },
                    tile_id: TileId(index),
                    padding: 0,
                    bounds: Bounds::new(
                        point(DevicePixels(0), DevicePixels(0)),
                        size(DevicePixels(140), DevicePixels(12)),
                    ),
                },
                bounds: Bounds::new(
                    point(
                        ScaledPixels(10.),
                        ScaledPixels(24. + offset + index as f32 * 20.),
                    ),
                    size(ScaledPixels(140.), ScaledPixels(12.)),
                ),
                content_mask: mask,
                color: gpui::white(),
                transformation: TransformationMatrix::unit(),
            })
            .collect();
        snapshot
    }

    #[::core::prelude::v1::test]
    fn rows_sharing_the_cards_draw_order_still_move_over_it() {
        // The card is drawn before its rows all the same: at one order by
        // kind, then in paint order (`DrawStep`).
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let plan = shared_order_list(-10.)
            .scrolled(&shared_order_list(0.), clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        let strip = rect(0, 110, 200, 120);
        assert!(
            drawn(&plan).iter().all(|r| within(*r, strip)),
            "{:?}",
            drawn(&plan)
        );
        assert!(plan.moved > 0);
    }

    #[::core::prelude::v1::test]
    fn a_fill_drawn_after_rows_at_their_order_is_drawn_again() {
        // A translucent pane painted over the rows at their draw order is
        // drawn after them: all of it over the copied pixels is drawn again,
        // as above them. A transparent one shows nothing to draw again.
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let center = rect(40, 50, 160, 90);
        let pane_rect = rect(0, 20, 200, 120);
        let mut pane = card(0.);
        pane.order = 1;
        pane.bounds = Bounds::from_corners(
            point(ScaledPixels(0.), ScaledPixels(20.)),
            point(ScaledPixels(200.), ScaledPixels(120.)),
        );
        for alpha in [0., 0.5] {
            pane.background = hsla(0., 0., 1., alpha).into();
            let mut before = shared_order_list(0.);
            before.quads.push(pane);
            let mut after = shared_order_list(-10.);
            after.quads.push(pane);
            let plan = after
                .scrolled(&before, clip, (0, -10), 300, 200, &none)
                .expect("copied pixels");
            if alpha == 0. {
                assert!(
                    !plan.damage.iter().any(|r| overlaps(r, &center)),
                    "{:?}",
                    drawn(&plan)
                );
                continue;
            }
            let over_copy = RECT {
                left: pane_rect.left.max(plan.copied.left),
                top: pane_rect.top.max(plan.copied.top),
                right: pane_rect.right.min(plan.copied.right),
                bottom: pane_rect.bottom.min(plan.copied.bottom),
            };
            assert_eq!(over_copy, rect(0, 20, 200, 110));
            assert!(covers(&plan.damage, over_copy), "{:?}", drawn(&plan));
        }
    }

    /// Whether the union of `rects` covers every pixel of `area`, however
    /// the damage is split: each cell between the rectangles' edges within
    /// `area` must lie inside one of them.
    fn covers(rects: &[RECT], area: RECT) -> bool {
        fn cuts(low: i32, high: i32, edges: impl Iterator<Item = i32>) -> Vec<i32> {
            let mut list: Vec<i32> = [low, high]
                .into_iter()
                .chain(edges.filter(|&edge| low < edge && edge < high))
                .collect();
            list.sort_unstable();
            list.dedup();
            list
        }
        let xs = cuts(
            area.left,
            area.right,
            rects.iter().flat_map(|r| [r.left, r.right]),
        );
        let ys = cuts(
            area.top,
            area.bottom,
            rects.iter().flat_map(|r| [r.top, r.bottom]),
        );
        xs.windows(2).all(|x| {
            ys.windows(2).all(|y| {
                rects
                    .iter()
                    .any(|r| r.left <= x[0] && x[1] <= r.right && r.top <= y[0] && y[1] <= r.bottom)
            })
        })
    }

    #[::core::prelude::v1::test]
    fn kinds_at_one_draw_order_are_batched_in_their_rank() {
        // `DrawStep` compares kinds by `rank`: `BatchIterator` must draw
        // them in that sequence at one order.
        let quad = Quad {
            order: 1,
            ..quad(0., 0.)
        };
        let (bounds, content_mask) = (quad.bounds, quad.content_mask);
        let sprite = coverage_image(0);
        let mut scene = Scene::default();
        scene.polychrome_sprites.push(sprite);
        scene.subpixel_sprites.push(SubpixelSprite {
            order: 1,
            pad: 0,
            tile: sprite.tile,
            bounds,
            content_mask,
            color: gpui::white(),
            transformation: TransformationMatrix::unit(),
        });
        scene.monochrome_sprites.push(MonochromeSprite {
            order: 1,
            animation: Default::default(),
            tile: sprite.tile,
            bounds,
            content_mask,
            color: gpui::white(),
            transformation: TransformationMatrix::unit(),
        });
        scene.underlines.push(Underline {
            order: 1,
            pad: 0,
            bounds,
            content_mask,
            color: gpui::white(),
            thickness: ScaledPixels(1.),
            wavy: false.into(),
        });
        scene.quads.push(quad);
        scene.shadows.push(Shadow {
            order: 1,
            blur_radius: ScaledPixels(2.),
            bounds,
            corner_radii: Corners::default(),
            content_mask,
            color: gpui::black(),
            shape_bounds: bounds,
            shape_corner_radii: Corners::default(),
            inset: false.into(),
            pad: 0,
        });
        let kinds = scene
            .batches()
            .map(|batch| match batch {
                PrimitiveBatch::Shadows(_) => Shadow::KIND,
                PrimitiveBatch::Quads(_) => Quad::KIND,
                PrimitiveBatch::Underlines(_) => Underline::KIND,
                PrimitiveBatch::MonochromeSprites { .. } => MonochromeSprite::KIND,
                PrimitiveBatch::SubpixelSprites { .. } => SubpixelSprite::KIND,
                PrimitiveBatch::PolychromeSprites { .. } => PolychromeSprite::KIND,
                _ => u8::MAX,
            })
            .collect::<Vec<_>>();
        assert_eq!(kinds.len(), 6, "{kinds:?}");
        assert!(kinds.windows(2).all(|pair| pair[0] < pair[1]), "{kinds:?}");
    }

    /// `list` with a label in each row, clipped to its text box within the
    /// list, which `reach` grows upward, as the snapped clip of truncated
    /// text does from one frame to the next.
    fn labeled_list(offset: f32, reach: impl Fn(usize) -> f32) -> Snapshot {
        let mut snapshot = list(offset, card(8.));
        for index in 0..12 {
            let y = 20. + offset + index as f32 * 20.;
            let top = (y + 3. - reach(index)).max(20.);
            let bottom = (y + 17.).min(120.);
            snapshot.quads.push(Quad {
                order: 3,
                bounds: Bounds::new(
                    point(ScaledPixels(10.), ScaledPixels(y + 4.)),
                    size(ScaledPixels(140.), ScaledPixels(12.)),
                ),
                content_mask: ContentMask {
                    bounds: Bounds::from_corners(
                        point(ScaledPixels(8.), ScaledPixels(top)),
                        point(ScaledPixels(152.), ScaledPixels(bottom.max(top))),
                    ),
                },
                background: gpui::white().into(),
                ..Default::default()
            });
        }
        snapshot
    }

    #[::core::prelude::v1::test]
    fn a_label_clip_that_moves_a_pixel_outside_its_text_still_matches() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let before = labeled_list(0., |_| 1.);
        let steady = labeled_list(-10., |_| 1.)
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        // Only the strip that came into view is drawn.
        let strip = rect(0, 110, 200, 120);
        assert!(
            drawn(&steady).iter().all(|r| within(*r, strip)),
            "{:?}",
            drawn(&steady)
        );
        // Every other clip a pixel taller, above the label: the same pixels.
        let jittered = labeled_list(-10., |index| if index % 2 == 0 { 2. } else { 1. })
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        assert_eq!(drawn(&jittered), drawn(&steady));
        assert_eq!(jittered.moved, steady.moved);
        // A clip that cuts into the label shows other pixels: drawn again.
        let cut = labeled_list(-10., |index| if index == 2 { -2. } else { 1. })
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        assert!(
            drawn(&cut)
                .iter()
                .any(|r| overlaps(r, &rect(10, 54, 150, 66))),
            "{:?}",
            drawn(&cut)
        );
    }

    #[::core::prelude::v1::test]
    fn rows_listed_in_another_order_match_as_rows_in_order_do() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let before = list(0., card(8.));
        let after = list(-10., card(8.));
        let in_order = after
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        // The same rows, listed back to front this frame: past the few
        // compared in order, each is found by its bytes.
        let mut reversed = after.clone();
        reversed.quads[1..].reverse();
        let plan = reversed
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        assert_eq!(plan.moved, in_order.moved);
        assert_eq!(drawn(&plan), drawn(&in_order));
    }

    #[::core::prelude::v1::test]
    fn a_fixed_pane_border_keeps_copied_rows_through_its_transparent_interior() {
        let clip = rect(0, 20, 200, 120);
        let center = rect(40, 50, 160, 90);
        let mut pane = card(8.);
        pane.order = 3;
        pane.bounds = Bounds::from_corners(
            point(ScaledPixels(0.), ScaledPixels(20.)),
            point(ScaledPixels(200.), ScaledPixels(120.)),
        );
        pane.border_widths.left = ScaledPixels(2.);
        pane.border_color = gpui::white();
        for (alpha, draws_center) in [(0., false), (0.5, true)] {
            pane.background = hsla(0., 0., 1., alpha).into();
            let mut before = list(0., card(0.));
            before.quads.push(pane);
            let mut after = list(-10., card(0.));
            after.quads.push(pane);
            let plan = after
                .scrolled(&before, clip, (0, -10), 300, 200, &FreshTiles::default())
                .unwrap();
            assert_eq!(
                plan.damage.iter().any(|r| overlaps(r, &center)),
                draws_center
            );
            assert!(
                plan.damage
                    .iter()
                    .any(|r| overlaps(r, &rect(0, 45, 2, 100)))
            );
        }
    }

    #[::core::prelude::v1::test]
    fn a_fixed_draw_in_the_strip_coming_into_view_is_drawn_where_its_copy_lands() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        // A divider fixed at the bottom of the list, in the strip the move
        // brings into view: the copy carries its old pixels to 105..110.
        let mut divider = card(0.);
        divider.order = 3;
        divider.bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(115.)),
            size(ScaledPixels(200.), ScaledPixels(5.)),
        );
        let mut before = list(0., card(8.));
        before.quads.push(divider);
        let mut after = list(-10., card(8.));
        after.quads.push(divider);
        let damage = drawn(
            &after
                .scrolled(&before, clip, (0, -10), 300, 200, &none)
                .expect("copied pixels"),
        );
        assert!(damage.contains(&rect(0, 105, 200, 110)), "{damage:?}");
    }

    #[::core::prelude::v1::test]
    fn a_gradient_does_not_move_with_its_bounds() {
        let by = point(ScaledPixels(0.), ScaledPixels(10.));
        let mut quad = card(0.);
        assert!(quad.shifted(by, true).is_some());
        // Dithered by screen position.
        quad.background = linear_gradient(
            90.,
            linear_color_stop(gpui::black(), 0.),
            linear_color_stop(gpui::white(), 1.),
        );
        assert!(quad.shifted(by, true).is_none());
    }

    fn coverage_image(tint: u32) -> PolychromeSprite {
        PolychromeSprite {
            order: 1,
            pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
            grayscale: false.into(),
            opacity: 1.,
            coverage_tint: tint,
            bounds: Bounds::new(
                point(ScaledPixels(12.), ScaledPixels(20.)),
                size(ScaledPixels(32.), ScaledPixels(24.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(128.), ScaledPixels(600.)),
                ),
            },
            corner_radii: Corners::default(),
            tile: AtlasTile {
                texture_id: AtlasTextureId {
                    index: 0,
                    kind: AtlasTextureKind::Coverage,
                },
                tile_id: TileId(0),
                padding: 0,
                bounds: Bounds::new(
                    point(DevicePixels(0), DevicePixels(0)),
                    size(DevicePixels(32), DevicePixels(24)),
                ),
            },
        }
    }

    #[::core::prelude::v1::test]
    fn vertically_copied_coverage_ink_uses_the_destination_row() {
        // A one-ink chart's ink is dithered by target row, over 256 rows
        // (`dithered_ink`): copied a row down, its pixels keep the row above's.
        let image = coverage_image(0xff404040);
        let mut moved = image;
        moved.bounds.origin.y += ScaledPixels(1.);
        let previous = Snapshot {
            images: vec![image],
            ..Default::default()
        };
        let current = Snapshot {
            images: vec![moved],
            ..Default::default()
        };
        // A rejected copy or a pass painting the sampled interior is correct.
        if let Some(plan) = current.scrolled(
            &previous,
            rect(0, 0, 128, 96),
            (0, 1),
            128,
            96,
            &FreshTiles::default(),
        ) {
            assert!(
                plan.damage
                    .iter()
                    .any(|r| r.left <= 24 && 24 < r.right && r.top <= 30 && 30 < r.bottom),
                "{:?}",
                drawn(&plan)
            );
        }
        // Across columns, by whole dither periods and without a tint, the
        // copy shows what a paint would.
        let shift = |x: f32, y: f32| point(ScaledPixels(x), ScaledPixels(y));
        for by in [shift(7., 0.), shift(-3., 256.), shift(0., -512.)] {
            assert!(image.shifted(by, true).is_some(), "{by:?}");
        }
        for by in [shift(0., 1.), shift(0., 255.), shift(5., -10.)] {
            assert!(image.shifted(by, true).is_none(), "{by:?}");
            assert!(coverage_image(0).shifted(by, true).is_some(), "{by:?}");
        }
    }

    #[::core::prelude::v1::test]
    fn a_changed_row_draws_where_it_is_and_where_the_copy_puts_its_old_pixels() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 200, 120);
        let before = list(0., card(8.));
        let mut after = list(-10., card(8.));
        // The row at 50..70 now (40..60 + 10 before the move) changes color.
        after.quads[3].background = hsla(0.9, 1., 0.5, 1.).into();
        let plan = after
            .scrolled(&before, clip, (0, -10), 300, 200, &none)
            .expect("copied pixels");
        let damage = drawn(&plan);
        assert!(damage.contains(&rect(0, 50, 200, 70)), "{damage:?}");
        assert!(damage.contains(&rect(0, 110, 200, 120)), "{damage:?}");
        // A fixed strip over the rows is drawn at both places.
        let mut strip = card(0.);
        strip.order = 3;
        strip.bounds = Bounds::new(
            point(ScaledPixels(190.), ScaledPixels(20.)),
            size(ScaledPixels(10.), ScaledPixels(30.)),
        );
        let mut before = list(0., card(8.));
        before.quads.push(strip);
        let mut after = list(-10., card(8.));
        after.quads.push(strip);
        let damage = drawn(
            &after
                .scrolled(&before, clip, (0, -10), 300, 200, &none)
                .expect("copied pixels"),
        );
        assert!(damage.contains(&rect(190, 20, 200, 50)), "{damage:?}");
        assert!(damage.contains(&rect(190, 20, 200, 40)), "{damage:?}");
    }

    #[::core::prelude::v1::test]
    fn changed_and_removed_ink_restore_both_old_and_new_positions() {
        let before = quads(vec![quad(10., 10.), quad(60., 60.)]);
        let after = quads(vec![quad(20., 15.)]);
        let none = FreshTiles::default();
        let Some(Repair::Region(r)) = after.repair(&before, 200, 100, &none) else {
            panic!("local repair expected");
        };
        assert_eq!((r.left, r.top, r.right, r.bottom), (10, 10, 80, 70));
        assert!(matches!(
            after.repair(&after, 200, 100, &none),
            Some(Repair::Unchanged)
        ));
    }

    #[::core::prelude::v1::test]
    fn a_tile_uploaded_again_repaints_the_unchanged_primitive_that_shows_it() {
        let tile = AtlasTile {
            texture_id: AtlasTextureId {
                index: 2,
                kind: AtlasTextureKind::Polychrome,
            },
            tile_id: TileId(7),
            padding: 0,
            bounds: Bounds::new(
                point(DevicePixels(0), DevicePixels(0)),
                size(DevicePixels(16), DevicePixels(16)),
            ),
        };
        let image = PolychromeSprite {
            order: 1,
            pad: 0,
            grayscale: false.into(),
            coverage_tint: 0,
            opacity: 1.,
            bounds: Bounds::new(
                point(ScaledPixels(100.), ScaledPixels(5.)),
                size(ScaledPixels(16.), ScaledPixels(16.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(200.), ScaledPixels(100.)),
                ),
            },
            corner_radii: Corners::default(),
            tile,
        };
        let scene = Snapshot {
            quads: vec![quad(10., 10.)],
            images: vec![image],
            ..Default::default()
        };
        let fresh = FreshTiles::from([(tile.texture_id, tile.tile_id.0)]);
        let Some(Repair::Region(r)) = scene.repair(&scene, 200, 100, &fresh) else {
            panic!("the reused tile must be repainted");
        };
        assert_eq!((r.left, r.top, r.right, r.bottom), (100, 5, 116, 21));
        assert!(!scene.matches(&scene, &fresh));
        assert!(scene.matches(&scene, &FreshTiles::default()));
    }

    #[::core::prelude::v1::test]
    fn a_local_scene_keeps_what_reaches_the_rects_in_order() {
        let mut scene = Scene::default();
        for (order, x) in [(1, 10.), (2, 120.), (3, 30.)] {
            let mut q = quad(x, 10.);
            q.order = order;
            scene.quads.push(q);
        }
        let rect = RECT {
            left: 0,
            top: 0,
            right: 60,
            bottom: 40,
        };
        let mut local = Scene::default();
        assert!(local_scene(
            &mut local,
            &scene,
            &[PrimitiveBatch::Quads(0..3)],
            &[rect]
        ));
        let orders = local.quads.iter().map(|q| q.order).collect::<Vec<_>>();
        assert_eq!(orders, [1, 3]);
        // Two pixels of margin: the first quad covers x 10..30 and still
        // counts for a rect from x 31, not for one from x 32. A second rect
        // far away does not change that.
        let mut reach = |left| {
            let rect = RECT {
                left,
                top: 0,
                right: 40,
                bottom: 40,
            };
            let far = RECT {
                left: 150,
                top: 60,
                right: 160,
                bottom: 70,
            };
            assert!(local_scene(
                &mut local,
                &scene,
                &[PrimitiveBatch::Quads(0..1)],
                &[rect, far]
            ));
            local.quads.len()
        };
        assert_eq!((reach(31), reach(32)), (1, 0));
        // Shadows are culled by where their blur reaches; paths are not.
        assert!(local_scene(
            &mut Scene::default(),
            &scene,
            &[PrimitiveBatch::Shadows(0..0)],
            &[rect]
        ));
        assert!(!local_scene(
            &mut Scene::default(),
            &scene,
            &[PrimitiveBatch::Paths(0..0)],
            &[rect]
        ));
    }

    #[::core::prelude::v1::test]
    fn a_shadow_reaches_three_blur_radii_around_its_bounds() {
        let shadow = Shadow {
            order: 1,
            blur_radius: ScaledPixels(4.),
            bounds: Bounds::new(
                point(ScaledPixels(38.), ScaledPixels(38.)),
                size(ScaledPixels(44.), ScaledPixels(34.)),
            ),
            corner_radii: Corners::default(),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(200.), ScaledPixels(200.)),
                ),
            },
            color: gpui::black(),
            shape_bounds: Bounds::new(
                point(ScaledPixels(50.), ScaledPixels(50.)),
                size(ScaledPixels(20.), ScaledPixels(10.)),
            ),
            shape_corner_radii: Corners::default(),
            inset: false.into(),
            pad: 0,
        };
        assert_eq!(
            ink_rect(shadow.ink(), 200, 200),
            Some(RECT {
                left: 38,
                top: 38,
                right: 82,
                bottom: 72,
            })
        );
    }

    #[::core::prelude::v1::test]
    fn animated_partial_prefix_matches_a_complete_gpu_paint() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::w;
        struct OwnedWindow(HWND);
        impl Drop for OwnedWindow {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                    CoUninitialize();
                }
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        // The window remains hidden for the entire test. Pixel readback uses
        // only its renderer's private target; no desktop capture or activation.
        let window = OwnedWindow(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Argus renderer test"),
                WS_POPUP,
                0,
                0,
                200,
                100,
                None,
                None,
                None,
                None,
            )?
        });
        let devices = DirectXDevices::new()?;
        let mut renderer = D3D11Renderer::new(
            window.0,
            &devices,
            false,
            crate::presentation_probe::plain_font_params(),
            Default::default(),
        )?;
        renderer.try_resize(size(DevicePixels(200), DevicePixels(100)))?;
        for step in 0..12 {
            let mut scene = Scene::default();
            scene.paint_revision = step + 1;
            scene.animated_order = Some(3);
            let rect = |x, y, w, h| {
                Bounds::new(
                    point(ScaledPixels(x), ScaledPixels(y)),
                    size(ScaledPixels(w), ScaledPixels(h)),
                )
            };
            let mask = ContentMask {
                bounds: rect(0., 0., 200., 100.),
            };
            scene.quads.push(Quad {
                order: 0,
                bounds: mask.bounds,
                content_mask: mask,
                background: gpui::rgba(0x203040c0).into(),
                ..Default::default()
            });
            if step != 10 {
                scene.quads.push(Quad {
                    order: 1,
                    bounds: rect(10. + step as f32, 15., 60., 40.),
                    content_mask: mask,
                    background: gpui::linear_gradient(
                        180.,
                        gpui::linear_color_stop(gpui::white().opacity(step as f32 / 12.), 0.),
                        gpui::linear_color_stop(gpui::white().opacity(0.), 1.),
                    ),
                    corner_radii: Corners::all(ScaledPixels(6.)),
                    ..Default::default()
                });
            }
            // A changing suffix can shrink or disappear; its old region must be restored.
            if step != 9 {
                let bounds = rect(120., 40. + step as f32, 40., 30. - step as f32);
                scene.quads.push(Quad {
                    order: 3,
                    bounds,
                    content_mask: ContentMask {
                        bounds: rect(120., 40., 40., 40.),
                    },
                    background: gpui::rgba(0x20bbee80).into(),
                    ..Default::default()
                });
            } else {
                scene.quads.push(Quad {
                    order: 3,
                    bounds: rect(155., 70., 5., 5.),
                    content_mask: ContentMask {
                        bounds: rect(155., 70., 5., 5.),
                    },
                    background: gpui::white().into(),
                    ..Default::default()
                });
            }
            renderer.render(&scene, WindowBackgroundAppearance::Transparent, true, None)?;
            let repaired = renderer.read_render_target()?;
            renderer.resources.as_mut().unwrap().prefix_key = None;
            let reference =
                renderer.render_to_image(&scene, WindowBackgroundAppearance::Transparent)?;
            assert_eq!(repaired, reference, "partial paint diverged at step {step}");
        }
        let pixels: Vec<u8> = (0..80 * 80)
            .flat_map(|p| {
                let alpha = ((p / 80) * 2 + 20) as u8;
                [alpha / 3, alpha, alpha / 2, alpha]
            })
            .collect();
        let tile = renderer
            .atlas
            .get_or_insert_with(
                AtlasKey::Image(RenderImageParams {
                    image_id: ImageId(938_121),
                    frame_index: 0,
                }),
                &mut || {
                    Ok(Some((
                        size(DevicePixels(80), DevicePixels(80)),
                        std::borrow::Cow::Borrowed(&pixels),
                    )))
                },
            )?
            .context("rescale test tile")?;
        for (index, height) in [40., 55.25, 20.5, 8.75, 40.].into_iter().enumerate() {
            let mut scene = Scene::default();
            scene.paint_revision = 40;
            // Full interaction paints have no bounds-update marker yet.
            scene.animated_order = None;
            let mask = ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(200.), ScaledPixels(100.)),
                ),
            };
            scene.quads.push(Quad {
                bounds: mask.bounds,
                content_mask: mask,
                background: gpui::rgb(0x202124).into(),
                ..Default::default()
            });
            scene.quads.push(Quad {
                order: 1,
                bounds: mask.bounds,
                content_mask: mask,
                background: gpui::linear_gradient(
                    180.,
                    gpui::linear_color_stop(gpui::rgb(0x304050), 0.),
                    gpui::linear_color_stop(gpui::rgb(0x202124), 1.),
                ),
                ..Default::default()
            });
            scene.polychrome_sprites.push(PolychromeSprite {
                order: 3,
                pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
                grayscale: false.into(),
                coverage_tint: 0,
                opacity: 1.,
                bounds: Bounds::new(
                    point(ScaledPixels(120.25), ScaledPixels(90. - height)),
                    size(ScaledPixels(40.), ScaledPixels(height)),
                ),
                content_mask: ContentMask {
                    bounds: Bounds::new(
                        point(ScaledPixels(120.), ScaledPixels(35.)),
                        size(ScaledPixels(41.), ScaledPixels(55.)),
                    ),
                },
                corner_radii: Corners::default(),
                tile,
            });
            scene.quads.push(Quad {
                order: 2,
                bounds: Bounds::new(
                    point(ScaledPixels(20.), ScaledPixels(42.)),
                    size(ScaledPixels(25.), ScaledPixels(15.)),
                ),
                content_mask: mask,
                background: gpui::rgba(0x30708060).into(),
                ..Default::default()
            });
            renderer.render(&scene, WindowBackgroundAppearance::Transparent, true, None)?;
            let repaired = renderer.read_render_target()?;
            renderer.resources.as_mut().unwrap().prefix_key = None;
            let reference =
                renderer.render_to_image(&scene, WindowBackgroundAppearance::Transparent)?;
            let delta = repaired
                .as_raw()
                .iter()
                .zip(reference.as_raw())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(delta <= 2, "rescale pixels diverged at {index}: {delta}");
            scene.animated_order = Some(3);
            scene.paint_revision = 60 + index as u64;
            renderer.render(&scene, WindowBackgroundAppearance::Transparent, false, None)?;
            renderer.prepare_dynamic_test(&scene);
            if index == 0 {
                let mut installed = false;
                for _ in 0..100 {
                    if renderer
                        .install_chart_tree(&scene, WindowBackgroundAppearance::Transparent)?
                    {
                        installed = true;
                        break;
                    }
                    unsafe {
                        devices.device_context.Flush();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert!(installed, "dynamic tree did not install");
            } else {
                assert!(
                    renderer.update_chart_tree(&scene, WindowBackgroundAppearance::Transparent)?
                );
            }
            let (rect, texture) = renderer
                .dynamic_test_texture()
                .context("dynamic chart texture")?;
            let previous = renderer
                .resources
                .as_mut()
                .unwrap()
                .render_target
                .replace(texture);
            let local = renderer.read_render_target()?;
            renderer.resources.as_mut().unwrap().render_target = previous;
            let local = image::imageops::crop_imm(
                &local,
                0,
                0,
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            )
            .to_image();
            let expected = image::imageops::crop_imm(
                &reference,
                rect.left as u32,
                rect.top as u32,
                local.width(),
                local.height(),
            )
            .to_image();
            let delta = local
                .as_raw()
                .iter()
                .zip(expected.as_raw())
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(
                delta <= 2,
                "dynamic chart pixels diverged at {index}: {delta}"
            );
            assert!(
                local.pixels().all(|pixel| pixel.0[3] == 255),
                "dynamic chart lost its opaque backdrop"
            );
            let prior = scene.quads[0].background;
            scene.quads[0].background = gpui::rgb(0x102030).into();
            scene.paint_revision += 10;
            assert!(
                !renderer.update_chart_tree(&scene, WindowBackgroundAppearance::Transparent)?,
                "changed static pixels reused an obsolete tree"
            );
            scene.quads[0].background = prior;
            if index == 4 {
                scene.quads[2].background = gpui::rgba(0x50803080).into();
                let patch = renderer
                    .plan_chart_backdrop(&scene, WindowBackgroundAppearance::Transparent)
                    .context("local backdrop patch")?;
                renderer.render(&scene, WindowBackgroundAppearance::Transparent, true, None)?;
                assert!(renderer.patch_chart_backdrop(
                    &scene,
                    WindowBackgroundAppearance::Transparent,
                    patch
                )?);
                let patched = renderer.read_render_target()?;
                renderer.resources.as_mut().unwrap().prefix_key = None;
                let full =
                    renderer.render_to_image(&scene, WindowBackgroundAppearance::Transparent)?;
                let delta = patched
                    .as_raw()
                    .iter()
                    .zip(full.as_raw())
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                assert!(delta <= 2, "backdrop patch diverged: {delta}");
                scene.quads[2].bounds.origin.x = ScaledPixels(125.);
                scene.paint_revision += 1;
                assert!(
                    renderer
                        .plan_chart_backdrop(&scene, WindowBackgroundAppearance::Transparent)
                        .is_none(),
                    "overlapping static ink bypassed chart rebaking"
                );
                // A disjoint color change can be patched until the chart tile
                // itself is replaced. Keep the earlier rescale pixel checks on
                // their original translucent raster.
                scene.quads[2].bounds.origin.x = ScaledPixels(20.);
                let patched_color = scene.quads[2].background;
                scene.quads[2].background = gpui::rgba(0x30708060).into();
                let background = WindowBackgroundAppearance::Transparent;
                assert!(renderer.plan_chart_backdrop(&scene, background).is_some());

                let image_key = |id| {
                    AtlasKey::Image(RenderImageParams {
                        image_id: ImageId(id),
                        frame_index: 0,
                    })
                };
                renderer.atlas.finish_page_updates(true);
                renderer.atlas.remove(&image_key(938_121));
                let replacement_bytes = vec![255u8; 80 * 80 * 4];
                let replacement = renderer
                    .atlas
                    .get_or_insert_with(image_key(938_122), &mut || {
                        Ok(Some((
                            size(DevicePixels(80), DevicePixels(80)),
                            std::borrow::Cow::Borrowed(&replacement_bytes),
                        )))
                    })?
                    .context("replacement chart tile")?;
                assert_eq!(replacement, tile);
                renderer.fresh.extend(renderer.atlas.take_fresh_tiles());
                let reused_backdrop = renderer.plan_chart_backdrop(&scene, background).is_some();
                scene.quads[2].background = patched_color;
                scene.paint_revision += 1;
                let reused_tree = renderer.update_chart_tree(&scene, background)?;
                assert_eq!((reused_tree, reused_backdrop), (false, false));

                scene.quads[2].bounds.origin.x = ScaledPixels(125.);
                scene.scroll_regions.push(ScrollRegion {
                    id: 1,
                    clip: mask.bounds,
                    offset: point(ScaledPixels(0.), ScaledPixels(1.)),
                });
                let chain = renderer.resources.as_ref().unwrap().swap_chain.clone();
                let flips = || unsafe { chain.GetLastPresentCount() };
                let before = flips()?;
                let expected = before + u32::from(!renderer.composed_present());
                renderer.render(&scene, WindowBackgroundAppearance::Transparent, false, None)?;
                assert!(
                    renderer.present_chart_frame(&scene, false)?,
                    "first scroll frame"
                );
                assert_eq!(flips()?, expected, "prime under the chart bitmap");
                let comp = renderer.direct_composition.as_ref().unwrap();
                assert!(comp.charts.active());
                scene.scroll_regions[0].offset.y = ScaledPixels(2.);
                scene.paint_revision += 1;
                renderer.render(&scene, WindowBackgroundAppearance::Transparent, true, None)?;
                assert!(renderer.scroll_blocks_charts);
                assert!(
                    !renderer.present_chart_frame(&scene, false)?,
                    "second scroll frame"
                );
                assert_eq!(flips()?, expected, "prime only once");
            }
        }
        // Keep the existing chart image attached through both resizes. Small
        // adjustments reuse the pool; a major shrink retires the large one.
        let charts = |r: &D3D11Renderer| {
            let c = &r.direct_composition.as_ref().unwrap().charts;
            let (allocated, release_pending) = c.surface_pool_state();
            (c.active(), allocated, release_pending)
        };
        assert_eq!(charts(&renderer), (true, true, false));
        renderer.try_resize(size(DevicePixels(180), DevicePixels(95)))?;
        assert_eq!(charts(&renderer), (true, true, false));
        renderer.try_resize(size(DevicePixels(90), DevicePixels(45)))?;
        assert_eq!(charts(&renderer), (true, false, true));
        let mut page = Scene::default();
        page.paint_revision = 100;
        renderer.draw(&page, WindowBackgroundAppearance::Transparent)?;
        assert_eq!(charts(&renderer), (false, false, false));
        Ok(())
    }

    /// A hidden window with a renderer of its own; the window is destroyed
    /// on drop. Nothing is shown, activated or captured.
    struct HiddenRenderer {
        renderer: D3D11Renderer,
        window: HWND,
    }

    impl Drop for HiddenRenderer {
        fn drop(&mut self) {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.window);
            }
        }
    }

    fn hidden_renderer(
        devices: &DirectXDevices,
        width: i32,
        height: i32,
    ) -> Result<HiddenRenderer> {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows::core::w;
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Argus renderer test"),
                WS_POPUP,
                0,
                0,
                width,
                height,
                None,
                None,
                None,
                None,
            )?
        };
        let mut renderer = D3D11Renderer::new(
            window,
            devices,
            false,
            crate::presentation_probe::plain_font_params(),
            Default::default(),
        )?;
        renderer.try_resize(size(DevicePixels(width), DevicePixels(height)))?;
        Ok(HiddenRenderer { renderer, window })
    }

    #[::core::prelude::v1::test]
    fn depth_and_painter_passes_agree_across_path_batches() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create_for_request(WindowsGraphicsRequest::Software)?;
        let mut window = hidden_renderer(&devices, 80, 64)?;
        let renderer = &mut window.renderer;
        let mask = ContentMask {
            bounds: Bounds::new(Point::default(), size(px(80.), px(64.))),
        };
        let path = |left: f32, top: f32, color| -> Result<PaintedPath> {
            let mut path = PathBuilder::fill();
            path.move_to(point(px(left), px(top)));
            path.line_to(point(px(left + 50.), px(top)));
            path.line_to(point(px(left), px(top + 50.)));
            path.close();
            Ok(PaintedPath::new(path.build()?, 1., mask, color))
        };
        let mut scene = Scene::default();
        scene.insert_primitive(path(4., 4., rgb(0xff0000).into())?);
        scene.insert_primitive(Quad {
            bounds: Bounds::new(
                point(ScaledPixels(12.), ScaledPixels(12.)),
                size(ScaledPixels(48.), ScaledPixels(45.)),
            ),
            content_mask: mask.scale(1.),
            background: rgb(0x00ff00).into(),
            ..Default::default()
        });
        scene.insert_primitive(path(20., 20., rgb(0x0000ff).into())?);
        scene.finish();
        let batches = split_batches(&scene, None);
        let targets = batches
            .iter()
            .filter(|batch| matches!(batch, PrimitiveBatch::Paths(_)))
            .count();
        assert_eq!(targets, 2);

        renderer.render(&scene, WindowBackgroundAppearance::Opaque, false, None)?;
        let context = renderer.devices.as_ref().unwrap().device_context.clone();
        let mut bound_depth = None;
        unsafe { context.OMGetRenderTargets(None, Some(&mut bound_depth)) };
        assert!(
            bound_depth.is_none(),
            "the depth buffer stays bound after a full frame"
        );
        let depth = renderer.read_render_target()?;
        renderer.pre_draw(&[1.; 4], Base::Clear)?;
        renderer.upload_scene_buffers(&scene)?;
        renderer.prepare_batches(&batches)?;
        renderer.draw_batches(&scene, &batches, 0..batches.len())?;
        let painter = renderer.read_render_target()?;
        assert!(
            depth.as_raw() == painter.as_raw(),
            "depth and painter passes differ"
        );
        for (x, y, rgb) in [
            (8, 8, [255, 0, 0]),
            (15, 15, [0, 255, 0]),
            (25, 25, [0, 0, 255]),
        ] {
            assert_eq!(depth.get_pixel(x, y).0[..3], rgb);
        }

        // Hiding drops the depth buffer and the path resources; bindings left
        // in the context would keep them alive.
        renderer.release_hidden_chart_layers()?;
        assert!(
            renderer
                .resources
                .as_ref()
                .unwrap()
                .depth_stencil_view
                .is_none()
        );
        let (mut vertex, mut pixel) = ([None, None], [None, None]);
        unsafe {
            context.VSGetShaderResources(4, Some(&mut vertex));
            context.PSGetShaderResources(4, Some(&mut pixel));
        }
        assert!(
            vertex.iter().chain(&pixel).all(Option::is_none),
            "path resources stay bound after hiding"
        );
        Ok(())
    }

    fn test_image(renderer: &D3D11Renderer, id: usize) -> Result<AtlasTile> {
        let pixels: Vec<u8> = (0..16 * 16)
            .flat_map(|p| {
                let alpha = ((p % 16) * 12 + 40) as u8;
                [alpha / 2, alpha / 3, alpha, alpha]
            })
            .collect();
        renderer
            .atlas
            .get_or_insert_with(
                AtlasKey::Image(RenderImageParams {
                    image_id: ImageId(id),
                    frame_index: 0,
                }),
                &mut || {
                    Ok(Some((
                        size(DevicePixels(16), DevicePixels(16)),
                        std::borrow::Cow::Borrowed(&pixels),
                    )))
                },
            )?
            .context("test image tile")
    }

    #[::core::prelude::v1::test]
    fn coverage_tint_matches_bgra_through_every_sprite_filter() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create_for_request(gpui::WindowsGraphicsRequest::Software)?;
        let filters = [
            PolychromeSprite::STATIC_AREA_FILTER,
            0,
            PolychromeSprite::AREA_FILTER,
            PolychromeSprite::PREMULTIPLIED_AREA_FILTER,
            PolychromeSprite::IN_SCENE_AREA_FILTER,
        ];
        let height = filters.len() as u32 * 16;
        let mut tested = hidden_renderer(&devices, 40, height as i32)?;
        let rgb = [217u8, 105, 38];
        let alpha: Vec<u8> = (0..22 * 18)
            .map(|index| {
                let (x, y) = (index % 22, index / 22);
                if (5..17).contains(&x) && (4..14).contains(&y) {
                    255
                } else {
                    [0, 13, 64, 129, 213][(x + 2 * y) % 5]
                }
            })
            .collect();
        let upload = |key, bytes: &[u8]| {
            tested
                .renderer
                .atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((
                        size(DevicePixels(22), DevicePixels(18)),
                        std::borrow::Cow::Borrowed(bytes),
                    )))
                })?
                .context("coverage comparison tile")
        };
        let params = |id| RenderImageParams {
            image_id: ImageId(id),
            frame_index: 0,
        };
        let mask = upload(AtlasKey::Coverage(params(1)), &alpha)?;
        let bgra = |premultiply: bool| -> Vec<u8> {
            alpha
                .iter()
                .flat_map(|&a| {
                    let component = |c: u8| {
                        if premultiply {
                            ((u16::from(c) * u16::from(a) + 127) / 255) as u8
                        } else {
                            c
                        }
                    };
                    [component(rgb[2]), component(rgb[1]), component(rgb[0]), a]
                })
                .collect()
        };
        let straight = upload(AtlasKey::Image(params(2)), &bgra(false))?;
        let premul = upload(AtlasKey::Image(params(3)), &bgra(true))?;
        let mut scene = Scene::default();
        for (row, filter) in filters.into_iter().enumerate() {
            let reference = match filter {
                PolychromeSprite::PREMULTIPLIED_AREA_FILTER
                | PolychromeSprite::IN_SCENE_AREA_FILTER => premul,
                _ => straight,
            };
            for (column, (tile, tint)) in
                [(mask, 0xffd96926), (reference, 0)].into_iter().enumerate()
            {
                let bounds = Bounds::new(
                    point(
                        ScaledPixels(2.25 + column as f32 * 20.),
                        ScaledPixels(2.375 + row as f32 * 16.),
                    ),
                    size(ScaledPixels(11.), ScaledPixels(9.)),
                );
                scene.polychrome_sprites.push(PolychromeSprite {
                    order: (row * 2 + column) as u32,
                    pad: filter,
                    tile,
                    grayscale: false.into(),
                    coverage_tint: tint,
                    opacity: 1.,
                    bounds,
                    content_mask: ContentMask { bounds },
                    corner_radii: Default::default(),
                });
            }
        }
        scene.finish();
        // Two sprites in each row. Static readouts precede the first moving image.
        assert_eq!(scene.animated_order, Some(4));
        let actual = tested
            .renderer
            .render_to_image(&scene, WindowBackgroundAppearance::Transparent)?;
        for y in 0..height {
            for x in 0..20 {
                let coverage = actual.get_pixel(x, y).0;
                let reference = actual.get_pixel(x + 20, y).0;
                assert!(
                    coverage
                        .iter()
                        .zip(reference)
                        .all(|(a, b)| a.abs_diff(b) <= 2),
                    "at ({x}, {y}): R8 {coverage:?}, BGRA {reference:?}"
                );
            }
        }
        for row in 0..filters.len() as u32 {
            assert_eq!(
                actual.get_pixel(7, 7 + row * 16).0,
                [rgb[0], rgb[1], rgb[2], 255]
            );
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn a_local_surface_dithers_as_the_window_does() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create_for_request(gpui::WindowsGraphicsRequest::Software)?;
        let (width, height) = (64, 160);
        let mut tested = hidden_renderer(&devices, width, height)?;
        // Partial coverage of many levels on every row, so that each row's
        // dither threshold settles some of the blends.
        let (w, h) = (48, 100);
        let alpha: Vec<u8> = (0..w * h)
            .map(|i| ((i % w) * 5 + (i / w) * 3) % 250 + 3)
            .map(|level| level as u8)
            .collect();
        let mask = tested
            .renderer
            .atlas
            .get_or_insert_with(
                AtlasKey::Coverage(RenderImageParams {
                    image_id: ImageId(51),
                    frame_index: 0,
                }),
                &mut || {
                    Ok(Some((
                        size(DevicePixels(w as i32), DevicePixels(h as i32)),
                        std::borrow::Cow::Borrowed(&alpha),
                    )))
                },
            )?
            .context("coverage tile")?;
        let window = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(ScaledPixels(width as f32), ScaledPixels(height as f32)),
        );
        let mut scene = Scene::default();
        scene.quads.push(Quad {
            bounds: window,
            content_mask: ContentMask { bounds: window },
            background: gpui::rgb(0x202124).into(),
            ..Default::default()
        });
        scene.polychrome_sprites.push(PolychromeSprite {
            order: 1,
            pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
            tile: mask,
            grayscale: false.into(),
            coverage_tint: 0xff4080c0,
            opacity: 1.,
            bounds: Bounds::new(
                point(ScaledPixels(8.), ScaledPixels(29.)),
                size(ScaledPixels(w as f32), ScaledPixels(h as f32)),
            ),
            content_mask: ContentMask { bounds: window },
            corner_radii: Default::default(),
        });
        scene.finish();
        let painted = tested
            .renderer
            .render_to_image(&scene, WindowBackgroundAppearance::Transparent)?;
        // A dynamic chart, a cached foreground or an overlay patch drawn on
        // its own surface, from window column 5 and row 3: not a whole
        // period of the dither away.
        let rect = RECT {
            left: 5,
            top: 3,
            right: width,
            bottom: height,
        };
        let batches = scene.batches().collect::<Vec<_>>();
        let texture = tested.renderer.paint_local_test(&scene, &batches, rect)?;
        let resources = tested.renderer.resources.as_mut().context("resources")?;
        let target = resources.render_target.replace(texture);
        let local = tested.renderer.read_render_target();
        tested
            .renderer
            .resources
            .as_mut()
            .context("resources")?
            .render_target = target;
        let local = local?;
        let mut differing = Vec::new();
        for y in rect.top..rect.bottom {
            for x in rect.left..rect.right {
                let drawn = local.get_pixel((x - rect.left) as u32, (y - rect.top) as u32);
                let expected = painted.get_pixel(x as u32, y as u32);
                if drawn != expected {
                    differing.push((x, y, drawn.0, expected.0));
                }
            }
        }
        assert!(
            differing.is_empty(),
            "{} pixels differ; the first (x, y, local, window): {:?}",
            differing.len(),
            differing.first()
        );
        Ok(())
    }

    /// Stands in for the swap chain: `count` distinct render-target textures
    /// used in turn, as a flip-model chain hands back an older buffer.
    struct FlipTargets {
        targets: Vec<(ID3D11Texture2D, Option<ID3D11RenderTargetView>)>,
        next: usize,
    }

    type Flips = FlipTargets;

    impl FlipTargets {
        fn new(renderer: &mut D3D11Renderer, width: u32, height: u32) -> Result<Self> {
            Self::with_count(renderer, width, height, flip_buffer_count(width, height))
        }

        fn with_count(
            renderer: &mut D3D11Renderer,
            width: u32,
            height: u32,
            count: usize,
        ) -> Result<Self> {
            let device = renderer.devices.as_ref().context("devices")?.device.clone();
            let mut targets = Vec::new();
            for _ in 0..count {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: RENDER_TARGET_FORMAT,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE).0 as u32,
                    ..Default::default()
                };
                let (mut texture, mut view) = (None, None);
                unsafe {
                    device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                    let texture = texture.context("flip target")?;
                    device.CreateRenderTargetView(&texture, None, Some(&mut view))?;
                    targets.push((texture, view));
                }
            }
            renderer.resources.as_mut().context("resources")?.frames = Frames::new(count);
            let mut flips = Self { targets, next: 0 };
            flips.flip(renderer);
            renderer.resources.as_mut().context("resources")?.forget();
            Ok(flips)
        }

        fn flip(&mut self, renderer: &mut D3D11Renderer) {
            let r = renderer.resources.as_mut().expect("resources");
            r.frames.flipped();
            r.frames.presented();
            let (texture, view) = self.targets[self.next].clone();
            r.render_target = Some(texture);
            r.render_target_view = view;
            self.next = (self.next + 1) % self.targets.len();
        }
    }

    #[::core::prelude::v1::test]
    fn a_filter_modifying_presented_pixels_cannot_accumulate_on_idle_text() -> Result<()> {
        let devices = DirectXDevices::create(false)?;
        let appearance = WindowBackgroundAppearance::Opaque;
        let mut scene = Scene::default();
        scene.paint_revision = 1;
        scene.quads.push(Quad {
            background: gpui::rgb(0x161616).into(),
            ..quad(18., 20.)
        });
        scene.finish();
        for count in [2, 3] {
            for modified in [false, true] {
                let mut window = hidden_renderer(&devices, 200, 100)?;
                let renderer = &mut window.renderer;
                let mut flips = Flips::with_count(renderer, 200, 100, count)?;
                renderer.render(&scene, appearance, true, None)?;
                let expected = renderer.read_render_target()?;
                let d = renderer.devices.as_ref().unwrap();
                let r = renderer.resources.as_mut().unwrap();
                let target = r.render_target.as_ref().unwrap();
                r.flip_check.start(d, target, count);
                // A declined first present or a resize discards the old sample.
                r.flip_check.presented(
                    &devices.device_context,
                    target,
                    DXGI_ERROR_WAS_STILL_DRAWING,
                    count,
                );
                assert!(matches!(r.flip_check, FlipCheck::New));
                r.flip_check.start(d, target, count);
                r.flip_check.resized();
                assert!(matches!(r.flip_check, FlipCheck::New));
                r.flip_check.start(d, target, count);
                if modified {
                    // Stand in for a post-process between drawing and rotation.
                    let view = r.render_target_view.as_ref().unwrap();
                    unsafe {
                        devices
                            .device_context
                            .ClearRenderTargetView(view, &[0.9, 0.9, 0.9, 1.])
                    };
                }
                for i in 0..count {
                    if i > 0 {
                        renderer.render(&scene, appearance, true, None)?;
                    }
                    flips.flip(renderer);
                    let r = renderer.resources.as_mut().unwrap();
                    let target = r.render_target.as_ref().unwrap();
                    r.flip_check
                        .presented(&devices.device_context, target, S_OK, count);
                    r.flip_check.presented(
                        &devices.device_context,
                        target,
                        DXGI_ERROR_WAS_STILL_DRAWING,
                        count,
                    );
                }
                // With no damage, ordinary reuse keeps the altered pixels.
                // Reading the target also completes the queued staging copies.
                renderer.render(&scene, appearance, true, None)?;
                assert_eq!(renderer.read_render_target()? != expected, modified);
                if modified {
                    for _ in 0..4 {
                        assert_eq!(
                            renderer.draw(&scene, appearance)?,
                            PresentOutcome::Presented
                        );
                        assert!(renderer.composed_present());
                        assert!(renderer.read_render_target()? == expected);
                    }
                    renderer.restore_flip_chain()?;
                    assert!(!renderer.composed_present());
                    assert!(
                        renderer
                            .resources
                            .as_ref()
                            .unwrap()
                            .flip_check
                            .needs_restore()
                    );
                } else {
                    assert!(!renderer.check_returned_buffer());
                    assert!(matches!(
                        renderer.resources.as_ref().unwrap().flip_check,
                        FlipCheck::Done
                    ));
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn deferred_prefix_matches_full_paint_through_reverts_and_idle_frames() -> Result<()> {
        let devices = DirectXDevices::create(false)?;
        let mut tested = hidden_renderer(&devices, 1024, 768)?;
        let mut reference = hidden_renderer(&devices, 1024, 768)?;
        let appearance = WindowBackgroundAppearance::Transparent;
        let bounds = |x, y, w, h| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        let mask = ContentMask {
            bounds: bounds(0., 0., 1024., 768.),
        };
        for count in [2, 3] {
            let mut flips = Flips::with_count(&mut tested.renderer, 1024, 768, count)?;
            for (step, x) in [12., 15., 19., 12., 12., 12., 25., 255., 260., 260.]
                .into_iter()
                .enumerate()
            {
                let mut scene = Scene::default();
                scene.paint_revision = step as u64 + 1;
                scene.animated_order = Some(2);
                scene.quads.push(Quad {
                    background: gpui::rgba(0x8346a8c3).into(),
                    bounds: bounds(x, 40., 700., 410.),
                    content_mask: mask,
                    ..Default::default()
                });
                scene.quads.push(Quad {
                    order: 2,
                    background: gpui::rgba(0x1571a870).into(),
                    bounds: bounds(110. + step as f32, 20., 215., 300.),
                    content_mask: mask,
                    ..Default::default()
                });
                tested.renderer.render(&scene, appearance, true, None)?;
                let r = tested.renderer.resources.as_ref().unwrap();
                if let Some(comp) = &tested.renderer.direct_composition
                    && !comp.charts.is_software()
                {
                    if step == 2 {
                        assert!(matches!(
                            r.last,
                            Some(Last::Cached {
                                deferred: Some(_),
                                ..
                            })
                        ));
                        assert!(r.prefix_key.is_none());
                    } else if step == 4 || step == 9 {
                        assert!(r.prefix_key.is_some());
                    }
                }
                let actual = tested.renderer.read_render_target()?;
                reference.renderer.resources.as_mut().unwrap().forget();
                let expected = reference.renderer.render_to_image(&scene, appearance)?;
                assert!(
                    actual.as_raw() == expected.as_raw(),
                    "buffers={count}, step={step}"
                );
                if step != 2 {
                    flips.flip(&mut tested.renderer);
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn compact_upload_preserves_suffix_outside_the_repair_and_restores_full_uploads() -> Result<()>
    {
        for software in [false, true] {
            let devices = DirectXDevices::create(software)?;
            let mut tested = hidden_renderer(&devices, 200, 100)?;
            let mut reference = hidden_renderer(&devices, 200, 100)?;
            let mut flips = Flips::new(&mut tested.renderer, 200, 100)?;
            let appearance = WindowBackgroundAppearance::Transparent;
            for step in 0..12u64 {
                let mut scene = Scene::default();
                scene.paint_revision = step + 1;
                scene.animated_order = Some(2);
                for i in 0..280 {
                    scene.quads.push(Quad {
                        background: gpui::rgba(0x263041ff).into(),
                        ..quad(5. + (i % 20) as f32 * 8., 30. + (i / 20) as f32 * 4.)
                    });
                }
                scene.quads.push(Quad {
                    order: 1,
                    background: gpui::rgba(0xd0ad6780).into(),
                    ..quad(5. + step as f32, 5.)
                });
                scene.quads.push(Quad {
                    order: 2,
                    background: gpui::rgba(0xa9254070).into(),
                    ..quad(123. + step as f32, 54.)
                });
                tested.renderer.render(&scene, appearance, true, None)?;
                if step == 3 {
                    assert_eq!(tested.renderer.local.quads.len(), 2);
                    assert!(tested.renderer.pipelines.uploaded_revision.is_none());
                }
                let actual = tested.renderer.read_render_target()?;
                reference.renderer.resources.as_mut().unwrap().forget();
                let expected = reference.renderer.render_to_image(&scene, appearance)?;
                assert!(actual.as_raw() == expected.as_raw(), "step={step}");
                if step != 4 {
                    flips.flip(&mut tested.renderer);
                }
                if step == 7 {
                    tested.renderer.resources.as_mut().unwrap().forget();
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn sparse_prefix_changes_survive_a_busy_present_and_buffer_rotation() -> Result<()> {
        for software in [false, true] {
            let devices = DirectXDevices::create(software)?;
            let mut tested = hidden_renderer(&devices, 200, 100)?;
            let mut reference = hidden_renderer(&devices, 200, 100)?;
            let appearance = WindowBackgroundAppearance::Opaque;
            for count in [2, 3] {
                let mut flips = Flips::with_count(&mut tested.renderer, 200, 100, count)?;
                for step in 0..12 {
                    let mut scene = Scene::default();
                    scene.paint_revision = step + 1;
                    scene.animated_order = Some(2);
                    let shift = if (4..8).contains(&step) { 8. } else { 0. };
                    for (x, y) in [(1. + shift, 1.), (179. - shift, 89.)] {
                        scene.quads.push(Quad {
                            background: gpui::rgba(0x8351c9d0).into(),
                            ..quad(x, y)
                        });
                    }
                    scene.quads.push(Quad {
                        order: 2,
                        background: gpui::rgba(0x32bd497f).into(),
                        ..quad(80. + step as f32, 45.)
                    });
                    tested.renderer.render(&scene, appearance, true, None)?;
                    if step == 4 || step == 8 {
                        let r = tested.renderer.resources.as_ref().unwrap();
                        assert!(matches!(r.last, Some(Last::Cached { .. })));
                        assert!(r.frames.unpresented.pixels(200, 100) < 10_000);
                    }
                    let actual = tested.renderer.read_render_target()?;
                    reference.renderer.resources.as_mut().unwrap().forget();
                    let expected = reference.renderer.render_to_image(&scene, appearance)?;
                    assert!(
                        actual.as_raw() == expected.as_raw(),
                        "buffers={count}, step={step}"
                    );
                    if step != 4 {
                        flips.flip(&mut tested.renderer);
                    }
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn sparse_repairs_above_and_below_a_stationary_chart_preserve_its_pixels() -> Result<()> {
        let devices = DirectXDevices::create(true)?;
        let mut tested = hidden_renderer(&devices, 200, 100)?;
        let tile = test_image(&tested.renderer, 938_132)?;
        let appearance = WindowBackgroundAppearance::Opaque;
        let chart = Bounds::new(
            point(ScaledPixels(10.), ScaledPixels(30.)),
            size(ScaledPixels(180.), ScaledPixels(40.)),
        );
        // The enclosing repair crosses part of the chart, then all of it.
        for (count, left) in [(3, 70.), (2, 1.)] {
            let mut flips = Flips::with_count(&mut tested.renderer, 200, 100, count)?;
            let mut original = None;
            for step in 0..10 {
                let mut scene = Scene::default();
                scene.paint_revision = step + 1;
                // Four distant changes in the header and table, then one
                // more as a buffer that missed those changes comes back.
                for (x, y, since) in [
                    (left, 1., 4),
                    (left + 32., 14., 4),
                    (110., 75., 4),
                    (179., 89., 4),
                    (145., 6., 5),
                ] {
                    let color = if step < since { 0x102030 } else { 0xd0e0f0 };
                    scene.quads.push(Quad {
                        background: gpui::rgb(color).into(),
                        ..quad(x, y)
                    });
                }
                scene.polychrome_sprites.push(PolychromeSprite {
                    order: 1,
                    pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
                    tile,
                    grayscale: false.into(),
                    coverage_tint: 0,
                    opacity: 1.,
                    bounds: chart,
                    content_mask: ContentMask { bounds: chart },
                    corner_radii: Default::default(),
                });
                tested.renderer.render(&scene, appearance, true, None)?;
                let frame = tested.renderer.read_render_target()?;
                let chart_pixels = image::imageops::crop_imm(&frame, 10, 30, 180, 40).to_image();
                let expected = original.get_or_insert_with(|| {
                    assert_ne!(chart_pixels.get_pixel(0, 0), chart_pixels.get_pixel(179, 0));
                    chart_pixels.clone()
                });
                let changed = chart_pixels
                    .pixels()
                    .zip(expected.pixels())
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(changed, 0, "buffers={count}, step={step}");
                flips.flip(&mut tested.renderer);
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn partial_frames_bring_every_flip_buffer_up_to_date() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let _com = Com;
        let devices = DirectXDevices::new()?;
        let mut tested = hidden_renderer(&devices, 200, 100)?;
        let mut complete = hidden_renderer(&devices, 200, 100)?;
        let tiles = (
            test_image(&tested.renderer, 938_131)?,
            test_image(&complete.renderer, 938_131)?,
        );
        let mut flips = Flips::new(&mut tested.renderer, 200, 100)?;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        let window = ContentMask {
            bounds: rect(0., 0., 200., 100.),
        };
        // The pointer crosses rows one at a time and jumps; the bar of the
        // chart variant changes on some frames only; frames 9 and 10 change
        // the whole background, frame 11 a row again.
        let hovered = [0, 1, 2, 2, 3, 0, 4, 1, 1, 3, 3, 2, 4, 4, 0, 1];
        let bars = [
            10., 10., 20., 20., 20., 5., 5., 5., 30., 30., 30., 30., 12., 12., 12., 40.,
        ];
        let image = |tile: AtlasTile, order, bounds: Bounds<ScaledPixels>| PolychromeSprite {
            order,
            pad: 0,
            grayscale: false.into(),
            coverage_tint: 0,
            opacity: 1.,
            bounds,
            content_mask: ContentMask { bounds },
            corner_radii: Corners::default(),
            tile,
        };
        let scene = |step: usize, chart: bool, tile: AtlasTile| {
            let mut scene = Scene::default();
            scene.paint_revision = 7_000 + 100 * u64::from(chart) + step as u64;
            let background = if (9..11).contains(&step) {
                gpui::rgba(0x40302080 + step as u32)
            } else {
                gpui::rgba(0x203040c0)
            };
            scene.quads.push(Quad {
                order: 0,
                bounds: window.bounds,
                content_mask: window,
                background: background.into(),
                ..Default::default()
            });
            for row in 0..5 {
                scene.quads.push(Quad {
                    order: 1,
                    bounds: rect(10., 10. + row as f32 * 15., 120., 12.),
                    content_mask: window,
                    background: if row == hovered[step] {
                        gpui::rgba(0xd0e0f070).into()
                    } else {
                        gpui::rgba(0x10203030).into()
                    },
                    corner_radii: Corners::all(ScaledPixels(3.)),
                    ..Default::default()
                });
            }
            scene
                .polychrome_sprites
                .push(image(tile, 2, rect(12.5, 40., 10., 10.)));
            if chart {
                scene.animated_order = Some(3);
                let height = bars[step];
                scene.quads.push(Quad {
                    order: 3,
                    bounds: rect(150., 90. - height, 30., height),
                    content_mask: ContentMask {
                        bounds: rect(150., 20., 30., 70.),
                    },
                    background: gpui::rgba(0x20bbee80).into(),
                    ..Default::default()
                });
                // A still image in the suffix lets it compose the prefix.
                scene
                    .polychrome_sprites
                    .push(image(tile, 4, rect(100., 60., 16., 16.)));
            }
            scene
        };
        // A part of the rows clear of the suffix's image, as a chart backdrop
        // patch shows it: the suffix waits outside, and the frame is not
        // presented by a flip. The rows it changed reach under the image.
        let rows = RECT {
            left: 8,
            top: 8,
            right: 98,
            bottom: 84,
        };
        for (chart, patched) in [(false, false), (true, false), (true, true)] {
            for step in 0..hovered.len() {
                let frame = scene(step, chart, tiles.0);
                let only = (patched && step % 2 == 0).then_some(rows);
                tested.renderer.render(
                    &frame,
                    WindowBackgroundAppearance::Transparent,
                    true,
                    only,
                )?;
                let partial = tested.renderer.read_render_target()?;
                complete.renderer.resources.as_mut().unwrap().forget();
                let reference = complete.renderer.render_to_image(
                    &scene(step, chart, tiles.1),
                    WindowBackgroundAppearance::Transparent,
                )?;
                // An image that composes the prefix in its shader rounds its
                // blend apart from the output merger: by a level at most.
                let composed =
                    |x: u32, y: u32| chart && (100..116).contains(&x) && (60..76).contains(&y);
                let shown = |x: u32, y: u32| {
                    only.is_none_or(|r| {
                        (r.left as u32..r.right as u32).contains(&x)
                            && (r.top as u32..r.bottom as u32).contains(&y)
                    })
                };
                let mut worst = (0u8, 0u32, 0u32);
                for (x, y, pixel) in partial.enumerate_pixels() {
                    if !shown(x, y) {
                        continue;
                    }
                    let delta = pixel
                        .0
                        .iter()
                        .zip(reference.get_pixel(x, y).0)
                        .map(|(a, b)| a.abs_diff(b))
                        .max()
                        .unwrap_or(0);
                    let delta = if composed(x, y) && delta <= 2 {
                        0
                    } else {
                        delta
                    };
                    if delta > worst.0 {
                        worst = (delta, x, y);
                    }
                }
                assert!(
                    worst.0 == 0,
                    "frame {step} (chart: {chart}, patched: {}) differs from a complete paint by {} at {:?}",
                    only.is_some(),
                    worst.0,
                    (worst.1, worst.2)
                );
                if only.is_none() {
                    flips.flip(&mut tested.renderer);
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn static_scenes_and_hidden_trim_reclaim_cached_textures_and_buffers() -> Result<()> {
        use gpui::{ScrollRegion, size};
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let _com = Com;
        let devices = DirectXDevices::new()?;
        let mut tested = hidden_renderer(&devices, 200, 100)?;
        let rect = |x: f32, y: f32, w: f32, h: f32| {
            Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            )
        };
        let mask = ContentMask {
            bounds: rect(0., 0., 200., 100.),
        };

        // Animated scene populates the full-window prefix texture and grows quad_pipeline.
        let mut animated = Scene::default();
        animated.paint_revision = 1;
        animated.animated_order = Some(1);
        for i in 0..300 {
            animated.quads.push(Quad {
                order: u32::from(i == 299),
                bounds: rect((i % 20) as f32 * 8., (i / 20) as f32 * 5., 6., 4.),
                content_mask: mask,
                background: gpui::rgba(0x204060ff).into(),
                ..Default::default()
            });
        }
        tested.renderer.render(
            &animated,
            WindowBackgroundAppearance::Transparent,
            true,
            None,
        )?;
        assert!(tested.renderer.resources.as_ref().unwrap().prefix.is_some());
        assert!(tested.renderer.pipelines.quad_pipeline.instances.capacity > 256);

        // Switching to a static scrollable scene drops the full-window prefix texture,
        // and scrolling allocates scroll_copy.
        let static_scroll = |rev: u64, offset_y: f32| {
            let mut scene = Scene::default();
            scene.paint_revision = rev;
            scene.scroll_regions.push(ScrollRegion {
                id: 7,
                clip: rect(0., 0., 200., 100.),
                offset: point(ScaledPixels(0.), ScaledPixels(offset_y)),
            });
            scene.quads.push(Quad {
                order: 0,
                bounds: rect(0., 10. + offset_y, 180., 20.),
                content_mask: mask,
                background: gpui::rgba(0x305070ff).into(),
                ..Default::default()
            });
            scene
        };
        tested.renderer.render(
            &static_scroll(2, 0.),
            WindowBackgroundAppearance::Transparent,
            true,
            None,
        )?;
        assert!(tested.renderer.resources.as_ref().unwrap().prefix.is_none());
        tested.renderer.render(
            &static_scroll(3, -10.),
            WindowBackgroundAppearance::Transparent,
            true,
            None,
        )?;
        assert!(
            tested
                .renderer
                .resources
                .as_ref()
                .unwrap()
                .scroll_copy
                .is_some()
        );

        let r = tested.renderer.resources.as_mut().unwrap();
        r.scroll_scratch.used.reserve(512);
        r.spare.resize_with(3, Snapshot::default);
        let frame = r.frames.drawn;
        tested.renderer.on_scroll_copy_timer(
            std::time::Instant::now() + super::super::scroll_copy::KEEP_AFTER_SCROLL,
        );
        let r = tested.renderer.resources.as_ref().unwrap();
        assert!(r.scroll_copy.is_none());
        assert_eq!(r.scroll_scratch.used.capacity(), 0);
        assert_eq!(r.spare.len(), 1);
        assert_eq!(
            r.frames.drawn, frame,
            "expiry must not repaint a static page"
        );
        tested.renderer.render(
            &static_scroll(4, -20.),
            WindowBackgroundAppearance::Transparent,
            true,
            None,
        )?;
        assert!(
            tested
                .renderer
                .resources
                .as_ref()
                .unwrap()
                .scroll_copy
                .is_some()
        );

        // Hiding the window reclaims scroll_copy, spare snapshots, and grown GPU buffers
        // even when no compositor chart layers ran since the last hide.
        let forced = tested.renderer.release_hidden_chart_layers()?;
        assert!(!forced);
        let r = tested.renderer.resources.as_ref().unwrap();
        assert!(r.prefix.is_none());
        assert!(r.scroll_copy.is_none());
        assert!(r.spare.is_empty());
        assert_eq!(
            tested.renderer.pipelines.quad_pipeline.instances.capacity,
            64
        );
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn scrolling_dense_rows_past_the_window_resyncs_linearly_and_filters_scissor_batches() {
        let none = FreshTiles::default();
        let clip = rect(0, 20, 300, 180);
        let mask = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(20.)),
            size(ScaledPixels(300.), ScaledPixels(160.)),
        );
        let mut backdrop = card(8.);
        backdrop.bounds = Bounds::new(
            point(ScaledPixels(-20.), ScaledPixels(0.)),
            size(ScaledPixels(340.), ScaledPixels(200.)),
        );
        backdrop.content_mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(-100.), ScaledPixels(-100.)),
                size(ScaledPixels(500.), ScaledPixels(500.)),
            ),
        };
        let dense = |offset_y: f32| {
            let mut items = vec![backdrop];
            // 20 rows × 24 cells = 480 primitives (> WINDOW = 8 per scrolled-out row).
            for row in 0..20 {
                let y = 20. + offset_y + row as f32 * 12.;
                for col in 0..24 {
                    items.push(Quad {
                        order: 2,
                        bounds: Bounds::new(
                            point(ScaledPixels(col as f32 * 10.), ScaledPixels(y)),
                            size(ScaledPixels(8.), ScaledPixels(10.)),
                        ),
                        content_mask: ContentMask { bounds: mask },
                        background: hsla(((row * 24 + col) % 37) as f32 / 37., 0.5, 0.5, 1.).into(),
                        ..Default::default()
                    });
                }
            }
            quads(items)
        };
        // Scroll by 2 full rows (48 primitives skipped at the start of `old`).
        let mut scratch = ScrollScratch::default();
        let plan = dense(-24.)
            .scrolled_with_scratch(&dense(0.), clip, (0, -24), 320, 220, &none, &mut scratch)
            .expect("copied pixels");
        assert_eq!(plan.copied, rect(0, 20, 300, 156));
        assert!(
            plan.damage.iter().all(|r| r.top >= 156),
            "unexpected damage in copied region: {:?}",
            plan.damage
        );
        // Rows 2–13 show in the copy, the last in part; row 14 lands in the
        // strip coming into view, drawn whole.
        assert_eq!(plan.moved, 12 * 24);

        // Verify per-scissor-rect batch bitmasks isolate disjoint batches.
        let mut scene = Scene::default();
        scene.quads.push(Quad {
            order: 0,
            bounds: Bounds::new(
                point(ScaledPixels(10.), ScaledPixels(10.)),
                size(ScaledPixels(20.), ScaledPixels(10.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(300.), ScaledPixels(200.)),
                ),
            },
            ..Default::default()
        });
        scene.quads.push(Quad {
            order: 1,
            bounds: Bounds::new(
                point(ScaledPixels(260.), ScaledPixels(160.)),
                size(ScaledPixels(8.), ScaledPixels(30.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(300.), ScaledPixels(200.)),
                ),
            },
            ..Default::default()
        });
        let batches = [PrimitiveBatch::Quads(0..1), PrimitiveBatch::Quads(1..2)];
        let masks = batch_rect_masks(
            &scene,
            &batches,
            &[rect(0, 0, 50, 40), rect(250, 150, 280, 200)],
        )
        .unwrap();
        assert_eq!(masks, vec![0b01, 0b10]);
    }

    #[::core::prelude::v1::test]
    fn inserted_primitives_in_an_earlier_region_leave_disjoint_suffix_out_of_damage() {
        let none = FreshTiles::default();
        let full_mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(1240.), ScaledPixels(800.)),
            ),
        };
        let build = |extra_ticks: usize, status_delta: f32| {
            let mut list = Vec::new();
            // Header (`order = 1`) + chart (`order = 1..=3`, y = 160..420) + table (`order = 1..=3`, y = 530..780).
            for order in 1..=3u32 {
                // Prefix before chart.
                list.push(Quad {
                    order,
                    bounds: Bounds::new(
                        point(ScaledPixels(10.), ScaledPixels(10.)),
                        size(ScaledPixels(100.), ScaledPixels(20.)),
                    ),
                    content_mask: full_mask,
                    background: hsla(0.1, 0.4, 0.4, 1.).into(),
                    ..Default::default()
                });
                // Chart ticks at y = 180..400 (inserts +extra_ticks items even > LOOKAHEAD when status unchanged).
                for tick in 0..(12 + extra_ticks) {
                    list.push(Quad {
                        order,
                        bounds: Bounds::new(
                            point(ScaledPixels(40. + tick as f32 * 8.), ScaledPixels(180.)),
                            size(ScaledPixels(2.), ScaledPixels(220.)),
                        ),
                        content_mask: full_mask,
                        background: hsla(0.55, 0.5, 0.5, 1.).into(),
                        ..Default::default()
                    });
                }
                // Unchanged table rows at y = 530..770.
                for row in 0..24 {
                    list.push(Quad {
                        order,
                        bounds: Bounds::new(
                            point(ScaledPixels(20.), ScaledPixels(530. + row as f32 * 10.)),
                            size(ScaledPixels(1180.), ScaledPixels(8.)),
                        ),
                        content_mask: full_mask,
                        background: hsla((row % 9) as f32 / 9., 0.3, 0.4, 1.).into(),
                        ..Default::default()
                    });
                }
                if status_delta != 0. && order == 2 {
                    list.push(Quad {
                        order,
                        bounds: Bounds::new(
                            point(ScaledPixels(100. + status_delta), ScaledPixels(430.)),
                            size(ScaledPixels(20.), ScaledPixels(8.)),
                        ),
                        content_mask: full_mask,
                        background: hsla(0.2, 0.5, 0.5, 1.).into(),
                        ..Default::default()
                    });
                }
            }
            quads(list)
        };

        // +48 inserted chart quads across orders 1..=3: suffix trim skips all 72 table rows.
        let before = build(0, 0.);
        let after = build(48, 0.);
        let Some(Repair::Region(r)) = after.repair(&before, 1240, 800, &none) else {
            panic!("expected bounded chart repair instead of full-window redraw");
        };
        assert!(
            r.top >= 180 && r.bottom <= 400,
            "table rows leaked into damage: {r:?}"
        );

        // Simultaneous chart insertion (+6) and trailing badge insertion (+1) with unchanged table in between:
        // lookahead resync keeps the 530..770 table rows out of `damage`.
        let both = build(6, 4.);
        let Some(Repair::Region(r2)) = both.repair(&before, 1240, 800, &none) else {
            panic!("expected bounded repair across middle table");
        };
        assert!(
            r2.bottom <= 438,
            "middle table rows leaked into damage: {r2:?}"
        );
    }

    #[::core::prelude::v1::test]
    fn replayed_sibling_frames_preserve_scroll_copy_and_restore_stale_regions() -> Result<()> {
        let devices = DirectXDevices::new().context("DirectX unavailable")?;
        let mut tested = hidden_renderer(&devices, 240, 220)?;
        let clip_bounds = Bounds::new(
            point(ScaledPixels(10.), ScaledPixels(110.)),
            size(ScaledPixels(220.), ScaledPixels(100.)),
        );
        let full_mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(240.), ScaledPixels(220.)),
            ),
        };
        let make_scene = |rev: u64, chart_x: f32, scroll_y: f32, report_region: bool| {
            let mut s = Scene::default();
            s.paint_revision = rev;
            if report_region {
                s.scroll_regions.push(ScrollRegion {
                    id: 99,
                    clip: clip_bounds,
                    offset: point(ScaledPixels(0.), ScaledPixels(scroll_y)),
                });
            }
            // Background card under list (`order = 1`).
            s.quads.push(Quad {
                order: 1,
                bounds: Bounds::new(
                    point(ScaledPixels(0.), ScaledPixels(0.)),
                    size(ScaledPixels(240.), ScaledPixels(220.)),
                ),
                content_mask: full_mask,
                background: gpui::rgb(0x181a20).into(),
                ..Default::default()
            });
            // Upper chart quad (`order = 2`, y = 20..70).
            s.quads.push(Quad {
                order: 2,
                bounds: Bounds::new(
                    point(ScaledPixels(chart_x), ScaledPixels(20.)),
                    size(ScaledPixels(40.), ScaledPixels(50.)),
                ),
                content_mask: full_mask,
                background: gpui::rgb(0x4090e0).into(),
                ..Default::default()
            });
            // Lower table rows (`order = 2`, clipped to y = 110..210).
            for row in 0..12 {
                s.quads.push(Quad {
                    order: 2,
                    bounds: Bounds::new(
                        point(
                            ScaledPixels(14.),
                            ScaledPixels(110. + scroll_y + row as f32 * 14.),
                        ),
                        size(ScaledPixels(200.), ScaledPixels(10.)),
                    ),
                    content_mask: ContentMask {
                        bounds: clip_bounds,
                    },
                    background: hsla(row as f32 / 12., 0.55, 0.5, 1.).into(),
                    ..Default::default()
                });
            }
            s
        };

        let mut reference = hidden_renderer(&devices, 240, 220)?;
        let expected_s1 = reference.renderer.render_to_image(
            &make_scene(1, 20., 0., true),
            WindowBackgroundAppearance::Opaque,
        )?;

        // The first physical target must be current again after either rotation.
        for buffer_count in [2, 3] {
            let mut flips = FlipTargets::with_count(&mut tested.renderer, 240, 220, buffer_count)?;

            // Frame 1: initial full render into `T0`, then flip to `T1`.
            let s1 = make_scene(1, 20., 0., true);
            tested
                .renderer
                .render(&s1, WindowBackgroundAppearance::Opaque, true, None)?;
            flips.flip(&mut tested.renderer);

            // Advance through the remaining flip buffers with scrolled frames so
            // the next flip hands back `T0` still holding Frame 1's pixels.
            let mut rev = 2u64;
            let mut scroll_y = 0.0f32;
            for _ in 1..buffer_count {
                scroll_y -= 14.;
                let scrolled = make_scene(rev, 20., scroll_y, true);
                tested.renderer.render(
                    &scrolled,
                    WindowBackgroundAppearance::Opaque,
                    true,
                    None,
                )?;
                assert!(
                    tested
                        .renderer
                        .resources
                        .as_ref()
                        .unwrap()
                        .scroll_copy
                        .is_some()
                );
                flips.flip(&mut tested.renderer);
                rev += 1;
            }

            // Prove the current back buffer physically holds stale Frame 1 pixels
            // (`scroll_y = 0`) before the replayed sibling frame renders.
            let stale_before = tested.renderer.read_render_target()?;
            assert_eq!(
                stale_before.as_raw(),
                expected_s1.as_raw(),
                "back buffer was not genuinely stale from Frame 1 (buffers={buffer_count})"
            );

            // Replayed sibling frame: chart pans (`chart_x = 36`), table replays
            // (`report_region = false`, `scroll_regions` empty). `render_whole`
            // must restore `stale \ change` from `scroll_copy` via `CopySubresourceRegion`.
            let s_replay = make_scene(rev, 36., scroll_y, false);
            tested
                .renderer
                .render(&s_replay, WindowBackgroundAppearance::Opaque, true, None)?;
            assert!(
                tested
                    .renderer
                    .resources
                    .as_ref()
                    .unwrap()
                    .scroll_copy
                    .is_some(),
                "replayed sibling frame dropped active scroll_copy"
            );
            assert!(
                tested.renderer.work.copies >= 2,
                "expected CopySubresourceRegion restore + keep_scroll_copy (copies={})",
                tested.renderer.work.copies
            );
            let actual_replay = tested.renderer.read_render_target()?;
            reference.renderer.resources.as_mut().unwrap().forget();
            let expected_replay = reference
                .renderer
                .render_to_image(&s_replay, WindowBackgroundAppearance::Opaque)?;
            assert_eq!(actual_replay.as_raw(), expected_replay.as_raw());
            flips.flip(&mut tested.renderer);
            rev += 1;

            // Next table scroll frame on the rotated target hits `Last::Scrolled`.
            scroll_y -= 14.;
            let s_next = make_scene(rev, 36., scroll_y, true);
            tested
                .renderer
                .render(&s_next, WindowBackgroundAppearance::Opaque, true, None)?;
            assert!(matches!(
                tested.renderer.resources.as_ref().unwrap().last,
                Some(Last::Scrolled { revision, .. }) if revision == rev
            ));
            let actual_next = tested.renderer.read_render_target()?;
            reference.renderer.resources.as_mut().unwrap().forget();
            let expected_next = reference
                .renderer
                .render_to_image(&s_next, WindowBackgroundAppearance::Opaque)?;
            assert_eq!(actual_next.as_raw(), expected_next.as_raw());
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn sliding_pages_wrap_reverse_and_switch_axes_on_rotating_targets() -> Result<()> {
        check_page_motion(DirectXDevices::create(false)?)?;
        check_page_motion(DirectXDevices::create(true)?)
    }

    fn check_page_motion(devices: DirectXDevices) -> Result<()> {
        let mut tested = hidden_renderer(&devices, 200, 100)?;
        let mut reference = hidden_renderer(&devices, 200, 100)?;
        let software = tested.renderer.uses_software_device();
        if devices.request == gpui::WindowsGraphicsRequest::Software {
            assert!(software);
        }
        let clip = Bounds::new(
            point(ScaledPixels(10.), ScaledPixels(26.)),
            size(ScaledPixels(180.), ScaledPixels(64.)),
        );
        let appearance = WindowBackgroundAppearance::Opaque;
        for (count, chart) in [(2, false), (3, false), (2, true), (3, true)] {
            let mut flips = FlipTargets::with_count(&mut tested.renderer, 200, 100, count)?;
            // Allocate on the first move, travel past one entire width, reverse,
            // scroll vertically, repaint a sibling, then reverse again. The
            // sibling sits across the wrap in one case and above it in the other.
            let marker_y = if count == 2 { 62. } else { 6. };
            let path = [
                (0., 0., 25.),
                (-24., 0., 25.),
                (-72., 0., 25.),
                (-120., 0., 25.),
                (-168., 0., 25.),
                (-216., 0., 25.),
                (-192., 0., 25.),
                (-156., 0., 25.),
                (-156., -12., 25.),
                (-156., -24., 25.),
                (-156., -36., 25.),
                (-156., -36., 36.),
                (-156., -36., 44.),
                (-156., -36., 52.),
                (-156., -36., 52.),
                (-156., -36., 68.),
                (-156., -24., 68.),
                (-156., -12., 68.),
            ];
            for (i, &(x, y, marker)) in path.iter().enumerate() {
                let mut scene = Scene::default();
                scene.paint_revision = i as u64 + 1;
                let sibling = i > 0 && (path[i - 1].0, path[i - 1].1) == (x, y);
                if !sibling {
                    scene.scroll_regions.push(ScrollRegion {
                        id: 83,
                        clip,
                        offset: point(ScaledPixels(x), ScaledPixels(y)),
                    });
                }
                for row in 0..8 {
                    for col in 0..17 {
                        scene.quads.push(Quad {
                            content_mask: ContentMask { bounds: clip },
                            background: hsla((row * 17 + col) as f32 / 136., 0.6, 0.5, 1.).into(),
                            ..quad(12. + col as f32 * 24. + x, 27. + row as f32 * 12. + y)
                        });
                    }
                }
                scene.quads.push(Quad {
                    background: gpui::rgb(0x29c479).into(),
                    ..quad(if i < 14 { 130. } else { 154. }, 42.)
                });
                scene.animated_order = chart.then_some(2);
                scene.quads.push(Quad {
                    order: 2,
                    content_mask: ContentMask {
                        bounds: Bounds::new(
                            point(ScaledPixels(18.), ScaledPixels(marker_y - 2.)),
                            size(ScaledPixels(80.), ScaledPixels(14.)),
                        ),
                    },
                    background: gpui::rgb(0x4090e0).into(),
                    ..quad(marker, marker_y)
                });
                tested.renderer.render(&scene, appearance, true, None)?;
                if matches!(i, 14 | 15) {
                    // Even with an animated suffix, the sibling and its
                    // background fit into a small part of the window.
                    if software {
                        assert!(tested.renderer.work.copy_pixels < 200 * 100 / 2);
                    } else {
                        assert!(tested.renderer.work.copy_pixels >= 200 * 100);
                    }
                    let r = tested.renderer.resources.as_ref().unwrap();
                    assert!(r.scroll_copy.is_some());
                    if i == 15 && count == 3 {
                        assert!(
                            matches!(&r.frames.unpresented, Damage::Rects(regions) if regions.len() == 2)
                        );
                    }
                }
                if i >= 2 && !sibling {
                    assert!(
                        matches!(
                            tested.renderer.resources.as_ref().unwrap().last,
                            Some(Last::Scrolled { .. })
                        ),
                        "buffers={count}, step={i}"
                    );
                    // Once all buffers have rotated, only the axis change itself
                    // should save the entire clip in addition to restoring it.
                    if i >= 4 {
                        let pixels = tested.renderer.work.copy_pixels;
                        assert_eq!(
                            pixels >= 180 * 64 * 3 / 2,
                            i == 8,
                            "buffers={count}, step={i}, copy_pixels={pixels}"
                        );
                    }
                }
                let actual = tested.renderer.read_render_target()?;
                reference.renderer.resources.as_mut().unwrap().forget();
                let expected = reference.renderer.render_to_image(&scene, appearance)?;
                assert!(
                    actual.as_raw() == expected.as_raw(),
                    "buffers={count}, chart={chart}, step={i}"
                );
                // A busy presenter can leave two disjoint changes in flight.
                if count != 3 || i != 14 {
                    flips.flip(&mut tested.renderer);
                }
            }
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn diff_resyncs_local_edits_tightly_and_bounds_all_changed_comparisons() {
        use std::cell::Cell;
        thread_local! {
            static EQ_CALLS: Cell<usize> = const { Cell::new(0) };
        }

        #[derive(Clone, Copy, Debug)]
        struct CountedItem {
            id: u32,
            order: DrawOrder,
            bounds: Bounds<ScaledPixels>,
            content_mask: ContentMask<ScaledPixels>,
        }

        impl PartialEq for CountedItem {
            fn eq(&self, rhs: &Self) -> bool {
                EQ_CALLS.with(|c| c.set(c.get() + 1));
                self.id == rhs.id && self.order == rhs.order && self.bounds == rhs.bounds
            }
        }

        impl Ink for CountedItem {
            const KIND: u8 = rank::QUAD;
            fn ink(&self) -> Bounds<ScaledPixels> {
                self.bounds.intersect(&self.content_mask.bounds)
            }
            movable!();
        }

        let none = FreshTiles::default();
        let full_mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(1240.), ScaledPixels(800.)),
            ),
        };
        let item = |id: u32, x: f32, y: f32, w: f32, h: f32| CountedItem {
            id,
            order: 1,
            bounds: Bounds::new(
                point(ScaledPixels(x), ScaledPixels(y)),
                size(ScaledPixels(w), ScaledPixels(h)),
            ),
            content_mask: full_mask,
        };

        // 1) Localized insertion AND deletion around 400 unchanged middle rows + trailing change:
        //    unchanged middle rows (y = 300..700) must never leak into `damage`.
        let build_local = |ticks: std::ops::Range<u32>, footer_id: u32| {
            let mut v = vec![item(1, 10., 10., 80., 20.)];
            for t in ticks {
                v.push(item(100 + t, 20. + t as f32 * 6., 60., 2., 120.));
            }
            for row in 0..400u32 {
                v.push(item(
                    1_000 + row,
                    20.,
                    300. + (row % 40) as f32 * 10.,
                    600.,
                    8.,
                ));
            }
            v.push(item(footer_id, 40., 760., 30., 12.));
            v
        };
        let base = build_local(0..10, 9_000);
        // Insertion (+8 ticks at top + footer change at bottom; middle 400 rows intact).
        let inserted = build_local(0..18, 9_001);
        let mut ins_damage = None;
        EQ_CALLS.with(|c| c.set(0));
        diff(&inserted, &base, 1240, 800, &none, &mut ins_damage);
        let ins_calls = EQ_CALLS.with(Cell::get);
        // Note footer changed at y=760..772; verify a variant where trailing change is ALSO above y=240!
        assert!(ins_damage.is_some());
        assert!(
            ins_calls < 600,
            "localized insert took too many comparisons: {ins_calls}"
        );

        let build_upper_pair = |ticks: std::ops::Range<u32>, badge_id: u32| {
            let mut v = vec![item(1, 10., 10., 80., 20.)];
            for t in ticks {
                v.push(item(100 + t, 20. + t as f32 * 6., 60., 2., 120.));
            }
            for row in 0..400u32 {
                v.push(item(
                    1_000 + row,
                    20.,
                    300. + (row % 40) as f32 * 10.,
                    600.,
                    8.,
                ));
            }
            // Badge sits at y = 200..216 in the same order run, after the 400 lower rows in paint order.
            v.push(item(badge_id, 40., 200., 30., 16.));
            v
        };
        let upper_base = build_upper_pair(0..10, 8_000);
        let upper_ins = build_upper_pair(0..18, 8_001);
        let upper_del = build_upper_pair(0..4, 8_002);

        let mut d_ins = None;
        diff(&upper_ins, &upper_base, 1240, 800, &none, &mut d_ins);
        let r_ins = d_ins.expect("insert damage");
        assert!(
            r_ins.bottom <= 220,
            "localized insert leaked middle table rows (y=300..700) into damage: {r_ins:?}"
        );

        let mut d_del = None;
        diff(&upper_del, &upper_base, 1240, 800, &none, &mut d_del);
        let r_del = d_del.expect("delete damage");
        assert!(
            r_del.bottom <= 220,
            "localized delete leaked middle table rows (y=300..700) into damage: {r_del:?}"
        );

        // 2) Bulk 1,000-element all-changed slice: must stay linear (~1,254 vs 63,946)
        //    with identical damage bounds.
        let all_old: Vec<_> = (0..1_000)
            .map(|i| item(i, (i % 50) as f32 * 10., (i / 50) as f32 * 12., 8., 10.))
            .collect();
        let all_now: Vec<_> = (1_000..2_000)
            .map(|i| {
                let k = i - 1_000;
                item(
                    i,
                    4. + (k % 50) as f32 * 10.,
                    2. + (k / 50) as f32 * 12.,
                    8.,
                    10.,
                )
            })
            .collect();
        let mut all_damage = None;
        EQ_CALLS.with(|c| c.set(0));
        diff(&all_now, &all_old, 1240, 800, &none, &mut all_damage);
        let all_calls = EQ_CALLS.with(Cell::get);
        assert_eq!(all_damage, Some(rect(0, 0, 502, 240)));
        assert!(
            all_calls <= 1_400,
            "1,000 all-changed primitives performed {all_calls} comparisons (expected linear ~1,254)"
        );

        // 3) Unchanged 1,000-element slice: exact N comparisons and zero damage.
        let mut same_damage = None;
        EQ_CALLS.with(|c| c.set(0));
        diff(&all_old, &all_old, 1240, 800, &none, &mut same_damage);
        assert_eq!(same_damage, None);
        assert_eq!(EQ_CALLS.with(Cell::get), 1_000);
    }

    #[::core::prelude::v1::test]
    fn busy_animation_recovers_on_a_real_composition_chain() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create(false)?;
        let mut tested = hidden_renderer(&devices, 96, 64)?;
        let renderer = &mut tested.renderer;
        assert!(
            renderer
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.swap_visual.is_some())
        );
        let resources = renderer.resources.as_mut().context("resources missing")?;
        // Simulate two declined presents, then submit the real, fully drawn
        // buffer. No queue flooding or dependency on desktop GPU load.
        let view = resources
            .render_target_view
            .as_ref()
            .context("missing view")?;
        unsafe {
            devices
                .device_context
                .ClearRenderTargetView(view, &[0., 0., 0., 1.])
        };
        resources.frames.drew(Damage::Full);
        resources.frames.deferred(true);
        resources.frames.deferred(true);
        assert!(resources.frames.catch_up(true));
        assert_eq!(renderer.present(true)?, PresentOutcome::Presented);
        let resources = renderer.resources.as_mut().unwrap();
        assert!(!resources.frames.catch_up(true));
        assert_eq!(resources.frames.unpresented.pixels(96, 64), 0);
        for _ in 0..4 {
            assert!(!resources.frames.reports_dirty_rects());
            resources.frames.flipped();
        }
        assert!(resources.frames.reports_dirty_rects());
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn a_pane_split_keeps_the_band_gradient_on_its_opaque_card() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create(false)?;
        let mut tested = hidden_renderer(&devices, 96, 64)?;
        let renderer = &mut tested.renderer;
        let bounds = Bounds::new(Point::default(), size(ScaledPixels(96.), ScaledPixels(64.)));
        let mut scene = Scene::default();
        scene.composition_overlay = Some(1);
        let quad = |order, color: Hsla| Quad {
            order,
            bounds,
            content_mask: ContentMask { bounds },
            background: color.into(),
            ..Default::default()
        };
        scene.quads.push(quad(0, rgb(0x282828).into()));
        // One translucent batch crosses the boundary, just like the moving
        // curves in the band and in the pane.
        scene.quads.push(quad(2, rgba(0x4080ff40).into()));
        let background = WindowBackgroundAppearance::Transparent;
        for top in [24, 40] {
            scene.paint_revision += 1;
            scene.composition_overlay_top = ScaledPixels(top as f32);
            renderer.draw(&scene, background)?;
            // Both surfaces were updated. The scratch target holds the foreground.
            let front = renderer.read_render_target()?;
            assert_eq!(front.get_pixel(48, top - 1).0, [0; 4]);
            assert_eq!(front.get_pixel(48, top).0[3], 64);
        }
        // Change just the prefix. The scratch target now holds the base.
        scene.paint_revision += 1;
        scene.quads[0].background = rgb(0x303030).into();
        renderer.draw(&scene, background)?;
        let base = renderer.read_render_target()?;
        assert_eq!(base.get_pixel(48, 40).0, [48, 48, 48, 255]);
        assert_eq!(base.get_pixel(48, 39).0[3], 255);
        assert!(base.get_pixel(48, 39).0[2] > 90);
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn a_pane_handoff_primes_the_hidden_chain_even_after_a_reversal() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let _com = Com;
        let devices = DirectXDevices::create(false)?;
        let mut tested = hidden_renderer(&devices, 96, 64)?;
        let renderer = &mut tested.renderer;
        let count = |renderer: &D3D11Renderer| unsafe {
            renderer
                .resources
                .as_ref()
                .unwrap()
                .swap_chain
                .GetLastPresentCount()
        };
        let attached = |renderer: &D3D11Renderer| {
            renderer
                .direct_composition
                .as_ref()
                .unwrap()
                .overlay
                .is_some()
        };
        let bounds = Bounds::new(Point::default(), size(ScaledPixels(96.), ScaledPixels(64.)));
        let mut scene = Scene::default();
        scene.quads.push(Quad {
            bounds,
            content_mask: ContentMask { bounds },
            background: gpui::rgb(0x282828).into(),
            ..Default::default()
        });
        let background = WindowBackgroundAppearance::Transparent;
        for turn in 0..2 {
            scene.paint_revision += 1;
            scene.composition_overlay = Some(1);
            scene.quads.push(Quad {
                order: 2,
                bounds,
                content_mask: ContentMask { bounds },
                background: gpui::rgb(0xff8866).into(),
                ..Default::default()
            });
            assert_eq!(
                renderer.draw(&scene, background)?,
                PresentOutcome::Presented
            );
            assert!(attached(renderer));
            scene.quads.pop();
            scene.composition_overlay = None;
            scene.paint_revision += 1;
            let before = count(renderer)?;
            assert_eq!(renderer.draw(&scene, background)?, PresentOutcome::Busy);
            assert!(attached(renderer));
            assert_eq!(count(renderer)?, before + 1, "hidden flip {turn}");
        }
        assert_eq!(
            renderer.draw(&scene, background)?,
            PresentOutcome::Presented
        );
        assert!(!attached(renderer));
        assert!(
            !renderer
                .resources
                .as_ref()
                .unwrap()
                .frames
                .reports_dirty_rects()
        );
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn showing_the_swap_chain_again_waits_until_its_frame_is_drawn() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let _com = Com;

        for software in [false, true] {
            let devices = DirectXDevices::create(software)?;
            let tested = hidden_renderer(&devices, 512, 512)?;
            let context = &devices.device_context;
            let view = tested
                .renderer
                .resources
                .as_ref()
                .and_then(|r| r.render_target_view.clone())
                .context("render target view missing")?;
            let mut query = None;
            unsafe {
                devices.device.CreateQuery(
                    &D3D11_QUERY_DESC {
                        Query: D3D11_QUERY_EVENT,
                        MiscFlags: 0,
                    },
                    Some(&mut query),
                )?
            };
            let query = query.context("event query missing")?;
            // Work for the GPU to be busy with when the frame is "presented".
            for step in 0..64 {
                unsafe { context.ClearRenderTargetView(&view, &[step as f32 / 64., 0., 0., 1.]) };
            }
            unsafe { context.End(&query) };

            assert!(tested.renderer.wait_for_presented_frame().is_some());
            let mut drawn = windows::core::BOOL(0);
            let _ = unsafe {
                context.GetData(
                    &query,
                    Some((&raw mut drawn).cast()),
                    std::mem::size_of::<windows::core::BOOL>() as u32,
                    D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
                )
            };
            assert!(
                drawn.as_bool(),
                "everything submitted before the wait is drawn (software: {software})"
            );
        }
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn hiding_before_first_present_frees_retired_device_and_binds_on_restore() -> Result<()> {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        struct Com;
        impl Drop for Com {
            fn drop(&mut self) {
                unsafe { CoUninitialize() };
            }
        }
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        let _com = Com;

        let hw = DirectXDevices::create(false)?;
        let sw = DirectXDevices::create(true)?;
        let mut tested = hidden_renderer(&hw, 96, 64)?;
        assert!(
            tested
                .renderer
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.swap_visual.is_some())
        );
        assert!(!tested.renderer.swapchain_bind_pending);
        assert!(tested.renderer.retired.is_none());

        // Live adapter switch while composed & visible defers DComp binding until
        // the new swap chain presents its first frame.
        tested
            .renderer
            .handle_device_lost_for_visibility(&sw, true)?;
        assert!(tested.renderer.retired.is_some());
        assert!(tested.renderer.swapchain_bind_pending);
        assert!(tested.renderer.direct_composition.is_none());
        assert!(tested.renderer.skip_draws);

        // Hiding/minimizing before that first present immediately frees `retired`
        // (old DComp target, swap chain, and GPU/WARP resources) while preserving
        // `swapchain_bind_pending` and requesting a forced render on restore.
        let forced = tested.renderer.release_hidden_chart_layers()?;
        assert!(
            forced,
            "pending swapchain bind must request forced render on restore"
        );
        assert!(
            tested.renderer.retired.is_none(),
            "hiding must immediately drop retired swapchain and device"
        );
        assert!(
            tested.renderer.swapchain_bind_pending,
            "hiding must preserve pending swapchain bind for restore"
        );
        assert!(tested.renderer.direct_composition.is_none());

        // Restoring the window runs a forced draw + present, which must bind the
        // new swap chain to DirectComposition even though `retired` was dropped.
        tested.renderer.mark_drawable();
        let mut scene = Scene::default();
        scene.paint_revision = 1;
        let full = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(0.)),
            size(ScaledPixels(96.), ScaledPixels(64.)),
        );
        scene.quads.push(Quad {
            order: 0,
            bounds: full,
            content_mask: ContentMask { bounds: full },
            background: gpui::rgb(0x2468ac).into(),
            ..Default::default()
        });
        tested
            .renderer
            .draw(&scene, WindowBackgroundAppearance::Transparent)?;
        assert!(
            !tested.renderer.swapchain_bind_pending,
            "first present after restore must clear pending swapchain bind"
        );
        assert!(
            tested
                .renderer
                .direct_composition
                .as_ref()
                .is_some_and(|c| c.swap_visual.is_some()),
            "first present after restore must bind DirectComposition swap visual"
        );
        // `DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL` rotates `GetBuffer(0)` on each
        // `Present1`; present once to each remaining physical surface.
        for _ in 1..flip_buffer_count(tested.renderer.width, tested.renderer.height) {
            tested
                .renderer
                .draw(&scene, WindowBackgroundAppearance::Transparent)?;
        }
        let rendered = tested.renderer.read_render_target()?;
        assert_eq!(rendered.get_pixel(48, 32).0, [0x24, 0x68, 0xac, 0xff]);
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn overshot_scroll_skips_full_window_copy_while_retaining_pooled_canvas() -> Result<()> {
        let devices = DirectXDevices::new().context("DirectX unavailable")?;
        let mut tested = hidden_renderer(&devices, 200, 160)?;
        let clip_bounds = Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(20.)),
            size(ScaledPixels(200.), ScaledPixels(120.)),
        );
        let full_mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(200.), ScaledPixels(160.)),
            ),
        };
        let make_scene = |rev: u64, scroll_y: f32| {
            let mut s = Scene::default();
            s.paint_revision = rev;
            s.scroll_regions.push(ScrollRegion {
                id: 7,
                clip: clip_bounds,
                offset: point(ScaledPixels(0.), ScaledPixels(scroll_y)),
            });
            s.quads.push(Quad {
                order: 1,
                bounds: full_mask.bounds,
                content_mask: full_mask,
                background: gpui::rgb(0x16181e).into(),
                ..Default::default()
            });
            for row in 0..20 {
                s.quads.push(Quad {
                    order: 2,
                    bounds: Bounds::new(
                        point(
                            ScaledPixels(8.),
                            ScaledPixels(20. + scroll_y + row as f32 * 12.),
                        ),
                        size(ScaledPixels(184.), ScaledPixels(8.)),
                    ),
                    content_mask: ContentMask {
                        bounds: clip_bounds,
                    },
                    background: hsla(row as f32 / 20., 0.5, 0.5, 1.).into(),
                    ..Default::default()
                });
            }
            s
        };

        // Frame 1 & 2: small scroll allocates and populates `scroll_copy`.
        tested.renderer.render(
            &make_scene(1, 0.),
            WindowBackgroundAppearance::Opaque,
            true,
            None,
        )?;
        tested.renderer.render(
            &make_scene(2, -12.),
            WindowBackgroundAppearance::Opaque,
            true,
            None,
        )?;
        assert!(
            tested
                .renderer
                .resources
                .as_ref()
                .unwrap()
                .scroll_copy
                .is_some()
        );

        // Frame 3: hyper-speed jump (`-100` in a `120 px` clip leaves `< 1/4` reusable)
        // must skip full-window `CopyResource` while keeping the texture pooled.
        tested.renderer.render(
            &make_scene(3, -112.),
            WindowBackgroundAppearance::Opaque,
            true,
            None,
        )?;
        assert_eq!(tested.renderer.work.copies, 0);
        assert!(
            tested
                .renderer
                .resources
                .as_ref()
                .unwrap()
                .scroll_copy
                .is_some(),
            "pooled scroll_copy texture should stay allocated across overshot frames"
        );

        // Frame 4 & 5: slowing back into range refreshes `scroll_copy` and resumes row copies.
        tested.renderer.render(
            &make_scene(4, -124.),
            WindowBackgroundAppearance::Opaque,
            true,
            None,
        )?;
        assert_eq!(tested.renderer.work.copies, 1);
        tested.renderer.render(
            &make_scene(5, -136.),
            WindowBackgroundAppearance::Opaque,
            true,
            None,
        )?;
        assert!(tested.renderer.work.copies >= 2);
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn reinstalling_chart_tree_with_changed_foreground_bounds_repaints_overlay() -> Result<()> {
        let devices = DirectXDevices::create(true)?;
        let mut tested = hidden_renderer(&devices, 320, 180)?;
        let renderer = &mut tested.renderer;
        let pixels: Vec<u8> = (0..(560 * 240))
            .flat_map(|p| {
                let alpha = ((p / 560) % 120 + 40) as u8;
                [alpha / 3, alpha, alpha / 2, alpha]
            })
            .collect();
        let tile = renderer
            .atlas
            .get_or_insert_with(
                AtlasKey::Image(RenderImageParams {
                    image_id: ImageId(938_201),
                    frame_index: 0,
                }),
                &mut || {
                    Ok(Some((
                        size(DevicePixels(560), DevicePixels(240)),
                        std::borrow::Cow::Borrowed(&pixels),
                    )))
                },
            )?
            .context("foreground bounds test tile")?;

        let mask = ContentMask {
            bounds: Bounds::new(
                point(ScaledPixels(0.), ScaledPixels(0.)),
                size(ScaledPixels(320.), ScaledPixels(180.)),
            ),
        };
        let mut scene = Scene::default();
        scene.paint_revision = 77;
        scene.animated_order = Some(2);
        scene.quads.push(Quad {
            order: 1,
            bounds: mask.bounds,
            content_mask: mask,
            background: gpui::rgb(0x181a20).into(),
            ..Default::default()
        });
        scene.polychrome_sprites.push(PolychromeSprite {
            order: 2,
            pad: PolychromeSprite::IN_SCENE_AREA_FILTER,
            grayscale: false.into(),
            coverage_tint: 0,
            opacity: 1.,
            bounds: Bounds::new(
                point(ScaledPixels(20.), ScaledPixels(30.)),
                size(ScaledPixels(280.), ScaledPixels(120.)),
            ),
            content_mask: ContentMask {
                bounds: Bounds::new(
                    point(ScaledPixels(20.), ScaledPixels(30.)),
                    size(ScaledPixels(280.), ScaledPixels(120.)),
                ),
            },
            corner_radii: Corners::default(),
            tile,
        });
        // Non-64px-aligned foreground ink (`ink.left = 51, ink.top = 46`) with
        // dense column edges over the chart so inline 8x phase strips cost >4 MiB
        // more than a grouped overlay and the hardware planner promotes one.
        for i in 0..55 {
            scene.quads.push(Quad {
                order: 3,
                bounds: Bounds::new(
                    point(ScaledPixels(51. + i as f32 * 4.), ScaledPixels(46.)),
                    size(ScaledPixels(2.), ScaledPixels(24.)),
                ),
                content_mask: mask,
                background: gpui::rgb(0xff4020).into(),
                ..Default::default()
            });
        }

        let appearance = WindowBackgroundAppearance::Opaque;
        renderer.render(&scene, appearance, false, None)?;
        renderer.prepare_hardware_chart_test();

        let install = |renderer: &mut D3D11Renderer| -> Result<()> {
            for _ in 0..100 {
                if renderer.install_chart_tree(&scene, appearance)? {
                    return Ok(());
                }
                unsafe {
                    devices.device_context.Flush();
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            anyhow::bail!("chart tree did not install")
        };

        // First promotion (`grouped_foreground == false`): paints tight `ink`
        // bounds `(51, 46, 269, 70)` and switches `grouped_foreground = true`.
        install(renderer)?;
        let tight = RECT {
            left: 51,
            top: 46,
            right: 269,
            bottom: 70,
        };
        let (fg_rect, fg_origin, _, overlay_rect, tree_bounds) = renderer
            .foreground_cache_test()
            .context("first install foreground cache")?;
        assert_eq!(fg_rect, tight);
        assert_eq!((fg_origin.x, fg_origin.y), (51, 46));
        assert_eq!(overlay_rect, Some(tight));
        assert_eq!(tree_bounds, Some(tight));

        // Detach the chart tree within the same `FrameKey` (keeping
        // `grouped_foreground == true` and cached surfaces) and reinstall.
        renderer.render(&scene, appearance, false, None)?;
        assert!(renderer.present_chart_frame(&scene, false)?);
        install(renderer)?;

        // Second promotion (`grouped_foreground == true`): `paint_bounds` now
        // rounds outward to 64px cells `(0, 0, 320, 128)`. Both caches must
        // repaint for the new bounds instead of reusing the `(51, 46)` bitmap.
        let padded = RECT {
            left: 0,
            top: 0,
            right: 320,
            bottom: 128,
        };
        let (fg_rect, fg_origin, fg_texture, overlay_rect, tree_bounds) = renderer
            .foreground_cache_test()
            .context("reinstall foreground cache")?;
        assert_eq!(fg_rect, padded);
        assert_eq!((fg_origin.x, fg_origin.y), (0, 0));
        assert_eq!(overlay_rect, Some(padded));
        assert_eq!(tree_bounds, Some(padded));

        // Read back the repainted foreground texture: the first quad must sit
        // at its true screen coordinates `(51, 46)`, not shifted up-left to `(0, 0)`.
        let previous = renderer
            .resources
            .as_mut()
            .unwrap()
            .render_target
            .replace(fg_texture);
        let fg_image = renderer.read_render_target()?;
        renderer.resources.as_mut().unwrap().render_target = previous;
        assert_eq!(
            fg_image.get_pixel(0, 0).0,
            [0, 0, 0, 0],
            "stale tight-origin foreground leaked to top-left corner"
        );
        assert_eq!(
            fg_image.get_pixel(51, 46).0,
            [0xff, 0x40, 0x20, 0xff],
            "foreground ink missing at true coordinates"
        );
        Ok(())
    }
}
