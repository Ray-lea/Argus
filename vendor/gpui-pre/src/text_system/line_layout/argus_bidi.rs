use super::{LineLayout, ShapedGlyph, WrapBoundary, WrappedLineLayout};
use crate::{Pixels, Point, point};

impl LineLayout {
    /// Glyphs are in paint order. A logical byte can be in any run, and
    /// offsets inside a cluster use the next represented byte as before.
    pub(super) fn glyph_at_or_after(&self, index: usize) -> Option<(WrapBoundary, &ShapedGlyph)> {
        let mut next: Option<(WrapBoundary, &ShapedGlyph)> = None;
        for (run_ix, run) in self.runs.iter().enumerate() {
            for (glyph_ix, glyph) in run.glyphs.iter().enumerate() {
                let location = WrapBoundary { run_ix, glyph_ix };
                if glyph.index == index {
                    return Some((location, glyph));
                }
                if glyph.index > index && next.is_none_or(|(_, best)| glyph.index < best.index) {
                    next = Some((location, glyph));
                }
            }
        }
        next
    }
}

impl WrappedLineLayout {
    pub(super) fn position_in_visual_row(
        &self,
        index: usize,
        line_height: Pixels,
    ) -> Option<Point<Pixels>> {
        let layout = &self.unwrapped_layout;
        if index > layout.len {
            return None;
        }
        let (row, x) = match layout.glyph_at_or_after(index) {
            Some((location, glyph)) => (
                self.wrap_boundaries
                    .partition_point(|boundary| *boundary <= location),
                glyph.position.x,
            ),
            None => (self.wrap_boundaries.len(), layout.width),
        };
        let start_x = if row == 0 {
            layout
                .runs
                .iter()
                .find_map(|run| run.glyphs.first().map(|glyph| glyph.position.x))
                .unwrap_or_default()
        } else {
            let start = self.wrap_boundaries[row - 1];
            layout.runs[start.run_ix].glyphs[start.glyph_ix].position.x
        };
        Some(point(x - start_x, row * line_height))
    }
}
