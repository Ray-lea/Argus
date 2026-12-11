//! Argus: text layout caching, first-baseline measurement, styled layout
//! entrypoints, and single-line truncation helpers.

use super::{TextLayout, TextLayoutInner};
use crate::{
    App, Bounds, Font, LayoutId, Pixels, SharedString, Size, Style, TextRun, TruncateFrom, Window,
    WrappedLine,
};

impl TextLayout {
    /// A measurement taken over from the last frame shaped nothing in this
    /// one, so its lines are not among the layouts this frame used: a cached
    /// view replaying this frame would not keep them in the line layout
    /// cache, and once the measurement went the next frame to lay the text
    /// out would shape it all again. Counts them as used here, once per
    /// frame that takes the measurement over (see `argus_parked::LineKey`).
    pub(super) fn keep_reused_lines(&self, window: &Window) {
        let mut inner = self.0.borrow_mut();
        let Some(inner) = inner.as_mut().filter(|inner| inner.reused) else {
            return;
        };
        inner.reused = false;
        window.text_system().keep_wrapped_lines(&inner.lines);
    }
}

impl TextLayoutInner {
    pub(super) fn cached_size(
        &self,
        wrap_width: Option<Pixels>,
        truncate_width: Option<Pixels>,
        line_clamp: Option<usize>,
    ) -> Option<Size<Pixels>> {
        let size = self.size?;
        let same_constraints =
            wrap_width == self.wrap_width && truncate_width == self.truncate_width;
        let fits_unwrapped = line_clamp.is_none()
            && self.truncate_width.is_none()
            && self
                .lines
                .iter()
                .all(|line| line.wrap_boundaries.is_empty())
            && wrap_width.is_none_or(|width| width >= size.width)
            && truncate_width.is_none_or(|width| width >= size.width);
        (same_constraints || fits_unwrapped).then_some(size)
    }
}

/// How far the first line's baseline lies below the top, where `paint_line`
/// draws it: the glyphs' ascent and descent centred in the line height. An
/// empty line has no glyphs to measure and takes the font's, as the strut of
/// a CSS line box does, so that an empty text aligns as a line of that font.
pub(super) fn first_baseline(
    lines: &[WrappedLine],
    line_height: Pixels,
    font: &Font,
    font_size: Pixels,
    window: &Window,
) -> Option<Pixels> {
    let layout = &lines.first()?.layout.unwrapped_layout;
    let (ascent, descent) = if layout.ascent > Pixels::ZERO || layout.descent > Pixels::ZERO {
        (layout.ascent, layout.descent)
    } else {
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(font);
        (
            text_system.ascent(font_id, font_size),
            text_system.descent(font_id, font_size).abs(),
        )
    };
    Some((line_height - ascent - descent) / 2. + ascent)
}

impl TextLayout {
    /// Request a measured layout for `text` using the given `style` and the
    /// window's current text style, reporting the first line's baseline.
    pub fn layout_with_style(
        &self,
        style: Style,
        text: SharedString,
        runs: Option<Vec<TextRun>>,
        window: &mut Window,
        _: &mut App,
    ) -> LayoutId {
        window.request_keyed_baseline(
            &style,
            self.measurement(text, runs, window),
            super::TextMeasure::reuse_measurement,
            super::TextMeasure::measure,
        )
    }

    /// Record `bounds` for a measured layout if measurement ran (a no-op when
    /// layout skipped measurement, e.g. under `Display::None`).
    pub fn prepaint_measured(&self, bounds: Bounds<Pixels>, window: &Window) {
        if let Some(element_state) = self.0.borrow_mut().as_mut() {
            element_state.bounds = Some(bounds);
        }
        self.keep_reused_lines(window);
    }
}

/// Shape a single line of text, truncating it with `truncation_affix` when
/// `truncate_width` is given and the unclipped line exceeds it.
///
/// Returns `(line, unclipped_width)` or `None` if shaping fails.
pub fn shape_single_line_truncated(
    text: SharedString,
    font: &Font,
    font_size: Pixels,
    runs: &[TextRun],
    truncate_width: Option<Pixels>,
    truncation_affix: &str,
    truncate_from: TruncateFrom,
    window: &Window,
    cx: &App,
) -> Option<(WrappedLine, Pixels)> {
    let line = window
        .text_system()
        .shape_text(text.clone(), font_size, runs, None, None)
        .ok()?
        .into_iter()
        .next()?;
    let shaped_width = line.width();
    let line = if let Some(truncate_width) = truncate_width
        && shaped_width > truncate_width
    {
        let (truncated, runs) = cx
            .text_system()
            .line_wrapper(font.clone(), font_size)
            .truncate_line(text, truncate_width, truncation_affix, runs, truncate_from);
        window
            .text_system()
            .shape_text(truncated, font_size, &runs, None, None)
            .ok()?
            .into_iter()
            .next()?
    } else {
        line
    };
    Some((line, shaped_width))
}
