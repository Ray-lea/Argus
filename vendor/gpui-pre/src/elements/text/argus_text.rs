//! Argus: text layout caching, first-baseline measurement, styled layout
//! entrypoints, and single-line truncation helpers.

use super::{TextLayout, TextLayoutInner};
use crate::{
    App, Bounds, Font, LayoutId, Pixels, SharedString, Size, Style, TextOverflow, TextRun,
    TruncateFrom, WhiteSpace, Window, WrappedLine,
};
use gpui_util::ResultExt;
use std::borrow::Cow;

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
        let text_style = window.text_style();
        let font_size = text_style.font_size.to_pixels(window.rem_size());
        let line_height = window.pixel_snap(
            text_style
                .line_height
                .to_pixels(font_size.into(), window.rem_size()),
        );

        let runs = if let Some(runs) = runs {
            runs
        } else {
            vec![text_style.to_run(text.len())]
        };
        // Text reports its first baseline, so that containers aligning their
        // items to baselines line up the text rather than the boxes.
        window.request_measured_layout_with_baseline(style, {
            let element_state = self.clone();

            move |known_dimensions, available_space, window, cx| {
                let wrap_width = if text_style.white_space == WhiteSpace::Normal {
                    known_dimensions.width.or(match available_space.width {
                        crate::AvailableSpace::Definite(x) => Some(x),
                        _ => None,
                    })
                } else {
                    None
                };

                let (truncate_width, truncation_affix, truncate_from) =
                    if let Some(text_overflow) = text_style.text_overflow.clone() {
                        let width = known_dimensions.width.or(match available_space.width {
                            crate::AvailableSpace::Definite(x) => match text_style.line_clamp {
                                Some(max_lines) => Some(x * max_lines),
                                None => Some(x),
                            },
                            _ => None,
                        });

                        match text_overflow {
                            TextOverflow::Truncate(s) => (width, s, TruncateFrom::End),
                            TextOverflow::TruncateStart(s) => (width, s, TruncateFrom::Start),
                            TextOverflow::TruncateMiddle(s) => (width, s, TruncateFrom::Middle),
                        }
                    } else {
                        (None, "".into(), TruncateFrom::End)
                    };

                // Include truncation in the cache key. Repeated constrained probes
                // do not need to shape the same ellipsis again. An honest unwrapped
                // measurement also fits wider constraints without any reshaping.
                if let Some(text_layout) = element_state.0.borrow().as_ref()
                    && let Some(size) =
                        text_layout.cached_size(wrap_width, truncate_width, text_style.line_clamp)
                {
                    return (size, text_layout.baseline);
                }

                let (text, runs) = if let Some(truncate_width) = truncate_width {
                    if let Some(max_lines) = text_style.line_clamp
                        && let Some(wrap_width) = wrap_width
                    {
                        cx.text_system()
                            .line_wrapper(text_style.font(), font_size)
                            .truncate_wrapped_line(
                                text.clone(),
                                wrap_width,
                                max_lines,
                                &truncation_affix,
                                &runs,
                                truncate_from,
                            )
                    } else if let Some(unclipped) = window
                        .text_system()
                        .shape_text(text.clone(), font_size, &runs, None, None)
                        .log_err()
                        && unclipped
                            .iter()
                            .all(|line| line.size(line_height).width <= truncate_width)
                    {
                        // The truncation decision below sums per-character advances,
                        // which overestimates the shaped width (no kerning), truncating
                        // text that fits exactly in its measured width. Skip truncation
                        // whenever the honestly-shaped text fits; the shaping result
                        // comes from the line layout cache when the same text was
                        // already measured untruncated this frame.
                        (text.clone(), Cow::Borrowed(&*runs))
                    } else {
                        cx.text_system()
                            .line_wrapper(text_style.font(), font_size)
                            .truncate_line(
                                text.clone(),
                                truncate_width,
                                &truncation_affix,
                                &runs,
                                truncate_from,
                            )
                    }
                } else {
                    (text.clone(), Cow::Borrowed(&*runs))
                };
                let len = text.len();

                let Some(lines) = window
                    .text_system()
                    .shape_text(
                        text,
                        font_size,
                        &runs,
                        wrap_width,            // Wrap if we know the width.
                        text_style.line_clamp, // Limit the number of lines if line_clamp is set.
                    )
                    .log_err()
                else {
                    element_state.0.borrow_mut().replace(TextLayoutInner {
                        lines: Default::default(),
                        len: 0,
                        line_height,
                        wrap_width,
                        truncate_width,
                        size: Some(Size::default()),
                        baseline: None,
                        bounds: None,
                    });
                    return (Size::default(), None);
                };

                let mut size: Size<Pixels> = Size::default();
                for line in &lines {
                    let line_size = line.size(line_height);
                    size.height += line_size.height;
                    size.width = size.width.max(line_size.width).ceil();
                }
                let baseline =
                    first_baseline(&lines, line_height, &text_style.font(), font_size, window);

                element_state.0.borrow_mut().replace(TextLayoutInner {
                    lines,
                    len,
                    line_height,
                    wrap_width,
                    truncate_width,
                    size: Some(size),
                    baseline,
                    bounds: None,
                });

                (size, baseline)
            }
        })
    }

    /// Record `bounds` for a measured layout if measurement ran (a no-op when
    /// layout skipped measurement, e.g. under `Display::None`).
    pub fn prepaint_measured(&self, bounds: Bounds<Pixels>) {
        if let Some(element_state) = self.0.borrow_mut().as_mut() {
            element_state.bounds = Some(bounds);
        }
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
