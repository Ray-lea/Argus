//! Argus patch: the style of glyphs in right-to-left text.
//!
//! Painting walks the style runs alongside the glyphs, which works while byte
//! indices only grow. Glyphs of right-to-left text come in visual order, their
//! indices going down, so a run (a faded placeholder, a highlight, an
//! underline) styled the wrong glyphs. In such a line each glyph takes its run
//! by index (`StyleRuns`).
use super::*;

/// What the next glyph's style run is next to the last glyph's.
pub(super) enum StyleStep<'a> {
    /// The same run.
    Same,
    /// Another run, starting at the byte given.
    Run(usize, &'a DecorationRun),
    /// Past the last run.
    Past,
}

/// The style runs of a line, met glyph by glyph in visual order.
pub(super) struct StyleRuns<'a> {
    runs: &'a [DecorationRun],
    next: std::slice::Iter<'a, DecorationRun>,
    backward: bool,
    len: usize,
    current: Option<usize>,
    start: usize,
    end: usize,
}

impl<'a> StyleRuns<'a> {
    pub(super) fn new(runs: &'a [DecorationRun], layout: &LineLayout) -> Self {
        Self {
            runs,
            next: runs.iter(),
            backward: layout.goes_backward(),
            len: layout.len,
            current: None,
            start: 0,
            end: 0,
        }
    }

    /// The run of the glyph for byte `index`.
    pub(super) fn step(&mut self, index: usize) -> StyleStep<'a> {
        if !self.backward {
            // Upstream's walk: runs ending inside a glyph are skipped.
            if index < self.end {
                return StyleStep::Same;
            }
            while let Some(run) = self.next.next() {
                self.start = self.end;
                self.end += run.len as usize;
                if index < self.end {
                    return StyleStep::Run(self.start, run);
                }
            }
            self.start = self.end;
            self.end = self.len;
            return StyleStep::Past;
        }
        let mut end = 0;
        let found = self.runs.iter().enumerate().find_map(|(ix, run)| {
            let start = end;
            end += run.len as usize;
            (index < end).then_some((ix, start, run))
        });
        let ix = found.map_or(usize::MAX, |(ix, _, _)| ix);
        if self.current == Some(ix) {
            return StyleStep::Same;
        }
        self.current = Some(ix);
        match found {
            Some((_, start, run)) => {
                self.start = start;
                self.end = start + run.len as usize;
                StyleStep::Run(start, run)
            }
            None => {
                self.start = end;
                self.end = self.len;
                StyleStep::Past
            }
        }
    }

    /// Whether byte `index` is in the last glyph's run, so a decoration goes
    /// on past a wrap.
    pub(super) fn holds(&self, index: usize) -> bool {
        self.start <= index && index < self.end
    }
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
    let room = width - row_width(layout, row);
    match align {
        TextAlign::Center => room / 2.,
        _ => room,
    }
}

/// How wide row `row` of `layout` is, from its first glyph to the next row's.
pub(crate) fn row_width(layout: &WrappedLineLayout, row: usize) -> Pixels {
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
    end - start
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
