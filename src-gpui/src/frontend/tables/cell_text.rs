//! A table cell that shows one line of text, drawn by one element.
//!
//! Every frame that touches a table lays out its visible cells again. A cell
//! of text as elements is a flex `div` with the cell's padding, background
//! and text style, holding the text, with a `truncate()` wrapper between them
//! for values cut short with an ellipsis: two or three layout nodes and a
//! text measurement in every cell. This element lays out as that `div` (it
//! fills the cell) and puts the text where those nodes would: the same device
//! pixels, the same alignment within the text's own box, the same clips, and
//! the same area for the cell's hint. Cells with marks or a switch keep their
//! elements (`td_content`).
use super::*;
use crate::frontend::plain::{PlainStyled, Prepainted};
use gpui_kit::gpui::Refineable as _;

const SHAPE_GEN_LIMIT: usize = 1024;

fn hsla_bits(color: Option<Hsla>) -> Option<[u32; 4]> {
    color.map(|c| [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()])
}

fn length_sig(len: Option<AbsoluteLength>) -> Option<(u8, u32)> {
    match len {
        Some(AbsoluteLength::Pixels(p)) => Some((0, f32::from(p).to_bits())),
        Some(AbsoluteLength::Rems(r)) => Some((1, r.0.to_bits())),
        None => None,
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct ShapeKey {
    text: SharedString,
    font_size: Pixels,
    color: Option<Hsla>,
    font_family: Option<SharedString>,
    max_width: Option<Pixels>,
}

/// Cached shaped single-line output shared across rows, scroll frames, and snapshots.
#[derive(Clone)]
struct CachedShape {
    line_height: Pixels,
    shaped_width: Pixels,
    line: Rc<WrappedLine>,
}

#[derive(Default)]
struct ShapePool {
    scale_bits: u32,
    rem_bits: u32,
    active: HashMap<ShapeKey, CachedShape>,
    warm: HashMap<ShapeKey, CachedShape>,
}

impl ShapePool {
    fn sync_metrics(&mut self, scale: f32, rem_size: Pixels) {
        let s = scale.to_bits();
        let r = f32::from(rem_size).to_bits();
        if self.scale_bits != s || self.rem_bits != r {
            self.scale_bits = s;
            self.rem_bits = r;
            self.clear();
        }
    }

    fn get(&mut self, key: &ShapeKey) -> Option<CachedShape> {
        if let Some(hit) = self.active.get(key) {
            return Some(hit.clone());
        }
        if let Some(hit) = self.warm.get(key).cloned() {
            self.insert_raw(key.clone(), hit.clone());
            return Some(hit);
        }
        // An untruncated line shaped without width clip (or at another width) fits
        // any wider constraint without reshaping.
        if let Some(limit) = key.max_width {
            let mut unclipped = key.clone();
            unclipped.max_width = None;
            if let Some(hit) = self.active.get(&unclipped)
                && hit.shaped_width <= limit
            {
                return Some(hit.clone());
            }
            if let Some(hit) = self.warm.get(&unclipped).cloned()
                && hit.shaped_width <= limit
            {
                self.insert_raw(unclipped, hit.clone());
                return Some(hit);
            }
        }
        None
    }

    fn insert(&mut self, key: ShapeKey, shape: CachedShape) {
        if key
            .max_width
            .is_some_and(|limit| shape.shaped_width <= limit)
        {
            let mut unclipped = key.clone();
            unclipped.max_width = None;
            self.insert_raw(unclipped, shape.clone());
        }
        self.insert_raw(key, shape);
    }

    fn insert_raw(&mut self, key: ShapeKey, shape: CachedShape) {
        if self.active.len() >= SHAPE_GEN_LIMIT {
            self.warm = std::mem::take(&mut self.active);
            self.active.reserve(256);
        }
        self.active.insert(key, shape);
    }

    fn clear(&mut self) {
        self.active.clear();
        self.warm.clear();
        if self.active.capacity() > SHAPE_GEN_LIMIT * 2 {
            self.active.shrink_to(SHAPE_GEN_LIMIT);
        }
        if self.warm.capacity() > SHAPE_GEN_LIMIT * 2 {
            self.warm.shrink_to(SHAPE_GEN_LIMIT);
        }
    }

    fn release(&mut self) {
        self.active.clear();
        self.active.shrink_to_fit();
        self.warm.clear();
        self.warm.shrink_to_fit();
    }
}

/// Shared handle to a table's bounded two-generation shaped-line pool.
#[derive(Clone, Default)]
pub(super) struct ShapePoolHandle(Rc<RefCell<ShapePool>>);

impl ShapePoolHandle {
    pub(super) fn retained(&self) -> argus_core::diagnostics::memory::Estimate {
        use argus_core::diagnostics::memory::Estimate;
        let pool = self.0.borrow();
        let mut total = Estimate::default();
        for map in [&pool.active, &pool.warm] {
            total += Estimate::map(map);
            // Bound glyph sampling independently of table size.
            let mut bytes = 0;
            for (key, shape) in map.iter().take(32) {
                let line = &shape.line.unwrapped_layout;
                bytes += key.text.len()
                    + line.runs.capacity() * size_of::<gpui_kit::gpui::ShapedRun>()
                    + line
                        .runs
                        .iter()
                        .map(|r| r.glyphs.capacity() * size_of::<gpui_kit::gpui::ShapedGlyph>())
                        .sum::<usize>();
            }
            total.bytes += bytes * map.len() / map.len().clamp(1, 32);
        }
        total
    }

    pub(super) fn run_buffer_bytes(
        &self,
        seen: &mut std::collections::HashSet<*const gpui_kit::gpui::LineLayout>,
    ) -> usize {
        let pool = self.0.borrow();
        let mut bytes = 0;
        for shape in pool.active.values().chain(pool.warm.values()) {
            let line = &shape.line.unwrapped_layout;
            if seen.insert(Arc::as_ptr(line)) {
                bytes += line.runs.capacity() * size_of::<gpui_kit::gpui::ShapedRun>();
                bytes += line
                    .runs
                    .iter()
                    .map(|r| r.glyphs.capacity() * size_of::<gpui_kit::gpui::ShapedGlyph>())
                    .sum::<usize>();
            }
        }
        bytes
    }

    pub(super) fn generation_sizes(&self) -> [(usize, usize); 2] {
        let pool = self.0.borrow();
        [
            (pool.active.len(), pool.active.capacity()),
            (pool.warm.len(), pool.warm.capacity()),
        ]
    }

    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    pub(super) fn release(&self) {
        self.0.borrow_mut().release();
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        let pool = self.0.borrow();
        pool.active.len() + pool.warm.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct InlineStyleSig {
    style_epoch: u64,
    scale_bits: u32,
    rem_bits: u32,
    font_size: Option<(u8, u32)>,
    font_weight: Option<FontWeight>,
    color_bits: Option<[u32; 4]>,
    truncated: bool,
}

/// Per-row `TextLayout` handle reused across scroll frames and unchanged snapshots
/// for `name_cell` text items so Taffy measurement hits `TextLayout::cached_size`.
#[derive(Clone)]
pub(super) struct CachedTextLayout(Rc<RefCell<(Option<InlineStyleSig>, TextLayout)>>);

impl Default for CachedTextLayout {
    fn default() -> Self {
        Self(Rc::new(RefCell::new((None, TextLayout::default()))))
    }
}

#[cfg(test)]
impl CachedTextLayout {
    pub(super) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

type InlineReport = Box<dyn FnOnce(Bounds<Pixels>, &mut Window, &mut App)>;

pub(super) struct CachedInlineText {
    style: StyleRefinement,
    text: SharedString,
    style_epoch: u64,
    cache: CachedTextLayout,
    prepainted: Option<InlineReport>,
}

pub(super) fn cached_inline_text(
    text: SharedString,
    style_epoch: u64,
    cache: CachedTextLayout,
) -> CachedInlineText {
    CachedInlineText {
        style: StyleRefinement::default(),
        text,
        style_epoch,
        cache,
        prepainted: None,
    }
}

impl Prepainted for CachedInlineText {
    fn on_prepainted(
        mut self,
        f: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.prepainted = Some(Box::new(f));
        self
    }
}

impl PlainStyled for CachedInlineText {
    fn plain_style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

pub(super) struct CachedInlineLayoutState {
    style: Style,
    text_layout: TextLayout,
}

impl Element for CachedInlineText {
    type RequestLayoutState = CachedInlineLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        let ts = style.text_style();
        let sig = InlineStyleSig {
            style_epoch: self.style_epoch,
            scale_bits: window.scale_factor().to_bits(),
            rem_bits: f32::from(window.rem_size()).to_bits(),
            font_size: ts.and_then(|t| length_sig(t.font_size)),
            font_weight: ts.and_then(|t| t.font_weight),
            color_bits: hsla_bits(ts.and_then(|t| t.color)),
            truncated: ts.is_some_and(|t| t.text_overflow.is_some()),
        };
        let text_layout = {
            let mut guard = self.cache.0.borrow_mut();
            if guard.0 != Some(sig) {
                guard.0 = Some(sig);
                guard.1 = TextLayout::default();
            }
            guard.1.clone()
        };
        let layout_id = window.with_text_style(style.text_style().cloned(), |window| {
            text_layout.layout_with_style(style.clone(), self.text.clone(), None, window, cx)
        });
        (layout_id, CachedInlineLayoutState { style, text_layout })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = &layout.style;
        if style.display != Display::None {
            layout.text_layout.prepaint_measured(bounds, window);
        }
        if style.visibility != Visibility::Hidden && style.display != Display::None {
            window.report_a11y_text(&self.text, bounds);
            layout.text_layout.audit(&self.text, window);
        }
        window.with_text_style(style.text_style().cloned(), |window| {
            window.with_content_mask(style.overflow_mask(bounds, window.rem_size()), |window| {
                if let Some(prepainted) = self.prepainted.take() {
                    prepainted(bounds, window, cx);
                }
            })
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let style = &layout.style;
        if style.visibility == Visibility::Hidden {
            return;
        }
        style.paint(bounds, window, cx, |window, cx| {
            window.with_text_style(style.text_style().cloned(), |window| {
                window.with_content_mask(style.overflow_mask(bounds, window.rem_size()), |window| {
                    if style.display != Display::None {
                        let _ = layout.text_layout.paint_foreground(window, cx);
                    }
                })
            });
        });
    }
}

/// What the cell's `div` and its text showed.
pub(super) struct CellText {
    // Borrow the key directly on a hit. Only a new line needs a full
    // text style or another owned copy of its text and font family.
    key: ShapeKey,
    align: Option<TextAlign>,
    pub(super) paint: CellPaint,
    /// The `div`'s padding on either side.
    padding: Pixels,
    /// The text at the end of the cell (`justify_end`).
    end: bool,
    hint: Option<Hint>,
    pool: ShapePoolHandle,
}

/// The only cell attributes needed after the line has been placed.
pub(super) struct CellPaint {
    background: Option<Hsla>,
    /// The text in a `truncate()` wrapper: cut short with an ellipsis when
    /// it does not fit, and clipped to the wrapper.
    truncate: bool,
}

/// The cell's `title`, which the row under the pointer reports (`tips`).
struct Hint {
    tips: tips::Tips,
    id: u64,
    text: SharedString,
    /// Over the whole cell rather than the text's own box.
    whole: bool,
}

pub(super) fn cell_text(
    text: SharedString,
    font_size: Pixels,
    padding: Pixels,
    pool: ShapePoolHandle,
) -> CellText {
    CellText {
        key: ShapeKey {
            text,
            font_size,
            color: None,
            font_family: None,
            max_width: None,
        },
        align: None,
        paint: CellPaint {
            background: None,
            truncate: false,
        },
        padding,
        end: false,
        hint: None,
        pool,
    }
}

impl CellText {
    pub(super) fn color(mut self, color: Hsla) -> Self {
        self.key.color = Some(color);
        self
    }
    pub(super) fn font_family(mut self, family: SharedString) -> Self {
        self.key.font_family = Some(family);
        self
    }
    pub(super) fn background(mut self, background: Hsla) -> Self {
        self.paint.background = Some(background);
        self
    }
    pub(super) fn end(mut self, end: bool) -> Self {
        self.end = end;
        self
    }
    pub(super) fn truncate(mut self) -> Self {
        self.paint.truncate = true;
        self
    }
    /// The alignment the text would inherit from the cell's box, for a cell
    /// that is drawn without one (`body`).
    pub(super) fn align(&mut self, align: TextAlign) {
        self.align = Some(align);
    }
    /// The cell's `title` over the whole cell (`whole`) or over its text.
    pub(super) fn hint(
        mut self,
        tips: &tips::Tips,
        id: u64,
        text: impl Into<SharedString>,
        whole: bool,
    ) -> Self {
        self.hint = Some(Hint {
            tips: tips.clone(),
            id,
            text: text.into(),
            whole,
        });
        self
    }
}

pub(super) struct Placed {
    line: Rc<WrappedLine>,
    line_height: Pixels,
    /// The text's own box: its line is aligned within it.
    bounds: Bounds<Pixels>,
    align: TextAlign,
}

impl Element for CellText {
    type RequestLayoutState = ();
    type PrepaintState = Option<Placed>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // The `div`'s box: it fills the cell. Its padding and children only
        // placed the text inside it, which `prepaint` does.
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // The cell's text, for assistive technology: it names the cell. Rows
        // that draw their own cells (`body`) are not drawn while assistive
        // technology reads the window (`NativeTable::draws_rows`).
        window.report_a11y_text(&self.key.text, bounds);
        // The box relative to the cell's layout, which `layout_bounds` snapped.
        let top = (f32::from(bounds.origin.y - window.element_offset().y) * window.scale_factor())
            .round();
        self.settle(bounds, top, window, cx)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        placed: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint.draw(bounds, placed.as_ref(), window, cx);
    }
}

impl CellText {
    /// Places the text in a cell at `bounds` and reports the cell's hint:
    /// what the element does as it prepaints, also for a row that draws its
    /// cells itself (`body`). `top` is how far down the cell lies in the
    /// layout it is part of, in device pixels: none for a cell laid out on
    /// its own.
    pub(super) fn settle(
        &mut self,
        bounds: Bounds<Pixels>,
        top: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Placed> {
        let placed = self.place(bounds, top, window, cx);
        // The cell is the text's box for a text audit: the line reaches as
        // far right of its own box's start as it is wide, and its glyphs are
        // centred in the line as `paint_line` does (`TextLayout::audit`).
        if let Some(placed) = placed.as_ref()
            && window.audits_text()
        {
            let font = &placed.line.unwrapped_layout;
            let glyphs = (font.ascent + font.descent).min(placed.line_height);
            let ink = Bounds::new(
                placed.bounds.origin + point(px(0.), (placed.line_height - glyphs) / 2.),
                size(placed.line.width(), glyphs),
            );
            let shown = (placed.line.text != self.key.text).then_some(placed.line.text.as_ref());
            window.audit_text(&self.key.text, shown, bounds, ink, placed.line_height);
        }
        // Where `Tips::target` on the `div`, or on the `truncate()` wrapper,
        // would report the part.
        if let Some(hint) = self.hint.take() {
            let area = if hint.whole {
                Some(bounds)
            } else {
                placed.as_ref().map(|placed| placed.bounds)
            };
            if let Some(area) = area {
                hint.tips.report(hint.id, area, hint.text, window, cx);
            }
        }
        placed
    }
}

impl CellPaint {
    /// Paints the cell at `bounds` with the text where `settle` placed it.
    pub(super) fn draw(
        &self,
        bounds: Bounds<Pixels>,
        placed: Option<&Placed>,
        window: &mut Window,
        cx: &mut App,
    ) {
        // As `Style::paint` fills a `div`: a square quad, its border the
        // background's colour, transparent; none for a transparent fill
        // (the heat of an idle reading).
        if let Some(background) = self.background.filter(|fill| !fill.is_transparent()) {
            window.paint_quad(quad(
                bounds,
                Corners::default(),
                background,
                Edges::default(),
                background.opacity(0.),
                BorderStyle::default(),
            ));
        }
        let Some(placed) = placed else {
            return;
        };
        // The `div` hides what overflows it, and so does the `truncate()`
        // wrapper, which is as large as the text's box.
        let clip = if self.truncate {
            bounds.intersect(&placed.bounds)
        } else {
            bounds
        };
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            placed
                .line
                .paint(
                    placed.bounds.origin,
                    placed.line_height,
                    placed.align,
                    Some(placed.bounds),
                    window,
                    cx,
                )
                .ok();
        });
    }
}

/// Whether text at the start or the `end` of its cell is on the right: a
/// right-to-left interface is the mirror image of the other, and text placed
/// here does not go through the layout that mirrors the elements beside it.
fn at_right(end: bool, mirrored: bool) -> bool {
    end != mirrored
}

impl CellText {
    /// Where the `div`'s flex layout and the device-pixel snapping put the
    /// text's box (`gpui::taffy`), and the line it shows. In device pixels:
    /// lengths authored in the style round half toward zero, a measured text
    /// box rounds up, and each box's edges round half toward zero where they
    /// land relative to the cell, which starts on a whole device pixel.
    fn place(
        &mut self,
        bounds: Bounds<Pixels>,
        top: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Placed> {
        let scale = window.scale_factor();
        let rem_size = window.rem_size();
        let device = |value: Pixels| f32::from(value) * scale;
        let width = device(bounds.size.width).round();
        let height = device(bounds.size.height).round();
        let padding = gpui_kit::gpui::round_half_toward_zero(device(self.padding));
        let room = (width - 2. * padding).max(0.);
        self.key.max_width = self.paint.truncate.then(|| px(room / scale));
        let key = &self.key;
        let cached = {
            let mut pool = self.pool.0.borrow_mut();
            pool.sync_metrics(scale, rem_size);
            pool.get(key)
        };
        let (shape, align) = if let Some(shape) = cached {
            let align = self.align.unwrap_or_else(|| window.text_style().text_align);
            (shape, align)
        } else {
            let style = TextStyleRefinement {
                font_size: Some(key.font_size.into()),
                line_height: Some(theme::line_height()),
                color: key.color,
                font_family: key.font_family.clone(),
                text_align: self.align,
                ..Default::default()
            };
            let (shape, align) = window.with_text_style(Some(style), |window| {
                let text_style = window.text_style();
                let font_size = text_style.font_size.to_pixels(rem_size);
                let line_height =
                    window.pixel_snap(text_style.line_height.to_pixels(font_size.into(), rem_size));
                let runs = [text_style.to_run(key.text.len())];
                let (line, shaped_width) = gpui_kit::gpui::shape_single_line_truncated(
                    key.text.clone(),
                    &text_style.font(),
                    font_size,
                    &runs,
                    key.max_width,
                    "…",
                    TruncateFrom::End,
                    window,
                    cx,
                )?;
                Some((
                    CachedShape {
                        line_height,
                        shaped_width,
                        line: Rc::new(line),
                    },
                    text_style.text_align,
                ))
            })?;
            let mut pool = self.pool.0.borrow_mut();
            pool.sync_metrics(scale, rem_size);
            pool.insert(key.clone(), shape.clone());
            (shape, align)
        };
        let CachedShape {
            line,
            shaped_width,
            line_height,
        } = shape;

        let snapped = gpui_kit::gpui::snap_leaf_text_size(size(shaped_width, line_height), scale);
        let box_width = if self.paint.truncate {
            snapped.width.min(room)
        } else {
            snapped.width
        };
        let mirrored = gpui_kit::gpui::is_right_to_left_interface();
        let x = if at_right(self.end, mirrored) {
            width - padding - box_width
        } else {
            padding
        };
        // Centred across the row, then snapped where it lands.
        let y = gpui_kit::gpui::round_half_toward_zero(top + (height - snapped.height) / 2.) - top;
        Some(Placed {
            line,
            line_height,
            bounds: Bounds::new(
                bounds.origin + point(px(x / scale), px(y / scale)),
                size(px(box_width / scale), px(snapped.height / scale)),
            ),
            align,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CachedShape, Rc, SHAPE_GEN_LIMIT, ShapeKey, ShapePool, ShapePoolHandle, SharedString,
        WrappedLine, px,
    };

    fn make_key(text: &'static str, max_width: Option<f32>) -> ShapeKey {
        ShapeKey {
            text: SharedString::new_static(text),
            font_size: px(13.),
            color: None,
            font_family: None,
            max_width: max_width.map(px),
        }
    }

    #[test]
    fn cells_keep_to_the_side_of_their_header_in_either_direction() {
        // Text at the start and figures at the end, then their mirror image.
        assert!(!super::at_right(false, false) && super::at_right(true, false));
        assert!(super::at_right(false, true) && !super::at_right(true, true));
    }

    #[test]
    fn shaped_cells_match_text_style_but_place_each_alignment_independently() {
        let pool = ShapePoolHandle::default();
        let cell = || {
            super::cell_text("1.4".into(), px(13.), px(6.), pool.clone())
                .font_family("Contoso".into())
                .color(gpui_kit::gpui::white())
        };
        let mut left = cell();
        let mut right = cell().end(true).background(gpui_kit::gpui::black());
        left.align(super::TextAlign::Left);
        right.align(super::TextAlign::Right);
        assert!(left.key == right.key);
        assert!(left.key != cell().font_family("Fabrikam".into()).key);
        assert!(left.key != cell().color(gpui_kit::gpui::black()).key);
        let mut larger = cell();
        larger.key.font_size = px(14.);
        assert!(left.key != larger.key);
    }

    #[test]
    fn shape_pool_reuses_fitting_widths_rotates_generations_and_releases() {
        let mut pool = ShapePool::default();
        pool.sync_metrics(1.25, px(16.));
        let shape = CachedShape {
            line_height: px(20.),
            shaped_width: px(42.),
            line: Rc::new(WrappedLine::default()),
        };
        pool.insert(make_key("0.0%", Some(80.)), shape);

        // Exact width, narrower-but-fitting width, and unclipped lookup all hit.
        assert!(pool.get(&make_key("0.0%", Some(80.))).is_some());
        assert!(pool.get(&make_key("0.0%", Some(60.))).is_some());
        assert!(pool.get(&make_key("0.0%", None)).is_some());
        // Narrower than shaped width misses so ellipsis truncation runs.
        assert!(pool.get(&make_key("0.0%", Some(30.))).is_none());

        // Clipped shape (> max_width) only matches its exact truncation width.
        let clipped = CachedShape {
            line_height: px(20.),
            shaped_width: px(120.),
            line: Rc::new(WrappedLine::default()),
        };
        pool.insert(make_key("long-service", Some(80.)), clipped);
        assert!(pool.get(&make_key("long-service", Some(80.))).is_some());
        assert!(pool.get(&make_key("long-service", Some(96.))).is_none());

        // Scale/rem change clears entries.
        pool.sync_metrics(1.5, px(16.));
        assert!(pool.get(&make_key("0.0%", Some(80.))).is_none());

        // Bounded two-generation rotation caps memory and promotes warm hits.
        let handle = ShapePoolHandle::default();
        {
            let mut inner = handle.0.borrow_mut();
            inner.sync_metrics(1.0, px(16.));
            for i in 0..(SHAPE_GEN_LIMIT + 10) {
                let key = ShapeKey {
                    text: format!("v-{i}").into(),
                    font_size: px(13.),
                    color: None,
                    font_family: None,
                    max_width: None,
                };
                inner.insert(
                    key,
                    CachedShape {
                        line_height: px(20.),
                        shaped_width: px(10.),
                        line: Rc::new(WrappedLine::default()),
                    },
                );
            }
        }
        assert!(handle.len() <= SHAPE_GEN_LIMIT * 2);
        handle.release();
        assert_eq!(handle.len(), 0);
        assert_eq!(handle.0.borrow().active.capacity(), 0);
        assert_eq!(handle.0.borrow().warm.capacity(), 0);
    }
}
