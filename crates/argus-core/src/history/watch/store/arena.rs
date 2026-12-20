//! Segment arena best-fit free-span allocator, `WSEG` frame codec, and budget/expiry segment
//! eviction for Process Watch v2.

use super::{
    super::{
        WatchError,
        v2::{SEG_POINTS, WAL_SLOT_BYTES, WatchSegment},
    },
    Entry, MAX_BYTES, MAX_WSEG_SLOT_BYTES, SEG_HEADER_BYTES, SEG_MAGIC, Store, align_up_8,
    empty_store_entry,
    wal_sync::WalSlotState,
};
use crate::history::quant::crc32c;
use std::{
    io::{Seek, SeekFrom, Write},
    sync::Arc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SegDiskLoc {
    pub offset: u64,
    pub slot_bytes: u32,
}

#[derive(Clone, Debug)]
pub(super) enum SegSlot {
    /// Segment is written to `loc` in the Arena.
    OnDisk(SegDiskLoc),
    /// Segment is temporarily held in memory while Arena free space at `hard_max` awaits sync
    /// reclamation. Any WAL slots (`pinned_wal_slots`) holding copies of entries inside this
    /// segment remain `WalSlotState::Active` on disk until this segment lands on disk.
    Deferred { pinned_wal_slots: Vec<u8> },
}

impl SegSlot {
    #[inline]
    pub(super) fn is_deferred(&self) -> bool {
        matches!(self, Self::Deferred { .. })
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn unwrap(&self) -> SegDiskLoc {
        match *self {
            Self::OnDisk(loc) => loc,
            Self::Deferred { .. } => panic!("expected SegSlot::OnDisk, found Deferred"),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum SpanUse {
    Consume(usize),
    Split {
        idx: usize,
        new_off: u64,
        new_len: u64,
    },
    Extend {
        new_file_end: u64,
    },
}

#[derive(Clone, Copy)]
pub(super) struct ArenaPlan {
    pub loc: SegDiskLoc,
    pub span_use: SpanUse,
}

pub(super) fn coalesce_free_span(spans: &mut Vec<(u64, u64)>, offset: u64, len: u64) {
    if len == 0 {
        return;
    }
    let idx = spans.partition_point(|&(off, _)| off < offset);
    if idx > 0 && spans[idx - 1].0 + spans[idx - 1].1 == offset {
        spans[idx - 1].1 += len;
        if idx < spans.len() && spans[idx - 1].0 + spans[idx - 1].1 == spans[idx].0 {
            spans[idx - 1].1 += spans[idx].1;
            spans.remove(idx);
        }
    } else if idx < spans.len() && offset + len == spans[idx].0 {
        spans[idx].0 = offset;
        spans[idx].1 += len;
    } else {
        spans.insert(idx, (offset, len));
    }
}

fn build_wseg_frame_into(payload: &[u8], slot_bytes: usize, out: &mut [u8]) {
    debug_assert!(slot_bytes >= SEG_HEADER_BYTES + payload.len());
    debug_assert!(slot_bytes <= out.len());
    out[0..4].copy_from_slice(SEG_MAGIC);
    out[4..6].copy_from_slice(&(slot_bytes as u16).to_le_bytes());
    out[6..8].copy_from_slice(&(payload.len() as u16).to_le_bytes());
    let sum = crc32c(payload) ^ crc32c(&out[0..8]);
    out[8..12].copy_from_slice(&sum.to_le_bytes());
    out[12..12 + payload.len()].copy_from_slice(payload);
    out[12 + payload.len()..slot_bytes].fill(0);
}

pub(super) fn try_parse_valid_wseg(
    arena: &[u8],
    pos: usize,
) -> Option<(usize, usize, WatchSegment)> {
    if !pos.is_multiple_of(8)
        || pos + SEG_HEADER_BYTES > arena.len()
        || &arena[pos..pos + 4] != SEG_MAGIC
    {
        return None;
    }
    let slot_bytes = usize::from(u16::from_le_bytes([arena[pos + 4], arena[pos + 5]]));
    let payload_len = usize::from(u16::from_le_bytes([arena[pos + 6], arena[pos + 7]]));
    if slot_bytes < SEG_HEADER_BYTES + payload_len
        || !slot_bytes.is_multiple_of(8)
        || pos + slot_bytes > arena.len()
    {
        return None;
    }
    let expected_crc = u32::from_le_bytes(arena[pos + 8..pos + 12].try_into().ok()?);
    let payload = &arena[pos + SEG_HEADER_BYTES..pos + SEG_HEADER_BYTES + payload_len];
    let actual_crc = crc32c(payload) ^ crc32c(&arena[pos..pos + 8]);
    if expected_crc != actual_crc {
        return None;
    }
    let seg = WatchSegment::from_validated_bytes(payload)?;
    Some((slot_bytes, payload_len, seg))
}

pub(super) fn segment_front_trim(seg: &WatchSegment, min_keep_seq: u64, cutoff: i64) -> usize {
    if seg.first_seq >= min_keep_seq && seg.first_ts >= cutoff {
        return 0;
    }
    let count = seg.len();
    let mut seqs = [0u64; SEG_POINTS];
    let mut ts = [0i64; SEG_POINTS];
    if !seg.decode_seqs_and_timestamps(&mut seqs, &mut ts) {
        return count;
    }
    (0..count)
        .position(|i| seqs[i] >= min_keep_seq && ts[i] >= cutoff)
        .unwrap_or(count)
}

impl Store {
    #[inline]
    pub(super) fn arena_hard_max(&self) -> u64 {
        #[cfg(test)]
        if let Some(limit) = self.test_max_bytes {
            return limit;
        }
        MAX_BYTES
    }

    #[inline]
    pub(super) fn arena_soft_max(&self) -> u64 {
        self.arena_hard_max().saturating_sub(MAX_WSEG_SLOT_BYTES)
    }

    fn projected_arena_metrics(&mut self) -> (u64, u64) {
        let hard_max = self.arena_hard_max();
        if self.pending_arena_reclaims.is_empty() {
            let max_span = self
                .free_spans
                .iter()
                .filter(|&&(off, _)| off < hard_max)
                .map(|&(off, len)| (off + len).min(hard_max) - off)
                .max()
                .unwrap_or(0);
            return (self.file_end, max_span);
        }
        self.proj_scratch.clear();
        self.proj_scratch.extend_from_slice(&self.free_spans);
        let mut proj_end = self.file_end;
        for item in &self.pending_arena_reclaims {
            let item_end = item.loc.offset + u64::from(item.loc.slot_bytes);
            if item_end > proj_end {
                proj_end = item_end;
            }
            coalesce_free_span(
                &mut self.proj_scratch,
                item.loc.offset,
                u64::from(item.loc.slot_bytes),
            );
        }
        if let Some(&(off, len)) = self.proj_scratch.last()
            && off + len == proj_end
        {
            proj_end = off.max(self.arena_start);
            self.proj_scratch.pop();
        }
        let max_span = self
            .proj_scratch
            .iter()
            .filter(|&&(off, _)| off < hard_max)
            .map(|&(off, len)| (off + len).min(hard_max) - off)
            .max()
            .unwrap_or(0);
        (proj_end, max_span)
    }

    #[inline]
    pub(super) fn has_projected_arena_headroom(&mut self) -> bool {
        let soft_max = self.arena_soft_max();
        let (proj_end, max_span) = self.projected_arena_metrics();
        proj_end <= soft_max || max_span >= MAX_WSEG_SLOT_BYTES
    }

    fn has_projected_arena_space_for(&mut self, min_slot: usize) -> bool {
        let need = min_slot as u64;
        let hard_max = self.arena_hard_max();
        let (proj_end, max_span) = self.projected_arena_metrics();
        max_span >= need
            || proj_end
                .checked_add(need)
                .is_some_and(|end| end <= hard_max)
    }

    pub(super) fn recycle_zeroed_slot(&mut self, loc: SegDiskLoc) {
        coalesce_free_span(&mut self.free_spans, loc.offset, u64::from(loc.slot_bytes));
        if let Some(&(off, len)) = self.free_spans.last()
            && off + len == self.file_end
        {
            let target_end = off.max(self.arena_start);
            if self.file.set_len(target_end).is_ok() {
                self.free_spans.pop();
                self.file_end = target_end;
            }
        }
    }

    pub(super) fn retire_seg_slot(&mut self, slot: SegSlot, event: &'static str) {
        match slot {
            SegSlot::OnDisk(loc) => self.retire_arena_slot(loc, event),
            SegSlot::Deferred { pinned_wal_slots } => {
                self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                self.retire_wal_slot_list(&pinned_wal_slots);
            }
        }
    }

    /// Zeroes and evicts a wholly `> 7d`-expired front segment (no superseding write is needed
    /// because all points in the segment have already aged past `RETENTION_MS`). If I/O fails,
    /// `seg_locs`, `entries`, and `free_spans` remain untouched.
    pub(super) fn evict_front_segment_strict(&mut self) -> Result<(), WatchError> {
        let Some(front_slot) = self.seg_locs.front() else {
            return Ok(());
        };
        match front_slot {
            SegSlot::OnDisk(loc) => {
                let loc = *loc;
                self.zero_at(loc.offset, loc.slot_bytes as usize)?;
                self.seg_locs.pop_front();
                self.entries.pop_front_segment();
                self.recycle_zeroed_slot(loc);
            }
            SegSlot::Deferred { pinned_wal_slots } => {
                let slots = pinned_wal_slots.clone();
                for &slot in &slots {
                    self.zero_at(
                        self.wal_start + (usize::from(slot) * WAL_SLOT_BYTES) as u64,
                        WAL_SLOT_BYTES,
                    )?;
                }
                for slot in slots {
                    self.wal_state[usize::from(slot)] = WalSlotState::FreeClean;
                }
                self.seg_locs.pop_front();
                self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                self.entries.pop_front_segment();
                self.recompute_min_stale_wal_ts();
            }
        }
        let floor = self.entries.front_seq().unwrap_or(self.next);
        self.note_evicted_seq_floor(floor);
        Ok(())
    }

    pub(super) fn evict_front_segment_after_commit(&mut self) {
        let Some(slot) = self.seg_locs.pop_front() else {
            return;
        };
        self.entries.pop_front_segment();
        let floor = self.entries.front_seq().unwrap_or(self.next);
        self.note_evicted_seq_floor(floor);
        self.retire_seg_slot(slot, "watch store capacity evict zero");
    }

    pub(super) fn compact_expired_front_segment(&mut self) -> Result<bool, WatchError> {
        let skip = self.entries.head_skip();
        if skip == 0 || self.entries.sealed_segments().is_empty() {
            return Ok(false);
        }
        let mut buf = [empty_store_entry(); SEG_POINTS];
        let n = self.entries.sealed_segments()[0].decode_entries_into(skip, &mut buf);
        if n == 0 {
            self.evict_front_segment_strict()?;
            return Ok(true);
        }
        let new_seg = Arc::new(WatchSegment::encode_into(
            &buf[..n],
            &mut self.seg_scratch,
            &mut self.col_scratch,
        ));
        let new_first_seq = new_seg.first_seq;
        let soft_max = self.arena_soft_max();
        let new_loc_opt = if let Some(loc) = self.write_wseg_to_new_slot(&new_seg.data, soft_max)? {
            Some(loc)
        } else {
            let hard_max = self.arena_hard_max();
            self.write_wseg_to_new_slot(&new_seg.data, hard_max)?
        };
        let Some(new_loc) = new_loc_opt else {
            if !self.has_projected_arena_headroom() {
                self.ensure_arena_headroom_after_commit();
            }
            return Ok(false);
        };
        let old_slot = std::mem::replace(&mut self.seg_locs[0], SegSlot::OnDisk(new_loc));
        self.entries.replace_front_segment(new_seg);
        self.retire_seg_slot(old_slot, "watch store expiry compact zero");
        self.note_evicted_seq_floor(new_first_seq);
        if !self.has_projected_arena_headroom() {
            self.ensure_arena_headroom_after_commit();
        }
        Ok(true)
    }

    pub(super) fn plan_arena_slot(&self, min_slot: usize, ceiling: u64) -> Option<ArenaPlan> {
        let need = min_slot as u64;
        let mut best: Option<(usize, u64, u64)> = None;
        for (idx, &(off, len)) in self.free_spans.iter().enumerate() {
            if off >= ceiling {
                continue;
            }
            let usable_len = (off + len).min(ceiling) - off;
            if usable_len >= need && best.is_none_or(|(_, _, best_usable)| usable_len < best_usable)
            {
                best = Some((idx, len, usable_len));
            }
        }
        if let Some((idx, len, _)) = best {
            let (off, _) = self.free_spans[idx];
            if off + len <= ceiling && len - need < 64 && len <= u64::from(u16::MAX) {
                return Some(ArenaPlan {
                    loc: SegDiskLoc {
                        offset: off,
                        slot_bytes: len as u32,
                    },
                    span_use: SpanUse::Consume(idx),
                });
            }
            return Some(ArenaPlan {
                loc: SegDiskLoc {
                    offset: off,
                    slot_bytes: need as u32,
                },
                span_use: SpanUse::Split {
                    idx,
                    new_off: off + need,
                    new_len: len - need,
                },
            });
        }
        let new_end = self.file_end.checked_add(need)?;
        if new_end > ceiling {
            return None;
        }
        Some(ArenaPlan {
            loc: SegDiskLoc {
                offset: self.file_end,
                slot_bytes: need as u32,
            },
            span_use: SpanUse::Extend {
                new_file_end: new_end,
            },
        })
    }

    fn commit_arena_plan(&mut self, plan: ArenaPlan) {
        match plan.span_use {
            SpanUse::Consume(idx) => {
                self.free_spans.remove(idx);
            }
            SpanUse::Split {
                idx,
                new_off,
                new_len,
            } => {
                self.free_spans[idx] = (new_off, new_len);
            }
            SpanUse::Extend { new_file_end } => {
                self.file_end = new_file_end;
            }
        }
    }

    pub(super) fn write_wseg_to_new_slot(
        &mut self,
        payload: &[u8],
        ceiling: u64,
    ) -> Result<Option<SegDiskLoc>, WatchError> {
        #[cfg(test)]
        if self.fail_arena_writes {
            return Err(WatchError::Storage);
        }
        let min_slot = align_up_8(SEG_HEADER_BYTES + payload.len());
        if min_slot > usize::from(u16::MAX) {
            return Err(WatchError::Storage);
        }
        let Some(plan) = self.plan_arena_slot(min_slot, ceiling) else {
            return Ok(None);
        };
        let slot_usize = plan.loc.slot_bytes as usize;
        if self.frame_scratch.len() < slot_usize {
            self.frame_scratch.resize(slot_usize, 0);
        }
        build_wseg_frame_into(payload, slot_usize, &mut self.frame_scratch[..slot_usize]);
        let write_res = self
            .file
            .seek(SeekFrom::Start(plan.loc.offset))
            .and_then(|_| {
                #[cfg(test)]
                if let Some(rem) = &mut self.fail_write_countdown {
                    if *rem == 0 {
                        return Err(std::io::ErrorKind::StorageFull.into());
                    }
                    *rem -= 1;
                }
                self.file.write_all(&self.frame_scratch[..slot_usize])
            });
        if write_res.is_err() {
            if matches!(plan.span_use, SpanUse::Extend { .. }) {
                let _ = self.file.set_len(self.file_end);
            }
            return Err(WatchError::Storage);
        }
        self.commit_arena_plan(plan);
        Ok(Some(plan.loc))
    }

    fn note_size_budget_trim(&mut self, evicted_points: usize) {
        if evicted_points == 0 {
            return;
        }
        let floor = self.entries.front_seq().unwrap_or(self.next);
        self.note_evicted_seq_floor(floor);
        self.persist_budget_floor_watermark(floor);
        self.damaged = true;
        crate::diagnostics::warn_with_detail(
            "watch store size budget trim",
            format!(
                "arena reached size budget; path={}",
                crate::diagnostics::path(&self.path)
            ),
            format!(
                "; evicted_points={evicted_points}; file_end={}",
                self.file_end
            ),
        );
    }

    pub(super) fn ensure_arena_headroom_after_commit(&mut self) {
        let mut evicted_points = 0usize;
        while self.seg_locs.len() > 1 && !self.has_projected_arena_headroom() {
            let Some(old_slot) = self.seg_locs.pop_front() else {
                break;
            };
            evicted_points += self.entries.pop_front_segment();
            self.retire_seg_slot(old_slot, "watch store budget evict zero");
        }
        self.note_size_budget_trim(evicted_points);
    }

    /// Writes deferred in-memory segments to Arena once space opens, retiring each segment's
    /// `pinned_wal_slots` only after that segment's `WSEG` write has succeeded on disk.
    pub(super) fn flush_deferred_segments_best_effort(&mut self) {
        if self.deferred_seg_count == 0 {
            return;
        }
        let soft_max = self.arena_soft_max();
        let hard_max = self.arena_hard_max();
        let total = self.seg_locs.len();
        let mut wrote_any = false;
        for idx in 0..total {
            if !self.seg_locs[idx].is_deferred() {
                continue;
            }
            let payload: Box<[u8]> = self.entries.sealed_segments()[idx].data.clone();
            let res = match self.write_wseg_to_new_slot(&payload, soft_max) {
                Ok(Some(loc)) => Ok(Some(loc)),
                Ok(None) => self.write_wseg_to_new_slot(&payload, hard_max),
                Err(e) => Err(e),
            };
            match res {
                Ok(Some(loc)) => {
                    let prev = std::mem::replace(&mut self.seg_locs[idx], SegSlot::OnDisk(loc));
                    self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                    if let SegSlot::Deferred { pinned_wal_slots } = prev {
                        self.retire_wal_slot_list(&pinned_wal_slots);
                    }
                    wrote_any = true;
                }
                Ok(None) | Err(_) => break,
            }
        }
        if wrote_any && !self.has_projected_arena_headroom() {
            self.ensure_arena_headroom_after_commit();
        }
    }

    /// Recycles the minimum number of oldest `pending_arena_reclaims` slots required to make
    /// `plan_arena_slot(min_slot, hard_max)` succeed during barrierless close writeout when
    /// existing free spans and file extension up to `hard_max` are genuinely insufficient.
    fn reclaim_oldest_pending_until_fits_on_close(&mut self, min_slot: usize, hard_max: u64) {
        while self.plan_arena_slot(min_slot, hard_max).is_none() {
            let Some(item) = self.pending_arena_reclaims.pop_front() else {
                break;
            };
            if self.zero_at_post_commit(item.event, item.loc.offset, item.loc.slot_bytes as usize) {
                self.recycle_zeroed_slot(item.loc);
            } else {
                break;
            }
        }
    }

    /// Close-time barrierless writeout for `SegSlot::Deferred` segments:
    /// allocates from existing confirmed `free_spans` or extends the file up to `hard_max`
    /// (`<= MAX_BYTES`) WITHOUT zeroing `pending_arena_reclaims`; only recycles the oldest pending
    /// slots one-by-one if `hard_max` genuinely has no room, and only evicts live oldest segments
    /// if `pending_arena_reclaims` is also exhausted.
    pub(super) fn write_deferred_segments_on_close_preserving_reclaims(&mut self) {
        let soft_max = self.arena_soft_max();
        let hard_max = self.arena_hard_max();
        let mut idx = 0usize;
        while idx < self.seg_locs.len() {
            if !self.seg_locs[idx].is_deferred() {
                idx += 1;
                continue;
            }
            let payload: Box<[u8]> = self.entries.sealed_segments()[idx].data.clone();
            let min_slot = align_up_8(SEG_HEADER_BYTES + payload.len());
            if min_slot > usize::from(u16::MAX) {
                break;
            }

            let mut loc_opt = self
                .write_wseg_to_new_slot(&payload, soft_max)
                .ok()
                .flatten();
            if loc_opt.is_none() {
                loc_opt = self
                    .write_wseg_to_new_slot(&payload, hard_max)
                    .ok()
                    .flatten();
            }
            if loc_opt.is_none() {
                // Space up to `hard_max` is genuinely insufficient: recycle only as many oldest
                // `pending_arena_reclaims` slots as needed to fit `min_slot`.
                self.reclaim_oldest_pending_until_fits_on_close(min_slot, hard_max);
                loc_opt = self
                    .write_wseg_to_new_slot(&payload, hard_max)
                    .ok()
                    .flatten();
            }
            if loc_opt.is_none() {
                let mut evicted_points = 0usize;
                while idx > 0 && self.plan_arena_slot(min_slot, hard_max).is_none() {
                    let Some(old_slot) = self.seg_locs.pop_front() else {
                        break;
                    };
                    idx -= 1;
                    evicted_points += self.entries.pop_front_segment();
                    match old_slot {
                        SegSlot::OnDisk(old_loc) => {
                            if self.zero_at_post_commit(
                                "watch store close deferred evict zero",
                                old_loc.offset,
                                old_loc.slot_bytes as usize,
                            ) {
                                self.recycle_zeroed_slot(old_loc);
                            }
                        }
                        SegSlot::Deferred { pinned_wal_slots } => {
                            self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                            self.release_pinned_wal_slots_on_close(&pinned_wal_slots);
                        }
                    }
                }
                self.note_size_budget_trim(evicted_points);
                loc_opt = self
                    .write_wseg_to_new_slot(&payload, hard_max)
                    .ok()
                    .flatten();
            }

            if let Some(loc) = loc_opt {
                let prev = std::mem::replace(&mut self.seg_locs[idx], SegSlot::OnDisk(loc));
                self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                if let SegSlot::Deferred { pinned_wal_slots } = prev {
                    self.release_pinned_wal_slots_on_close(&pinned_wal_slots);
                }
                idx += 1;
            } else {
                break;
            }
        }
    }

    fn release_pinned_wal_slots_on_close(&mut self, slots: &[u8]) {
        for &slot in slots {
            if let WalSlotState::Active { seq, ts } = self.wal_state[usize::from(slot)] {
                self.wal_state[usize::from(slot)] = WalSlotState::FreeStale { seq, ts };
                if seq >= self.min_retained_seq_floor {
                    self.min_stale_wal_ts = self.min_stale_wal_ts.min(ts);
                }
            }
        }
    }

    /// Emergency close-only fallback if unpersisted active tail entries could not be written into
    /// confirmed free WAL slots: seals the entire active tail (`1..=127` entries) directly as an
    /// Arena `WSEG` without touching `pending_arena_reclaims` or `PendingSync` WAL slots unless
    /// Arena space up to `hard_max` is genuinely exhausted.
    pub(super) fn force_seal_active_tail_on_close(&mut self) {
        let active = self.entries.active_tail_slice();
        if active.is_empty() || active.len() > SEG_POINTS {
            return;
        }
        let n = active.len();
        let last_entry = active[n - 1];
        let mut batch = [last_entry; SEG_POINTS];
        batch[..n].copy_from_slice(active);
        let seg = Arc::new(WatchSegment::encode_into(
            &batch[..n],
            &mut self.seg_scratch,
            &mut self.col_scratch,
        ));
        let min_slot = align_up_8(SEG_HEADER_BYTES + seg.data.len());
        let soft_max = self.arena_soft_max();
        let hard_max = self.arena_hard_max();
        let mut loc_opt = self
            .write_wseg_to_new_slot(&seg.data, soft_max)
            .ok()
            .flatten();
        if loc_opt.is_none() {
            loc_opt = self
                .write_wseg_to_new_slot(&seg.data, hard_max)
                .ok()
                .flatten();
        }
        if loc_opt.is_none() && min_slot <= usize::from(u16::MAX) {
            self.reclaim_oldest_pending_until_fits_on_close(min_slot, hard_max);
            loc_opt = self
                .write_wseg_to_new_slot(&seg.data, hard_max)
                .ok()
                .flatten();
        }
        if let Some(loc) = loc_opt {
            let pinned: Vec<u8> = self.wal_slots.drain(..).collect();
            self.seg_locs.push_back(SegSlot::OnDisk(loc));
            self.entries
                .commit_sealed_tail_with_entries(seg, last_entry, 0);
            self.release_pinned_wal_slots_on_close(&pinned);
        }
    }

    pub(super) fn commit_new_segment_with_budget(
        &mut self,
        seg: Arc<WatchSegment>,
        tail_commit: Option<(Entry, usize)>,
        pinned_wal_slots: Vec<u8>,
    ) -> Result<(), WatchError> {
        let min_slot = align_up_8(SEG_HEADER_BYTES + seg.data.len());
        if min_slot > usize::from(u16::MAX) {
            return Err(WatchError::Storage);
        }
        let hard_max = self.arena_hard_max();
        if self
            .arena_start
            .checked_add(min_slot as u64)
            .is_none_or(|end| end > hard_max)
        {
            return Err(WatchError::Storage);
        }

        let soft_max = self.arena_soft_max();
        let mut loc_opt = self.write_wseg_to_new_slot(&seg.data, soft_max)?;
        if loc_opt.is_none() {
            loc_opt = self.write_wseg_to_new_slot(&seg.data, hard_max)?;
        }
        if loc_opt.is_none() {
            self.poll_reclaim();
            loc_opt = self.write_wseg_to_new_slot(&seg.data, hard_max)?;
        }

        if loc_opt.is_none() {
            if !self.pending_arena_reclaims.is_empty() {
                let mut evicted_points = 0usize;
                while !self.seg_locs.is_empty()
                    && (!self.has_projected_arena_space_for(min_slot)
                        || !self.has_projected_arena_headroom())
                {
                    let Some(old_slot) = self.seg_locs.pop_front() else {
                        break;
                    };
                    evicted_points += self.entries.pop_front_segment();
                    self.retire_seg_slot(old_slot, "watch store budget evict zero");
                }
                self.note_size_budget_trim(evicted_points);
                let _ = self.current_batch_epoch();
                // Keep `pinned_wal_slots` in `WalSlotState::Active` until this deferred segment
                // actually lands on disk.
                self.seg_locs
                    .push_back(SegSlot::Deferred { pinned_wal_slots });
                self.deferred_seg_count += 1;
                if let Some((last_entry, added_count)) = tail_commit {
                    self.entries
                        .commit_sealed_tail_with_entries(seg, last_entry, added_count);
                } else {
                    self.entries.push_recovered_segment(seg);
                }
                return Ok(());
            }

            let mut evicted_points = 0usize;
            while !self.seg_locs.is_empty() && self.plan_arena_slot(min_slot, hard_max).is_none() {
                let Some(old_slot) = self.seg_locs.pop_front() else {
                    break;
                };
                evicted_points += self.entries.pop_front_segment();
                match old_slot {
                    SegSlot::OnDisk(old_loc) => {
                        if self.zero_at_post_commit(
                            "watch store fragmented budget retry zero",
                            old_loc.offset,
                            old_loc.slot_bytes as usize,
                        ) {
                            self.recycle_zeroed_slot(old_loc);
                        } else {
                            break;
                        }
                    }
                    SegSlot::Deferred {
                        pinned_wal_slots: old_pinned,
                    } => {
                        self.deferred_seg_count = self.deferred_seg_count.saturating_sub(1);
                        self.retire_wal_slot_list(&old_pinned);
                    }
                }
            }
            self.note_size_budget_trim(evicted_points);
            loc_opt = self.write_wseg_to_new_slot(&seg.data, hard_max)?;
            if loc_opt.is_none() {
                return Err(WatchError::Storage);
            }
        }

        let loc = loc_opt.unwrap();
        self.seg_locs.push_back(SegSlot::OnDisk(loc));
        if let Some((last_entry, added_count)) = tail_commit {
            self.entries
                .commit_sealed_tail_with_entries(seg, last_entry, added_count);
        } else {
            self.entries.push_recovered_segment(seg);
        }
        // Now that `seg` is durably written to `loc` on disk, retire its WAL copies under the
        // current sync batch.
        self.retire_wal_slot_list(&pinned_wal_slots);

        if !self.has_projected_arena_headroom() {
            self.ensure_arena_headroom_after_commit();
        }
        Ok(())
    }
}
