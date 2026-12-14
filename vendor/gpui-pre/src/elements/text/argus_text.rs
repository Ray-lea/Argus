//! Argus: text layout caching, first-baseline measurement, styled layout
//! entrypoints, and single-line truncation helpers.

use super::{TextLayout, TextLayoutInner};
use crate::{
    App, Bounds, Font, LayoutId, LineWrapperHandle, Pixels, SharedString, Size, Style, TextRun,
    TruncateFrom, Window, WrappedLine, point, px, size,
};
use std::borrow::Cow;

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

    /// Reports `text`, which this layout measured and prepaint placed, to a
    /// frame that records its text (`Window::audit_text`): where its rows
    /// are painted, and what truncation left of it.
    pub fn audit(&self, text: &str, window: &Window) {
        if !window.audits_text() {
            return;
        }
        let inner = self.0.borrow();
        let Some((inner, bounds)) = inner
            .as_ref()
            .and_then(|inner| Some((inner, inner.bounds?)))
        else {
            return;
        };
        let mut ink: Option<Bounds<Pixels>> = None;
        let mut top = bounds.origin.y;
        for line in &inner.lines {
            // The glyphs, not the leading around them: `paint_line` centres
            // the font's ascent and descent in the line. A line set tighter
            // than they reach is taken as it is set.
            let font = &line.layout.unwrapped_layout;
            let glyphs = (font.ascent + font.descent).min(inner.line_height);
            let leading = (inner.line_height - glyphs) / 2.;
            for row in 0..=line.layout.wrap_boundaries.len() {
                let x = crate::row_offset(&line.layout, row, bounds.size.width, inner.align);
                let row_bounds = Bounds::new(
                    point(
                        bounds.origin.x + x,
                        top + inner.line_height * row as f32 + leading,
                    ),
                    size(crate::row_width(&line.layout, row), glyphs),
                );
                ink = Some(ink.map_or(row_bounds, |ink| ink.union(&row_bounds)));
            }
            top += line.size(inner.line_height).height;
        }
        let Some(ink) = ink else {
            return;
        };
        // Truncation shapes another text than the one given, which can be
        // just as long: three letters give way to an ellipsis of three bytes.
        let shown = inner
            .truncate_width
            .map(|_| {
                inner
                    .lines
                    .iter()
                    .map(|line| line.text.as_ref())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .filter(|shown| shown != text);
        window.audit_text(text, shown.as_deref(), bounds, ink, inner.line_height);
    }
}

/// `text`, whose shaped line is `shaped_width` wide, cut short to fit in
/// `truncate_width` with `truncation_affix`. `LineWrapper::truncate_line`
/// decides by the advances of single characters, rounded down, and leaves
/// whole a line that reaches up to a pixel past the box: a line that its
/// shaping puts more than a device pixel past the box is cut short all the
/// same. Where not even the affix fits, nothing is left
/// (`drop_unfitting_affix`).
#[allow(clippy::too_many_arguments)]
pub(super) fn truncate_shaped_line<'a>(
    mut wrapper: LineWrapperHandle,
    text: SharedString,
    shaped_width: Option<Pixels>,
    truncate_width: Pixels,
    truncation_affix: &str,
    runs: &'a [TextRun],
    truncate_from: TruncateFrom,
    font_size: Pixels,
    window: &Window,
) -> (SharedString, Cow<'a, [TextRun]>) {
    let mut cut = wrapper.truncate_line(
        text.clone(),
        truncate_width,
        truncation_affix,
        runs,
        truncate_from,
    );
    let slack = px(1.) / window.scale_factor();
    if cut.0 == text && shaped_width.is_some_and(|width| width > truncate_width + slack) {
        cut = wrapper.truncate_line(
            text,
            truncate_width - px(1.),
            truncation_affix,
            runs,
            truncate_from,
        );
    }
    drop_unfitting_affix(cut, truncation_affix, truncate_width, font_size, window)
}

/// What truncation leaves of a line in `truncate_width` when not even its
/// affix fits there: nothing, rather than an affix reaching out of the box.
/// `truncate_line` keeps the affix alone however narrow the box is.
fn drop_unfitting_affix<'a>(
    (text, runs): (SharedString, Cow<'a, [TextRun]>),
    truncation_affix: &str,
    truncate_width: Pixels,
    font_size: Pixels,
    window: &Window,
) -> (SharedString, Cow<'a, [TextRun]>) {
    if text.is_empty() || text.as_ref() != truncation_affix {
        return (text, runs);
    }
    let width = window
        .text_system()
        .shape_line(text.clone(), font_size, &runs, None)
        .width;
    if width <= truncate_width {
        return (text, runs);
    }
    let empty = runs
        .first()
        .map(|run| TextRun {
            len: 0,
            ..run.clone()
        })
        .into_iter()
        .collect::<Vec<_>>();
    (SharedString::default(), Cow::Owned(empty))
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
        let (truncated, runs) = truncate_shaped_line(
            cx.text_system().line_wrapper(font.clone(), font_size),
            text,
            Some(shaped_width),
            truncate_width,
            truncation_affix,
            runs,
            truncate_from,
            font_size,
            window,
        );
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
