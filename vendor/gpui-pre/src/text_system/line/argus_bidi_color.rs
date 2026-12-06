//! Argus patch: the colour of glyphs in right-to-left text.
//!
//! Painting walks the style runs alongside the glyphs, which works while byte
//! indices only grow. Glyphs of right-to-left text come in visual order, their
//! indices going down, so a run (a faded placeholder, a highlight) coloured the
//! wrong glyphs. In such a line each glyph takes its run's colour by index.
use super::*;

/// The colour of the style run holding byte `index`, if any run does.
pub(super) fn color_at(runs: &[DecorationRun], index: usize) -> Option<Hsla> {
    let mut end = 0;
    runs.iter().find_map(|run| {
        end += run.len as usize;
        (index < end).then_some(run.color)
    })
}

/// `align` in the interface's direction: a right-to-left interface lays out
/// as the mirror image of a left-to-right one (`crate::taffy`'s
/// `argus_mirror`), so text starts at the right of its box and figures
/// aligned to the right end at its left.
pub(crate) fn mirrored(align: &TextAlign) -> TextAlign {
    let mirrored = crate::is_right_to_left_interface() && !PAINTING_PHYSICAL.get();
    match align {
        TextAlign::Left if mirrored => TextAlign::Right,
        TextAlign::Right if mirrored => TextAlign::Left,
        other => *other,
    }
}

/// How far right of its box's left edge row `row` of `layout` is painted in
/// a box `width` wide, `align` being the alignment `mirrored` gave. Hit
/// testing and caret positions (`TextLayout::index_for_position`,
/// `position_for_index`) measure from the row's start.
pub(crate) fn row_offset(
    layout: &WrappedLineLayout,
    row: usize,
    width: Pixels,
    align: TextAlign,
) -> Pixels {
    if matches!(align, TextAlign::Left) {
        return Pixels::ZERO;
    }
    let edge = |boundary: Option<&WrapBoundary>| {
        boundary.map(|boundary| {
            layout.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix]
                .position
                .x
        })
    };
    let start = row
        .checked_sub(1)
        .and_then(|row| edge(layout.wrap_boundaries.get(row)))
        .unwrap_or_default();
    let end = edge(layout.wrap_boundaries.get(row)).unwrap_or(layout.unwrapped_layout.width);
    let room = width - (end - start);
    match align {
        TextAlign::Center => room / 2.,
        _ => room,
    }
}

thread_local! {
    static PAINTING_PHYSICAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Prepaints or paints with `f` what a part of the interface laid out left to
/// right in any interface holds (`Window::keep_physical_layout`): its text
/// keeps the alignment it asks for.
pub fn paint_physical<R>(f: impl FnOnce() -> R) -> R {
    let outer = PAINTING_PHYSICAL.replace(true);
    let result = f();
    PAINTING_PHYSICAL.set(outer);
    result
}
