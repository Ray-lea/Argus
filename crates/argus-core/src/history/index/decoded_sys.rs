//! The system values of chunks (v5) and blocks (v6) that series queries
//! decoded, kept with the day's index within a process-wide byte budget so
//! the next query over the same range skips decoding.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const MAX_DECODED_SYS_CACHE_BYTES: usize = 6 * 1024 * 1024;
/// What the decoded values kept by every index take now. Index cache
/// eviction counts it against `INDEX_CACHE_BYTES`.
pub(super) static CACHED_DECODED_SYS_BYTES: AtomicUsize = AtomicUsize::new(0);

/// Decoded values counted against `MAX_DECODED_SYS_CACHE_BYTES` while
/// they live.
pub(in crate::history) struct CachedDecodedSys<T> {
    pub(in crate::history) data: T,
    bytes: usize,
}

impl<T> CachedDecodedSys<T> {
    /// `data`, if `bytes` more fit the budget.
    pub(in crate::history) fn try_new(data: T, bytes: usize) -> Option<Arc<Self>> {
        let mut cur = CACHED_DECODED_SYS_BYTES.load(Ordering::Relaxed);
        loop {
            let next = cur.checked_add(bytes)?;
            if next > MAX_DECODED_SYS_CACHE_BYTES {
                return None;
            }
            match CACHED_DECODED_SYS_BYTES.compare_exchange_weak(
                cur,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return Some(Arc::new(Self { data, bytes })),
                Err(actual) => cur = actual,
            }
        }
    }
}

impl<T> Drop for CachedDecodedSys<T> {
    fn drop(&mut self) {
        CACHED_DECODED_SYS_BYTES.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

/// Channels a decoded chunk keeps at most (`V5DecodedSysChunk`): about
/// 23 KiB per 15-minute chunk. Queries asking for more read the chunk again.
pub(in crate::history) const MAX_CACHED_SYS_COLUMNS: usize = 16;

/// The system values of a settled chunk's frames, for the channels series
/// queries asked for: decoding a chunk yields every channel, but a query
/// reads a few, so keeping all of them would hold mostly unread values.
pub(in crate::history) struct V5DecodedSysChunk {
    pub(in crate::history) ts: Box<[i64]>,
    /// Catalog numbers of the channels kept, ascending.
    pub(in crate::history) cols: Box<[usize]>,
    /// `cols.len()` values per frame.
    pub(in crate::history) values: Box<[f64]>,
    /// The chunk's byte range in `.hist` when it was decoded. A chunk written
    /// frame by frame (degraded mode, no usable `.tail`) grows in place under
    /// the same chunk number; the decoded frames then no longer cover it.
    pub(in crate::history) hist_offset: u32,
    pub(in crate::history) hist_end: u32,
}

impl V5DecodedSysChunk {
    /// Whether this decode still covers `chunk` exactly.
    fn covers(&self, chunk: &v5::V5ChunkRef) -> bool {
        self.hist_offset == chunk.hist_offset
            && self.hist_end == chunk.hist_end
            && self.ts.len() == usize::from(chunk.count)
    }

    fn keeps(&self, want: &[usize]) -> bool {
        want.iter()
            .all(|j| *j == usize::MAX || self.cols.binary_search(j).is_ok())
    }

    /// Visits frames `frames` with the values of `want` (`usize::MAX`: a
    /// channel the catalog lacks, read as `-inf`), or returns `false`
    /// without visiting when a wanted channel is not kept.
    pub(in crate::history) fn visit(
        &self,
        frames: std::ops::Range<usize>,
        want: &[usize],
        scratch: &mut SysRowScratch,
        visit: &mut impl FnMut(i64, &[f64]),
    ) -> bool {
        let SysRowScratch { pos, row } = scratch;
        pos.clear();
        for &j in want {
            pos.push(if j == usize::MAX {
                usize::MAX
            } else {
                match self.cols.binary_search(&j) {
                    Ok(p) => p,
                    Err(_) => return false,
                }
            });
        }
        let n = self.cols.len();
        row.clear();
        row.resize(want.len(), f64::NEG_INFINITY);
        for k in frames.start..frames.end.min(self.ts.len()) {
            let vals = &self.values[k * n..(k + 1) * n];
            for (v, &p) in row.iter_mut().zip(pos.iter()) {
                if p != usize::MAX {
                    *v = vals[p];
                }
            }
            visit(self.ts[k], row);
        }
        true
    }
}

/// Buffers for reading wanted channels out of decoded frames.
#[derive(Default)]
pub(in crate::history) struct SysRowScratch {
    pos: Vec<usize>,
    pub(in crate::history) row: Vec<f64>,
}

/// The channels to keep when a query asking for `want` decodes a chunk whose
/// slot holds `kept`: both, if there are few enough; else what was asked.
pub(in crate::history) fn cached_sys_columns(
    kept: Option<&[usize]>,
    want: &[usize],
) -> Option<Vec<usize>> {
    let mut want: Vec<usize> = want.iter().copied().filter(|&j| j != usize::MAX).collect();
    want.sort_unstable();
    want.dedup();
    if let Some(kept) = kept {
        let mut both: Vec<usize> = kept.iter().chain(&want).copied().collect();
        both.sort_unstable();
        both.dedup();
        if both.len() <= MAX_CACHED_SYS_COLUMNS {
            return Some(both);
        }
    }
    (want.len() <= MAX_CACHED_SYS_COLUMNS).then_some(want)
}

/// A settled chunk's decoded system values. Replaced, not extended, when a
/// query needs channels it lacks; readers keep the `Arc` they took.
pub(in crate::history) type V5SysChunkSlot =
    Arc<std::sync::Mutex<Option<Arc<CachedDecodedSys<V5DecodedSysChunk>>>>>;

/// The decode in `slot`, if it still covers `chunk`.
pub(in crate::history) fn cached_sys_chunk(
    slot: &V5SysChunkSlot,
    chunk: &v5::V5ChunkRef,
) -> Option<Arc<CachedDecodedSys<V5DecodedSysChunk>>> {
    slot.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|d| d.data.covers(chunk))
        .cloned()
}

/// A v6 block's decoded minutes: a sealed day never changes, so set once.
pub(in crate::history) type V6SysBlockSlot =
    Arc<std::sync::OnceLock<Arc<CachedDecodedSys<Arc<[minute_v6::V6DecodedSysMinute]>>>>>;

impl Index {
    /// Gives every settled chunk (v5) or block (v6) a slot for its decoded
    /// values, keeping the decodes that still cover theirs.
    pub(super) fn fit_decoded_sys_slots(&mut self) {
        if self.version == MINUTE_VERSION {
            if self.v6_sys_cache.len() < self.v6_blocks.len() {
                self.v6_sys_cache
                    .resize_with(self.v6_blocks.len(), Default::default);
            }
            self.v6_sys_cache.shrink_to_fit();
        } else if self.version == VERSION {
            let committed_end = self
                .tail_overlay
                .as_ref()
                .map_or(self.valid, |ov| ov.hist_base);
            let settled = self
                .v5_chunks
                .iter()
                .take_while(|c| (c.hist_end as usize) <= committed_end)
                .count();
            self.v5_sys_cache.resize_with(settled, Default::default);
            // Slots shared with an earlier index of this day keep the decode
            // of a chunk that has grown since: give such chunks a slot of
            // their own, which the earlier index's readers do not refill.
            for (slot, chunk) in self.v5_sys_cache.iter_mut().zip(&self.v5_chunks) {
                let stale = slot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .as_ref()
                    .is_some_and(|d| !d.data.covers(chunk));
                if stale {
                    *slot = Default::default();
                }
            }
            self.v5_sys_cache.shrink_to_fit();
        }
    }

    /// Visits minutes `range` of a v6 day with their bands from decoded
    /// blocks, or returns `false` without visiting any when one of the
    /// blocks is not decoded yet.
    pub(in crate::history) fn try_visit_cached_v6_system_minutes(
        &self,
        range: std::ops::Range<usize>,
        mut visit: impl FnMut(i64, &[Band]),
    ) -> bool {
        if range.is_empty() || self.version != MINUTE_VERSION {
            return false;
        }
        let Some((first_b, _)) = self.v6_minute(range.start) else {
            return false;
        };
        let Some((last_b, _)) = self.v6_minute(range.end - 1) else {
            return false;
        };
        if last_b >= self.v6_sys_cache.len()
            || (first_b..=last_b).any(|b| self.v6_sys_cache[b].get().is_none())
        {
            return false;
        }
        for i in range {
            if let Some((b_idx, sub)) = self.v6_minute(i)
                && let Some(blk) = self.v6_sys_cache[b_idx].get()
                && let Some(m) = blk.data.get(sub)
            {
                visit(m.ts, &m.bands);
            }
        }
        true
    }

    /// Visits frames `range` with the values of channels `want` (catalog
    /// numbers; `usize::MAX` or past the catalog: `-inf`) from decoded
    /// chunks, or returns `false` without visiting any when one of the
    /// chunks or channels is not cached.
    pub(in crate::history) fn try_visit_cached_v5_system_frames(
        &self,
        range: std::ops::Range<usize>,
        want: &[usize],
        mut visit: impl FnMut(i64, &[f64]),
    ) -> bool {
        if range.is_empty() || self.version != VERSION {
            return false;
        }
        let Some((first_c, _)) = self.v5_chunk_of_frame(range.start) else {
            return false;
        };
        let Some((last_c, _)) = self.v5_chunk_of_frame(range.end - 1) else {
            return false;
        };
        if last_c >= self.v5_sys_cache.len() {
            return false;
        }
        let want = self.sys_columns(want);
        let mut decoded = Vec::with_capacity(last_c + 1 - first_c);
        for c in first_c..=last_c {
            match cached_sys_chunk(&self.v5_sys_cache[c], &self.v5_chunks[c]) {
                Some(d) if d.data.keeps(&want) => decoded.push(d),
                _ => return false,
            }
        }
        let mut scratch = SysRowScratch::default();
        for (c_idx, cached) in (first_c..=last_c).zip(&decoded) {
            let chunk = &self.v5_chunks[c_idx];
            let lo = range.start.saturating_sub(chunk.first_frame as usize);
            let hi = (range.end.saturating_sub(chunk.first_frame as usize))
                .min(usize::from(chunk.count));
            cached.data.visit(lo..hi, &want, &mut scratch, &mut visit);
        }
        true
    }

    /// `want` with channels the catalog lacks as `usize::MAX`.
    pub(in crate::history) fn sys_columns(&self, want: &[usize]) -> Vec<usize> {
        let n = self.catalog.rows.len();
        want.iter()
            .map(|&j| if j < n { j } else { usize::MAX })
            .collect()
    }

    /// What the decoded values kept by the cached indexes of `dir` take.
    #[cfg(test)]
    pub(in crate::history) fn cached_decoded_sys_bytes_for_dir(dir: &Path) -> usize {
        INDEXES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(p, _)| p.parent() == Some(dir))
            .map(|(_, entry)| {
                entry
                    .idx
                    .v5_sys_cache
                    .iter()
                    .filter_map(|s| {
                        s.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .as_ref()
                            .map(|c| c.bytes)
                    })
                    .sum::<usize>()
                    + entry
                        .idx
                        .v6_sys_cache
                        .iter()
                        .filter_map(|s| s.get().map(|c| c.bytes))
                        .sum::<usize>()
            })
            .sum()
    }
}
