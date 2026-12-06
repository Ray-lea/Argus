use super::{DecorationRun, Range};

/// Locate styles by logical bytes while the painter walks glyphs visually.
/// Adjacent glyphs in the same run need no search or allocation.
pub(super) struct DecorationCursor<'a> {
    runs: &'a [DecorationRun],
    run: usize,
    bytes: Range<usize>,
    initialized: bool,
}

impl<'a> DecorationCursor<'a> {
    pub(super) fn new(runs: &'a [DecorationRun]) -> Self {
        Self {
            runs,
            run: 0,
            bytes: 0..runs.first().map_or(0, |run| run.len as usize),
            initialized: false,
        }
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.initialized && self.bytes.contains(&index)
    }

    pub(super) fn seek(&mut self, index: usize) -> Option<(&'a DecorationRun, Range<usize>)> {
        self.initialized = true;
        while index < self.bytes.start {
            self.run -= 1;
            self.bytes.end = self.bytes.start;
            self.bytes.start -= self.runs[self.run].len as usize;
        }
        while index >= self.bytes.end {
            if self.run == self.runs.len() {
                return None;
            }
            self.run += 1;
            self.bytes.start = self.bytes.end;
            self.bytes.end += self.runs.get(self.run).map_or(0, |run| run.len as usize);
        }
        Some((&self.runs[self.run], self.bytes.clone()))
    }
}
