//! Argus patch: a right-to-left paragraph wrapped in reading order.
//!
//! Upstream wraps a shaped line by slicing its glyphs from the left, in visual
//! order. A right-to-left paragraph reads from the right, so its first visual
//! slice is the end of the text and its lines came out bottom to top. Here the
//! paragraph is broken in logical order, each line is laid out on its own, and
//! the lines are joined left to right in reading order: the wrap boundaries
//! fall between them and painting draws each one as a line of its own.
use super::*;
use unicode_segmentation::UnicodeSegmentation as _;

static RIGHT_TO_LEFT_INTERFACE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Sets whether the interface is written in a right-to-left language. Its
/// sentences may start with a Latin name ("Argus …"); while it is, any text
/// holding a right-to-left letter is a right-to-left paragraph.
pub fn set_right_to_left_interface(right_to_left: bool) {
    if RIGHT_TO_LEFT_INTERFACE.swap(right_to_left, std::sync::atomic::Ordering::AcqRel)
        != right_to_left
    {
        DIRECTION_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }
}

/// Advances each time the interface changes direction: a line laid out
/// before may read the other way now, so the layout caches start anew
/// (`LineLayoutCache::clear_if_font_generation_changed`).
static DIRECTION_GENERATION: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn direction_generation() -> usize {
    DIRECTION_GENERATION.load(std::sync::atomic::Ordering::Acquire)
}

/// Whether the interface is written in a right-to-left language.
pub fn is_right_to_left_interface() -> bool {
    RIGHT_TO_LEFT_INTERFACE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether `c` is a Hebrew or Arabic letter: a strong right-to-left
/// character. Digits and signs of those blocks (Arabic-Indic digits are of
/// bidi class AN) are not.
/// ponytail: block ranges and `is_alphabetic` stand in for the bidi classes;
/// the rarer right-to-left scripts are left to right here.
fn right_to_left_letter(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF) && c.is_alphabetic()
}

/// Whether `text` is a right-to-left paragraph: its first strong character is
/// Hebrew or Arabic (rules P2 and P3 of the Unicode bidi algorithm), or, in a
/// right-to-left interface, it holds such a letter at all. The platform text
/// system lays such a line out right to left.
pub fn is_right_to_left_paragraph(text: &str) -> bool {
    if is_right_to_left_interface() {
        return text.chars().any(right_to_left_letter);
    }
    text.chars()
        .find_map(|c| {
            if right_to_left_letter(c) {
                Some(true)
            } else {
                c.is_alphabetic().then_some(false)
            }
        })
        .unwrap_or(false)
}

/// The font runs of `runs` that cover `range` of their text.
fn runs_in(runs: &[FontRun], range: Range<usize>) -> SmallVec<[FontRun; 4]> {
    let mut out = SmallVec::new();
    let mut start = 0;
    for run in runs {
        let end = start + run.len;
        let len = end.min(range.end).saturating_sub(start.max(range.start));
        if len > 0 {
            out.push(FontRun {
                len,
                font_id: run.font_id,
            });
        }
        start = end;
    }
    out
}

/// The end of `text[start..end]` without its trailing whitespace, which a
/// line break leaves at the end of a line and which would push a right-to-left
/// line off its edge. A line of whitespace alone (between two separators)
/// trims to its start.
fn trimmed_end(text: &str, start: usize, end: usize) -> usize {
    start + text[start..end].trim_end().len()
}

impl LineLayoutCache {
    /// `text` wrapped at `wrap_width` in reading order, when it is a
    /// right-to-left paragraph of a single line that needs more than one line.
    pub(super) fn wrap_right_to_left(
        &self,
        text: &str,
        font_size: Pixels,
        runs: &[FontRun],
        wrap_width: Pixels,
        max_lines: Option<usize>,
    ) -> Option<(Arc<LineLayout>, SmallVec<[WrapBoundary; 1]>)> {
        if !is_right_to_left_paragraph(text) || text.contains(['\n', '\r']) {
            return None;
        }
        let layout = |range: Range<usize>| {
            self.layout_line::<String>(
                text[range.clone()].to_owned(),
                font_size,
                &runs_in(runs, range),
                None,
            )
        };
        // A paragraph that fits on one line needs no breaks: shaped once, as
        // it is anyway when it is drawn unwrapped.
        if layout(0..text.len()).width <= wrap_width {
            return None;
        }
        let max_lines = max_lines.map(|max_lines| max_lines.max(1));
        // Greedy breaks: each line takes the words that fit. A word wider than
        // the line goes on a line of its own.
        // ponytail: shapes each candidate line, cached per frame: the work per
        // line grows with the square of its length, bounded by the wrap width
        // and the line limit; a width table per break if long lines show up.
        let mut starts = vec![0];
        let mut candidate = None;
        for end in LineWrapper::break_indices(text).filter(|end| *end > 0 && *end < text.len()) {
            if max_lines.is_some_and(|max_lines| starts.len() >= max_lines) {
                break;
            }
            let start = *starts.last().unwrap();
            if layout(start..trimmed_end(text, start, end)).width > wrap_width
                && let Some(previous) = candidate.take()
            {
                starts.push(previous);
            }
            candidate = Some(end);
        }
        let start = *starts.last().unwrap();
        if max_lines.is_none_or(|max_lines| starts.len() < max_lines)
            && layout(start..text.len()).width > wrap_width
            && let Some(previous) = candidate.filter(|previous| *previous > start)
        {
            starts.push(previous);
        }
        // A word wider than the line, alone on its line, breaks between
        // grapheme clusters, as upstream breaks it.
        let mut split = Vec::with_capacity(starts.len());
        for (line_ix, start) in starts.iter().copied().enumerate() {
            split.push(start);
            let end = starts
                .get(line_ix + 1)
                .map_or(text.len(), |next| trimmed_end(text, start, *next));
            if layout(start..end).width <= wrap_width {
                continue;
            }
            let mut line_start = start;
            let mut previous = start;
            for (offset, _) in text[start..end].grapheme_indices(true).skip(1) {
                let boundary = start + offset;
                if layout(line_start..boundary).width > wrap_width && previous > line_start {
                    split.push(previous);
                    line_start = previous;
                }
                previous = boundary;
            }
            if layout(line_start..end).width > wrap_width && previous > line_start {
                split.push(previous);
            }
        }
        let mut starts = split;
        if let Some(max_lines) = max_lines {
            starts.truncate(max_lines);
        }
        if starts.len() < 2 {
            return None;
        }

        let mut joined = LineLayout {
            font_size,
            len: text.len(),
            ..Default::default()
        };
        let mut boundaries = SmallVec::new();
        for (line_ix, start) in starts.iter().copied().enumerate() {
            let end = starts
                .get(line_ix + 1)
                .map_or(text.len(), |next| trimmed_end(text, start, *next));
            let line = layout(start..end);
            // A line of whitespace alone adds no glyphs: its boundary would
            // repeat the next one, which painting would then never reach.
            let boundary = WrapBoundary {
                run_ix: joined.runs.len(),
                glyph_ix: 0,
            };
            if line_ix > 0 && boundaries.last() != Some(&boundary) {
                boundaries.push(boundary);
            }
            for run in line.runs.iter().filter(|run| !run.glyphs.is_empty()) {
                joined.runs.push(ShapedRun {
                    font_id: run.font_id,
                    glyphs: run
                        .glyphs
                        .iter()
                        .map(|glyph| ShapedGlyph {
                            position: point(glyph.position.x + joined.width, glyph.position.y),
                            index: glyph.index + start,
                            ..glyph.clone()
                        })
                        .collect(),
                });
            }
            joined.width += line.width;
            joined.ascent = joined.ascent.max(line.ascent);
            joined.descent = joined.descent.max(line.descent);
        }
        Some((Arc::new(joined), boundaries))
    }
}
