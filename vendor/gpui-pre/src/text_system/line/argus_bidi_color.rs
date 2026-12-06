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
