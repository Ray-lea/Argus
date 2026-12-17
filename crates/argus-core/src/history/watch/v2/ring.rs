//! Copy-on-write columnar observation ring (`WatchEntryRing`) for Process Watch v2.

use super::{
    super::{WatchRun, WatchState, chunks::MetricField, store::Entry},
    SEG_POINTS, WatchSegment, empty_entry,
};
use crate::identity::ProcessBirthMs;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug)]
struct FrontSegMeta {
    seqs: [u64; SEG_POINTS],
    ts: [i64; SEG_POINTS],
}

impl FrontSegMeta {
    fn from_segment(seg: &WatchSegment) -> Self {
        let mut meta = Self {
            seqs: [0; SEG_POINTS],
            ts: [0; SEG_POINTS],
        };
        seg.decode_seqs_and_timestamps(&mut meta.seqs, &mut meta.ts);
        meta
    }
}

/// Copy-on-write ring of immutable compressed 128-point [`WatchSegment`]s plus an open
/// tail chunk (`< 128` points), caching only `(seq, ts)` for the front segment and the
/// latest `back` entry for `O(1)` zero-allocation front checks, pops, and snapshot clones.
#[derive(Debug)]
pub(crate) struct WatchEntryRing {
    sealed: Arc<VecDeque<Arc<WatchSegment>>>,
    tail: Arc<Vec<Entry>>,
    head_skip: usize,
    len: usize,
    front_seg_meta: Option<Arc<FrontSegMeta>>,
    back_cache: Option<Entry>,
}

impl Clone for WatchEntryRing {
    fn clone(&self) -> Self {
        Self {
            sealed: Arc::clone(&self.sealed),
            tail: Arc::clone(&self.tail),
            head_skip: self.head_skip,
            len: self.len,
            front_seg_meta: self.front_seg_meta.clone(),
            back_cache: self.back_cache,
        }
    }
}

impl Default for WatchEntryRing {
    fn default() -> Self {
        Self::new()
    }
}

impl WatchEntryRing {
    pub(in crate::history::watch) fn new() -> Self {
        Self {
            sealed: Arc::new(VecDeque::new()),
            tail: Arc::new(Vec::new()),
            head_skip: 0,
            len: 0,
            front_seg_meta: None,
            back_cache: None,
        }
    }

    pub(in crate::history::watch) fn from_segments_and_tail(
        segments: VecDeque<Arc<WatchSegment>>,
        head_skip: usize,
        tail: Vec<Entry>,
    ) -> Self {
        let skip = if segments.is_empty() { 0 } else { head_skip };
        let seg_points: usize = segments.iter().map(|s| s.len()).sum();
        let len = seg_points.saturating_sub(skip) + tail.len();
        if len == 0 {
            return Self::new();
        }
        let front_seg_meta = segments
            .front()
            .map(|first_seg| Arc::new(FrontSegMeta::from_segment(first_seg)));
        let back_cache = if let Some(&last_tail) = tail.last() {
            Some(last_tail)
        } else {
            segments
                .back()
                .and_then(|last_seg| last_seg.entry_at(last_seg.len() - 1))
        };
        Self {
            sealed: Arc::new(segments),
            tail: Arc::new(tail),
            head_skip: skip,
            len,
            front_seg_meta,
            back_cache,
        }
    }

    pub(in crate::history::watch) fn from_entries(entries: Vec<Entry>) -> Self {
        if entries.is_empty() {
            return Self::new();
        }
        let full = entries.len() / SEG_POINTS;
        let mut segments = VecDeque::with_capacity(full);
        let mut scratch = Vec::with_capacity(1600);
        let mut col_scratch = Vec::with_capacity(1400);
        for chunk in entries[..full * SEG_POINTS].as_chunks::<SEG_POINTS>().0 {
            segments.push_back(Arc::new(WatchSegment::encode_into(
                chunk,
                &mut scratch,
                &mut col_scratch,
            )));
        }
        let tail = entries[full * SEG_POINTS..].to_vec();
        Self::from_segments_and_tail(segments, 0, tail)
    }

    pub(in crate::history::watch) fn memory(&self) -> crate::diagnostics::memory::Estimate {
        let bytes = self.sealed.capacity() * size_of::<Arc<WatchSegment>>()
            + self
                .sealed
                .iter()
                .map(|s| size_of::<WatchSegment>() + s.data.len())
                .sum::<usize>()
            + self.tail.capacity() * size_of::<Entry>();
        crate::diagnostics::memory::Estimate::new(self.len, bytes)
    }

    #[cfg(test)]
    #[inline]
    pub(in crate::history::watch) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    #[inline]
    pub(in crate::history::watch) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[cfg(test)]
    pub(in crate::history::watch) fn front(&self) -> Option<Entry> {
        if self.len == 0 {
            return None;
        }
        if let Some(first_seg) = self.sealed.front() {
            first_seg.entry_at(self.head_skip)
        } else {
            self.tail.get(self.head_skip).copied()
        }
    }

    #[inline]
    pub(in crate::history::watch) fn front_seq(&self) -> Option<u64> {
        if self.len == 0 {
            return None;
        }
        if !self.sealed.is_empty() {
            self.front_seg_meta.as_ref().map(|m| m.seqs[self.head_skip])
        } else {
            self.tail.get(self.head_skip).map(|e| e.seq)
        }
    }

    #[inline]
    pub(in crate::history::watch) fn front_ts(&self) -> Option<i64> {
        if self.len == 0 {
            return None;
        }
        if !self.sealed.is_empty() {
            self.front_seg_meta.as_ref().map(|m| m.ts[self.head_skip])
        } else {
            self.tail.get(self.head_skip).map(|e| e.point.ts)
        }
    }

    #[inline]
    pub(in crate::history::watch) fn back(&self) -> Option<&Entry> {
        self.back_cache.as_ref()
    }

    #[inline]
    pub(in crate::history::watch) fn sealed_segments(&self) -> &VecDeque<Arc<WatchSegment>> {
        &self.sealed
    }

    #[inline]
    pub(in crate::history::watch) fn head_skip(&self) -> usize {
        self.head_skip
    }

    /// Replaces the front sealed segment after compacting an expired prefix (`0..head_skip`),
    /// resetting `head_skip` to `0` and refreshing `front_seg_meta`.
    pub(in crate::history::watch) fn replace_front_segment(&mut self, seg: Arc<WatchSegment>) {
        let Some(old_first) = self.sealed.front() else {
            return;
        };
        let old_visible = old_first.len().saturating_sub(self.head_skip);
        let new_len = seg.len();
        self.front_seg_meta = Some(Arc::new(FrontSegMeta::from_segment(&seg)));
        Arc::make_mut(&mut self.sealed)[0] = seg;
        self.head_skip = 0;
        self.len = self.len + new_len - old_visible;
        if self.sealed.len() == 1 && self.tail.is_empty() {
            self.back_cache = self.sealed[0].entry_at(new_len.saturating_sub(1));
        }
    }

    /// Appends an already-encoded sealed segment during crash-recovery reopen.
    pub(in crate::history::watch) fn push_recovered_segment(&mut self, seg: Arc<WatchSegment>) {
        if self.sealed.is_empty() {
            self.head_skip = 0;
            self.front_seg_meta = Some(Arc::new(FrontSegMeta::from_segment(&seg)));
        }
        let seg_len = seg.len();
        if self.tail.is_empty() {
            self.back_cache = seg.entry_at(seg_len.saturating_sub(1));
        }
        Arc::make_mut(&mut self.sealed).push_back(seg);
        self.len += seg_len;
    }

    /// Advances `head_skip` by 1 within the current front sealed segment in `O(1)`
    /// (`0` heap allocations, `0` column decodes). Caller must ensure `!self.sealed.is_empty()`
    /// and `self.head_skip + 1 < self.sealed[0].len()`.
    #[inline]
    pub(in crate::history::watch) fn pop_front_in_segment(&mut self) {
        debug_assert!(!self.sealed.is_empty());
        debug_assert!(self.head_skip + 1 < self.sealed[0].len());
        self.head_skip += 1;
        self.len -= 1;
    }

    /// Drops one entry from the unsealed tail when `self.sealed.is_empty()`.
    pub(in crate::history::watch) fn pop_front_tail(&mut self) {
        debug_assert!(self.sealed.is_empty());
        if self.len == 0 {
            return;
        }
        self.len -= 1;
        if self.len == 0 {
            if !self.tail.is_empty() {
                if Arc::strong_count(&self.tail) > 1 {
                    self.tail = Arc::new(Vec::new());
                } else {
                    Arc::make_mut(&mut self.tail).clear();
                }
            }
            self.head_skip = 0;
            self.back_cache = None;
        } else {
            self.head_skip += 1;
        }
    }

    /// Drops the entire front sealed segment at once (used when `CAPACITY` or retention
    /// evicts a whole segment). Decodes only `(seq, ts)` for the next front segment.
    pub(in crate::history::watch) fn pop_front_segment(&mut self) -> usize {
        let Some(first_seg) = self.sealed.front() else {
            return 0;
        };
        let popped = first_seg.len().saturating_sub(self.head_skip);
        Arc::make_mut(&mut self.sealed).pop_front();
        self.head_skip = 0;
        self.len = self.len.saturating_sub(popped);
        if self.len == 0 {
            self.front_seg_meta = None;
            self.back_cache = None;
        } else if let Some(new_first) = self.sealed.front() {
            if let Some(meta_arc) = &mut self.front_seg_meta {
                let meta = Arc::make_mut(meta_arc);
                meta.seqs = [0; SEG_POINTS];
                meta.ts = [0; SEG_POINTS];
                new_first.decode_seqs_and_timestamps(&mut meta.seqs, &mut meta.ts);
            } else {
                self.front_seg_meta = Some(Arc::new(FrontSegMeta::from_segment(new_first)));
            }
        } else {
            self.front_seg_meta = None;
        }
        popped
    }

    /// Appends `entry` to the open tail. Does NOT automatically seal at `SEG_POINTS` so `Store`
    /// can coordinate sealing the tail into a `WatchSegment` alongside disk Arena commit.
    pub(in crate::history::watch) fn push_tail(&mut self, entry: Entry) {
        self.back_cache = Some(entry);
        if Arc::strong_count(&self.tail) > 1 {
            let active_slice = if self.sealed.is_empty() {
                &self.tail[self.head_skip..]
            } else {
                &self.tail[..]
            };
            let mut cloned = Vec::with_capacity(SEG_POINTS);
            cloned.extend_from_slice(active_slice);
            if self.sealed.is_empty() {
                self.head_skip = 0;
            }
            self.tail = Arc::new(cloned);
        } else if self.sealed.is_empty() && self.head_skip > 0 {
            Arc::make_mut(&mut self.tail).drain(..self.head_skip);
            self.head_skip = 0;
        }
        let vec = Arc::make_mut(&mut self.tail);
        if vec.capacity() == 0 {
            vec.reserve_exact(SEG_POINTS);
        }
        vec.push(entry);
        self.len += 1;
    }

    #[inline]
    pub(in crate::history::watch) fn active_tail_slice(&self) -> &[Entry] {
        if self.sealed.is_empty() {
            &self.tail[self.head_skip..]
        } else {
            &self.tail[..]
        }
    }

    /// Commits `seg` (encoding `[active_tail_slice(), new_entries..]`) after disk write succeeded.
    pub(in crate::history::watch) fn commit_sealed_tail_with_entries(
        &mut self,
        seg: Arc<WatchSegment>,
        last_entry: Entry,
        added_count: usize,
    ) {
        if self.sealed.is_empty() {
            self.head_skip = 0;
            self.front_seg_meta = Some(Arc::new(FrontSegMeta::from_segment(&seg)));
        }
        Arc::make_mut(&mut self.sealed).push_back(seg);
        if Arc::strong_count(&self.tail) > 1 {
            self.tail = Arc::new(Vec::new());
        } else {
            Arc::make_mut(&mut self.tail).clear();
        }
        self.back_cache = Some(last_entry);
        self.len += added_count;
    }

    pub(in crate::history::watch) fn has_run(&self, key: (u32, i64)) -> bool {
        for (idx, seg) in self.sealed.iter().enumerate() {
            let start = if idx == 0 { self.head_skip } else { 0 };
            if start == 0
                && let Some(sr) = seg.single_run()
            {
                if sr == key {
                    return true;
                }
                continue;
            }
            if let Some(sr) = seg.single_run()
                && sr != key
            {
                continue;
            }
            let mut buf = std::array::from_fn(|_| empty_entry());
            let n = seg.decode_entries_into(start, &mut buf);
            if buf[..n].iter().any(|e| (e.pid, e.created) == key) {
                return true;
            }
        }
        self.active_tail_slice()
            .iter()
            .any(|e| (e.pid, e.created) == key)
    }

    pub(in crate::history::watch) fn has_run_before(&self, key: (u32, i64), before: u64) -> bool {
        for (idx, seg) in self.sealed.iter().enumerate() {
            if seg.first_seq >= before {
                return false;
            }
            let start = if idx == 0 { self.head_skip } else { 0 };
            if start == 0
                && let Some(sr) = seg.single_run()
            {
                if sr == key {
                    return true;
                }
                continue;
            }
            if let Some(sr) = seg.single_run()
                && sr != key
            {
                continue;
            }
            let mut buf = std::array::from_fn(|_| empty_entry());
            let n = seg.decode_entries_into(start, &mut buf);
            if buf[..n]
                .iter()
                .any(|e| e.seq < before && (e.pid, e.created) == key)
            {
                return true;
            }
        }
        self.active_tail_slice()
            .iter()
            .any(|e| e.seq < before && (e.pid, e.created) == key)
    }

    /// Populates `runs` across all segments (`O(1)` per single-run segment!) and the open tail.
    pub(in crate::history::watch) fn summarize_runs(
        &self,
        runs: &mut BTreeMap<(u32, i64), WatchRun>,
        active: bool,
    ) {
        let fold_state = |st: WatchState| {
            if !active && matches!(st, WatchState::Recording | WatchState::Gap) {
                WatchState::Interrupted
            } else {
                st
            }
        };
        let mut buf = std::array::from_fn(|_| empty_entry());
        for (idx, seg) in self.sealed.iter().enumerate() {
            let start = if idx == 0 { self.head_skip } else { 0 };
            if start == 0
                && let Some((pid, created)) = seg.single_run()
            {
                let run = runs.entry((pid, created)).or_insert(WatchRun {
                    pid,
                    create_time: ProcessBirthMs::from_raw(created),
                    first_ts: seg.first_ts,
                    last_ts: seg.last_ts,
                    points: 0,
                    state: WatchState::Interrupted,
                });
                run.last_ts = seg.last_ts;
                run.points += seg.len();
                run.state = fold_state(seg.last_state);
                continue;
            }
            let n = seg.decode_entries_into(start, &mut buf);
            for entry in &buf[..n] {
                let run = runs.entry((entry.pid, entry.created)).or_insert(WatchRun {
                    pid: entry.pid,
                    create_time: ProcessBirthMs::from_raw(entry.created),
                    first_ts: entry.point.ts,
                    last_ts: entry.point.ts,
                    points: 0,
                    state: WatchState::Interrupted,
                });
                run.last_ts = entry.point.ts;
                run.points += 1;
                run.state = fold_state(entry.point.state);
            }
        }
        for entry in self.active_tail_slice() {
            let run = runs.entry((entry.pid, entry.created)).or_insert(WatchRun {
                pid: entry.pid,
                create_time: ProcessBirthMs::from_raw(entry.created),
                first_ts: entry.point.ts,
                last_ts: entry.point.ts,
                points: 0,
                state: WatchState::Interrupted,
            });
            run.last_ts = entry.point.ts;
            run.points += 1;
            run.state = fold_state(entry.point.state);
        }
    }

    /// Collects the latest `limit` entries of `key` with `seq < before` in chronological order,
    /// walking segments in reverse and skipping non-matching segments in `O(1)`.
    pub(in crate::history::watch) fn collect_latest_for_run(
        &self,
        key: (u32, i64),
        before: Option<u64>,
        limit: usize,
    ) -> Vec<Entry> {
        let mut rev_out = Vec::with_capacity(limit.min(self.len));
        for entry in self.active_tail_slice().iter().rev() {
            if (entry.pid, entry.created) == key && before.is_none_or(|b| entry.seq < b) {
                rev_out.push(*entry);
                if rev_out.len() == limit {
                    rev_out.reverse();
                    return rev_out;
                }
            }
        }
        let mut buf = std::array::from_fn(|_| empty_entry());
        for (idx, seg) in self.sealed.iter().enumerate().rev() {
            if before.is_some_and(|b| seg.first_seq >= b) {
                continue;
            }
            if let Some(sr) = seg.single_run()
                && sr != key
            {
                continue;
            }
            let start = if idx == 0 { self.head_skip } else { 0 };
            let n = seg.decode_entries_into(start, &mut buf);
            for entry in buf[..n].iter().rev() {
                if (entry.pid, entry.created) == key && before.is_none_or(|b| entry.seq < b) {
                    rev_out.push(*entry);
                    if rev_out.len() == limit {
                        rev_out.reverse();
                        return rev_out;
                    }
                }
            }
        }
        rev_out.reverse();
        rev_out
    }

    /// Selective columnar visitor for `series_from_watch_ring`: binary-searches `sealed` by
    /// `last_ts >= min_ts`, backs up by up to 2 matching points before `min_ts` (so left-edge
    /// cadence and gap crossing match entry-by-entry iteration 100%), and visits only requested
    /// metric columns forward.
    pub(in crate::history::watch) fn visit_series_from(
        &self,
        key: (u32, i64),
        min_ts: i64,
        fields: &[Option<MetricField>],
        mut on_point: impl FnMut(i64, WatchState, bool, &[Option<f64>]) -> bool,
    ) {
        if self.len == 0 {
            return;
        }
        let seg_count = self.sealed.len();
        // Partition index of the first segment whose `last_ts >= min_ts`.
        let (mut lo, mut hi) = (0usize, seg_count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.sealed[mid].last_ts < min_ts {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        // Walk backward from `lo` to find the segment & offset containing the 2nd metric-bearing
        // point of `key` before `min_ts` (preserving exact cadence and gap crossing at the left edge).
        let mut start_seg = lo;
        let mut start_off = if lo == 0 { self.head_skip } else { 0 };
        let mut earlier_metrics_needed = 2usize;

        // First check points `< min_ts` inside segment `lo` (or `active_tail_slice` if `lo == seg_count`).
        let mut buf = std::array::from_fn(|_| empty_entry());
        if lo < seg_count {
            let s0 = if lo == 0 { self.head_skip } else { 0 };
            let seg = &self.sealed[lo];
            if seg.single_run().is_none_or(|sr| sr == key) {
                let n = seg.decode_entries_into(s0, &mut buf);
                let cut = buf[..n].partition_point(|e| e.point.ts < min_ts);
                start_off = s0 + cut;
                for idx in (0..cut).rev() {
                    let e = &buf[idx];
                    if (e.pid, e.created) == key && e.point.has_any_metric() {
                        earlier_metrics_needed -= 1;
                        if earlier_metrics_needed == 0 {
                            start_off = s0 + idx;
                            break;
                        }
                    }
                }
            }
        }

        let mut tail_start = 0usize;
        let tail = self.active_tail_slice();
        if lo == seg_count && !tail.is_empty() {
            let cut = tail.partition_point(|e| e.point.ts < min_ts);
            tail_start = cut;
            for idx in (0..cut).rev() {
                let e = &tail[idx];
                if (e.pid, e.created) == key && e.point.has_any_metric() {
                    earlier_metrics_needed -= 1;
                    if earlier_metrics_needed == 0 {
                        tail_start = idx;
                        break;
                    }
                }
            }
        }

        if earlier_metrics_needed > 0 {
            let mut back_seg = lo;
            while back_seg > 0 {
                back_seg -= 1;
                let seg = &self.sealed[back_seg];
                if let Some(sr) = seg.single_run()
                    && sr != key
                {
                    continue;
                }
                let s0 = if back_seg == 0 { self.head_skip } else { 0 };
                let n = seg.decode_entries_into(s0, &mut buf);
                for idx in (0..n).rev() {
                    let e = &buf[idx];
                    if (e.pid, e.created) == key && e.point.has_any_metric() {
                        earlier_metrics_needed -= 1;
                        start_seg = back_seg;
                        start_off = s0 + idx;
                        tail_start = 0;
                        if earlier_metrics_needed == 0 {
                            break;
                        }
                    }
                }
                if earlier_metrics_needed == 0 {
                    break;
                }
            }
            if earlier_metrics_needed > 0 {
                // Fewer than 2 earlier metric readings exist in the entire ring: start at 0
                // so any leading markers from the very beginning of the ring stay visible.
                start_seg = 0;
                start_off = self.head_skip;
                tail_start = 0;
            }
        }

        for seg_idx in start_seg..seg_count {
            let off = if seg_idx == start_seg {
                start_off
            } else if seg_idx == 0 {
                self.head_skip
            } else {
                0
            };
            if !self.sealed[seg_idx].visit_run_series(off, key, fields, &mut on_point) {
                return;
            }
        }

        let mut vals_buf = [None; 32];
        let n_keys = fields.len();
        for e in &tail[tail_start..] {
            if (e.pid, e.created) != key {
                continue;
            }
            let has_any = e.point.has_any_metric();
            if has_any {
                for (k, f_opt) in fields.iter().enumerate() {
                    vals_buf[k] = f_opt.and_then(|f| e.point.metric_field(f));
                }
            }
            if !on_point(e.point.ts, e.point.state, has_any, &vals_buf[..n_keys]) {
                return;
            }
        }
    }

    #[cfg(test)]
    pub(in crate::history::watch) fn iter(&self) -> WatchEntryIter<'_> {
        WatchEntryIter {
            ring: self,
            seg_idx: 0,
            buf: std::array::from_fn(|_| empty_entry()),
            buf_pos: 0,
            buf_len: 0,
            tail_pos: 0,
        }
    }
}

#[cfg(test)]
pub(in crate::history::watch) struct WatchEntryIter<'a> {
    ring: &'a WatchEntryRing,
    seg_idx: usize,
    buf: [Entry; SEG_POINTS],
    buf_pos: usize,
    buf_len: usize,
    tail_pos: usize,
}

#[cfg(test)]
impl Iterator for WatchEntryIter<'_> {
    type Item = Entry;

    fn next(&mut self) -> Option<Self::Item> {
        while self.buf_pos >= self.buf_len && self.seg_idx < self.ring.sealed.len() {
            let start = if self.seg_idx == 0 {
                self.ring.head_skip
            } else {
                0
            };
            self.buf_len = self.ring.sealed[self.seg_idx].decode_entries_into(start, &mut self.buf);
            self.buf_pos = 0;
            self.seg_idx += 1;
        }
        if self.buf_pos < self.buf_len {
            let item = self.buf[self.buf_pos];
            self.buf_pos += 1;
            return Some(item);
        }
        let tail = self.ring.active_tail_slice();
        if self.tail_pos < tail.len() {
            let item = tail[self.tail_pos];
            self.tail_pos += 1;
            return Some(item);
        }
        None
    }
}
