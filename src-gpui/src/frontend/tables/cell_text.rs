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

/// Cached shaped single-line output shared across scroll frames of a `CellSpec`.
#[derive(Clone)]
struct CachedShape {
    scale: f32,
    rem_size: Pixels,
    max_width: Option<Pixels>,
    untruncated: bool,
    line_height: Pixels,
    shaped_width: Pixels,
    line: Rc<WrappedLine>,
}

impl CachedShape {
    fn matches(&self, scale: f32, rem_size: Pixels, max_width: Option<Pixels>) -> bool {
        self.scale == scale
            && self.rem_size == rem_size
            && (self.max_width == max_width
                || (self.untruncated && max_width.is_none_or(|limit| self.shaped_width <= limit)))
    }
}

/// Shared handle to a `CellSpec`'s cached shaped line.
#[derive(Clone)]
pub(super) struct ShapeHandle(Rc<RefCell<Option<CachedShape>>>);

/// Lazily initialized shaped-line slot carried on `CellSpec`. Semantic equality
/// on `CellSpec` ignores this derived cache.
#[derive(Clone, Default)]
pub(super) struct ShapeSlot(Option<ShapeHandle>);

impl std::fmt::Debug for ShapeSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ShapeSlot")
    }
}

impl PartialEq for ShapeSlot {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl ShapeSlot {
    pub(super) fn handle(&mut self) -> ShapeHandle {
        self.0
            .get_or_insert_with(|| ShapeHandle(Rc::new(RefCell::new(None))))
            .clone()
    }

    #[cfg(test)]
    pub(super) fn has_handle(&self) -> bool {
        self.0.is_some()
    }
}

/// What the cell's `div` and its text showed.
pub(super) struct CellText {
    text: SharedString,
    /// The `div`'s text style over the one it inherits.
    style: TextStyleRefinement,
    background: Option<Hsla>,
    /// The `div`'s padding on either side.
    padding: Pixels,
    /// The text at the end of the cell (`justify_end`).
    end: bool,
    /// The text in a `truncate()` wrapper: cut short with an ellipsis when
    /// it does not fit, and clipped to the wrapper.
    truncate: bool,
    hint: Option<Hint>,
    cache: Option<ShapeHandle>,
}

/// The cell's `title`, which the row under the pointer reports (`tips`).
struct Hint {
    tips: tips::Tips,
    id: u64,
    text: SharedString,
    /// Over the whole cell rather than the text's own box.
    whole: bool,
}

pub(super) fn cell_text(text: SharedString, font_size: Pixels, padding: Pixels) -> CellText {
    CellText {
        text,
        style: TextStyleRefinement {
            font_size: Some(font_size.into()),
            line_height: Some(theme::line_height()),
            ..Default::default()
        },
        background: None,
        padding,
        end: false,
        truncate: false,
        hint: None,
        cache: None,
    }
}

impl CellText {
    pub(super) fn color(mut self, color: Hsla) -> Self {
        self.style.color = Some(color);
        self
    }
    pub(super) fn font_family(mut self, family: SharedString) -> Self {
        self.style.font_family = Some(family);
        self
    }
    pub(super) fn background(mut self, background: Hsla) -> Self {
        self.background = Some(background);
        self
    }
    pub(super) fn end(mut self, end: bool) -> Self {
        self.end = end;
        self
    }
    pub(super) fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    pub(super) fn with_cache(mut self, cache: ShapeHandle) -> Self {
        self.cache = Some(cache);
        self
    }
    /// The alignment the text would inherit from the cell's box, for a cell
    /// that is drawn without one (`body`).
    pub(super) fn align(&mut self, align: TextAlign) {
        self.style.text_align = Some(align);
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

impl IntoElement for CellText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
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
        window.report_a11y_text(&self.text, bounds);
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
        self.draw(bounds, placed.as_ref(), window, cx);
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

impl CellText {
    /// Where the `div`'s flex layout and the device-pixel snapping put the
    /// text's box (`gpui::taffy`), and the line it shows. In device pixels:
    /// lengths authored in the style round half toward zero, a measured text
    /// box rounds up, and each box's edges round half toward zero where they
    /// land relative to the cell, which starts on a whole device pixel.
    fn place(
        &self,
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
        let max_width = self.truncate.then(|| px(room / scale));

        let cached = self.cache.as_ref().and_then(|slot| {
            let guard = slot.0.borrow();
            let shape = guard.as_ref()?;
            shape
                .matches(scale, rem_size, max_width)
                .then(|| (shape.line.clone(), shape.shaped_width, shape.line_height))
        });

        let (line, shaped_width, line_height, align) =
            if let Some((line, shaped_width, line_height)) = cached {
                let align = self
                    .style
                    .text_align
                    .unwrap_or_else(|| window.text_style().text_align);
                (line, shaped_width, line_height, align)
            } else {
                window.with_text_style(Some(self.style.clone()), |window| {
                    let text_style = window.text_style();
                    let font_size = text_style.font_size.to_pixels(rem_size);
                    let line_height = window
                        .pixel_snap(text_style.line_height.to_pixels(font_size.into(), rem_size));
                    let runs = [text_style.to_run(self.text.len())];
                    let (line, shaped_width) = gpui_kit::gpui::shape_single_line_truncated(
                        self.text.clone(),
                        &text_style.font(),
                        font_size,
                        &runs,
                        max_width,
                        "…",
                        TruncateFrom::End,
                        window,
                        cx,
                    )?;
                    let line = Rc::new(line);
                    if let Some(slot) = &self.cache {
                        *slot.0.borrow_mut() = Some(CachedShape {
                            scale,
                            rem_size,
                            max_width,
                            untruncated: max_width.is_none_or(|limit| shaped_width <= limit),
                            line_height,
                            shaped_width,
                            line: line.clone(),
                        });
                    }
                    Some((line, shaped_width, line_height, text_style.text_align))
                })?
            };

        let snapped = gpui_kit::gpui::snap_leaf_text_size(size(shaped_width, line_height), scale);
        let box_width = if self.truncate {
            snapped.width.min(room)
        } else {
            snapped.width
        };
        let x = if self.end {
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
    use super::{CachedShape, Rc, ShapeSlot, WrappedLine, px};

    #[test]
    fn cached_shapes_reuse_matching_or_fitting_widths_and_invalidate_on_scale_or_clip() {
        let fit = CachedShape {
            scale: 1.25,
            rem_size: px(16.),
            max_width: Some(px(80.)),
            untruncated: true,
            line_height: px(20.),
            shaped_width: px(42.),
            line: Rc::new(WrappedLine::default()),
        };
        assert!(fit.matches(1.25, px(16.), Some(px(80.))));
        assert!(fit.matches(1.25, px(16.), Some(px(60.))));
        assert!(fit.matches(1.25, px(16.), None));
        assert!(!fit.matches(1.25, px(16.), Some(px(30.))));
        assert!(!fit.matches(1.5, px(16.), Some(px(80.))));
        assert!(!fit.matches(1.25, px(14.), Some(px(80.))));

        let clipped = CachedShape {
            untruncated: false,
            shaped_width: px(120.),
            ..fit
        };
        assert!(clipped.matches(1.25, px(16.), Some(px(80.))));
        assert!(!clipped.matches(1.25, px(16.), Some(px(96.))));

        let mut slot = ShapeSlot::default();
        assert!(!slot.has_handle());
        let first = slot.handle();
        let second = slot.handle();
        assert!(slot.has_handle());
        assert!(Rc::ptr_eq(&first.0, &second.0));
    }
}
