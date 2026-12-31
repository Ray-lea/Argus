//! Retire spill chunks after a complex view has gone away. The caller has
//! dropped every value, including those from nested draws, before trimming.
use std::time::{Duration, Instant};

const KEEP_FOR: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct IdleChunks {
    since: Option<Instant>,
    peak: usize,
}

impl IdleChunks {
    /// Chunks are filled in order. Keep the largest prefix used during the
    /// whole interval, with room for an ordinary draw and its first spill.
    pub(super) fn trim<T>(
        &mut self,
        chunks: &mut Vec<T>,
        used: usize,
        now: impl FnOnce() -> Instant,
    ) {
        let keep = used.max(2);
        if keep >= chunks.len() {
            *self = Self::default();
            return;
        }
        let now = now();
        self.peak = self.peak.max(keep);
        if now.duration_since(*self.since.get_or_insert(now)) >= KEEP_FOR {
            chunks.truncate(self.peak);
            *self = Self::default();
        }
    }
}
