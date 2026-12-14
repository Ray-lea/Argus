//! Argus patch: positions of byte indices in right-to-left text.
//!
//! Upstream finds an index's glyph as the first, in visual order, whose index
//! is at least the one asked for, and a wrapped line's start at its first
//! byte. Both hold while indices only grow. Glyphs of right-to-left text come
//! in visual order with their indices going down: there the glyph for an index
//! is the one with the smallest index not below it, and a wrapped line starts
//! at its wrap boundary, its leftmost glyph.
use super::*;
use itertools::Itertools;

impl LineLayout {
    /// Whether the glyphs go back in the text anywhere.
    pub(crate) fn goes_backward(&self) -> bool {
        self.runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
            .tuple_windows()
            .any(|(previous, next)| next < previous)
    }

    /// The glyph for byte `index` in a line whose glyphs go back: the first
    /// with the smallest index not below `index`.
    pub(super) fn glyph_at_or_after(&self, index: usize) -> Option<((usize, usize), &ShapedGlyph)> {
        let mut found: Option<((usize, usize), &ShapedGlyph)> = None;
        for (run_ix, run) in self.runs.iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                if glyph.index >= index && found.is_none_or(|(_, best)| glyph.index < best.index) {
                    if glyph.index == index {
                        return Some(((run_ix, glyph_ix), glyph));
                    }
                    found = Some(((run_ix, glyph_ix), glyph));
                }
            }
        }
        found
    }
}

impl WrappedLineLayout {
    /// `position_for_index` for a layout whose glyphs go back.
    pub(super) fn position_for_index_backward(
        &self,
        index: usize,
        line_height: Pixels,
    ) -> Option<Point<Pixels>> {
        let layout = &self.unwrapped_layout;
        let line_left = |line_ix: usize| {
            let (run_ix, glyph_ix) = line_ix.checked_sub(1).map_or((0, 0), |previous| {
                let boundary = self.wrap_boundaries[previous];
                (boundary.run_ix, boundary.glyph_ix)
            });
            layout
                .runs
                .get(run_ix)
                .and_then(|run| run.glyphs.get(glyph_ix))
                .map_or(px(0.), |glyph| glyph.position.x)
        };
        let line_of = |at: (usize, usize)| {
            self.wrap_boundaries
                .iter()
                .take_while(|boundary| (boundary.run_ix, boundary.glyph_ix) <= at)
                .count()
        };
        let Some((at, glyph)) = layout.glyph_at_or_after(index) else {
            if index > layout.len {
                return None;
            }
            // The end of the text: after its last character, which is right
            // of it when it reads left to right (its glyph follows one with
            // a smaller index) and left of it otherwise.
            let glyphs = layout
                .runs
                .iter()
                .enumerate()
                .flat_map(|(run_ix, run)| {
                    run.glyphs
                        .iter()
                        .enumerate()
                        .map(move |(glyph_ix, glyph)| ((run_ix, glyph_ix), glyph))
                })
                .collect::<Vec<_>>();
            let Some(last) = glyphs
                .iter()
                .enumerate()
                .max_by_key(|(k, (_, glyph))| (glyph.index, std::cmp::Reverse(*k)))
                .map(|(k, _)| k)
            else {
                return Some(point(px(0.), px(0.)));
            };
            let (at, glyph) = glyphs[last];
            let line_ix = line_of(at);
            let same_line = |k: usize| glyphs.get(k).filter(|(at, _)| line_of(*at) == line_ix);
            let left_to_right = last
                .checked_sub(1)
                .and_then(same_line)
                .is_some_and(|(_, previous)| previous.index < glyph.index);
            let x = if left_to_right {
                same_line(last + 1).map_or(
                    if line_ix == self.wrap_boundaries.len() {
                        layout.width
                    } else {
                        glyph.position.x
                    },
                    |(_, next)| next.position.x,
                )
            } else {
                glyph.position.x
            };
            return Some(point(x - line_left(line_ix), line_ix as f32 * line_height));
        };
        let line_ix = line_of(at);
        Some(point(
            glyph.position.x - line_left(line_ix),
            line_ix as f32 * line_height,
        ))
    }
}

impl WrappedLineLayout {
    /// The byte where each wrapped row after the first starts in the text:
    /// the smallest index among its glyphs. A row's wrap boundary is its
    /// leftmost glyph, which in right-to-left text is its last character.
    pub fn row_start_indices(&self) -> Vec<usize> {
        let layout = &self.unwrapped_layout;
        let glyphs = layout.runs.iter().enumerate().flat_map(|(run_ix, run)| {
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(glyph_ix, glyph)| ((run_ix, glyph_ix), glyph.index))
        });
        let mut starts = vec![usize::MAX; self.wrap_boundaries.len()];
        for (at, index) in glyphs {
            let row = self
                .wrap_boundaries
                .iter()
                .take_while(|boundary| (boundary.run_ix, boundary.glyph_ix) <= at)
                .count();
            if let Some(start) = row.checked_sub(1).and_then(|row| starts.get_mut(row)) {
                *start = (*start).min(index);
            }
        }
        starts
            .into_iter()
            .map(|start| start.min(layout.len))
            .collect()
    }
}
