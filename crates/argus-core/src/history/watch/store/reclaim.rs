//! Epoch-gated WAL & Arena slot reclamation, non-blocking WAL tail buffering, and barrierless
//! close fallback for `Store`.

use super::{
    super::{
        WatchError,
        v2::{SEG_POINTS, WAL_SLOT_BYTES, WAL_SLOTS, encode_wal_slot},
    },
    Entry, Store,
    arena::SegDiskLoc,
    empty_store_entry,
    wal_sync::{PendingArenaReclaim, WalSlotState},
};
use std::io::{Seek, SeekFrom, Write};

impl Store {
    #[inline]
    pub(super) fn has_in_memory_only_data(&self) -> bool {
        self.deferred_seg_count > 0 || self.wal_slots.len() < self.entries.active_tail_slice().len()
    }

    /// Allocates (or reuses) the sync batch epoch for the currently executing mutating operation.
    /// `flush_open_batch_request` will submit it once at the end of the operation.
    #[inline]
    pub(super) fn current_batch_epoch(&mut self) -> u64 {
        if let Some(epoch) = self.open_batch_epoch {
            epoch
        } else {
            let epoch = self.next_sync_epoch;
            self.next_sync_epoch += 1;
            self.open_batch_epoch = Some(epoch);
            epoch
        }
    }

    /// Submits at most one background `sync_data` request at the end of a mutating operation.
    #[inline]
    pub(super) fn flush_open_batch_request(&mut self) {
        if let Some(epoch) = self.open_batch_epoch.take() {
            self.wal_sync.request(epoch, &self.file, &self.path);
        }
    }

    /// Queues a superseded Arena segment slot (`old_loc` from front compaction, capacity eviction,
    /// or size-budget eviction) to be zeroed and recycled only after the current sync batch is
    /// confirmed on disk.
    pub(super) fn retire_arena_slot(&mut self, loc: SegDiskLoc, event: &'static str) {
        let epoch = self.current_batch_epoch();
        self.pending_arena_reclaims.push_back(PendingArenaReclaim {
            retire_epoch: epoch,
            loc,
            event,
        });
    }

    /// Transitions a specific set of WAL slots into `PendingSync` for the current sync batch
    /// once the segment covering their entries has actually been written to disk.
    pub(super) fn retire_wal_slot_list(&mut self, slots: &[u8]) {
        if slots.is_empty() {
            return;
        }
        let epoch = self.current_batch_epoch();
        for &slot in slots {
            if let WalSlotState::Active { seq, ts } = self.wal_state[usize::from(slot)] {
                self.wal_state[usize::from(slot)] = WalSlotState::PendingSync {
                    seal_epoch: epoch,
                    seq,
                    ts,
                };
                if seq >= self.min_retained_seq_floor {
                    self.min_stale_wal_ts = self.min_stale_wal_ts.min(ts);
                }
            }
        }
    }

    /// Ensures stale WAL copies of points dropped by size-budget eviction or front compaction
    /// (`seq < floor`) are zeroed on disk so they cannot resurrect as uncovered WAL records on
    /// reopen.
    pub(super) fn note_evicted_seq_floor(&mut self, floor: u64) {
        if floor <= self.min_retained_seq_floor {
            return;
        }
        self.min_retained_seq_floor = floor;
        let mut recompute = false;
        for idx in 0..WAL_SLOTS {
            if let WalSlotState::FreeStale { seq, .. } = self.wal_state[idx]
                && seq < floor
            {
                let off = self.wal_start + (idx * WAL_SLOT_BYTES) as u64;
                if self.zero_at_post_commit(
                    "watch store evicted wal scrub zero",
                    off,
                    WAL_SLOT_BYTES,
                ) {
                    self.wal_state[idx] = WalSlotState::FreeClean;
                    recompute = true;
                }
            }
        }
        if recompute {
            self.recompute_min_stale_wal_ts();
        }
    }

    /// Non-blocking reclamation poll: advances all WAL slots and retired Arena segment slots whose
    /// `retire_epoch <= synced_epoch`, then flushes any deferred Arena segments first before
    /// draining buffered unpersisted WAL tail entries.
    pub(super) fn poll_reclaim(&mut self) {
        let synced = self.wal_sync.synced_epoch();
        if synced > self.applied_sync_epoch {
            let floor = self.min_retained_seq_floor;
            let mut recompute_min_ts = false;
            for idx in 0..WAL_SLOTS {
                if let WalSlotState::PendingSync {
                    seal_epoch,
                    seq,
                    ts,
                } = self.wal_state[idx]
                    && seal_epoch <= synced
                {
                    if seq < floor {
                        let off = self.wal_start + (idx * WAL_SLOT_BYTES) as u64;
                        if self.zero_at_post_commit(
                            "watch store evicted wal scrub zero",
                            off,
                            WAL_SLOT_BYTES,
                        ) {
                            self.wal_state[idx] = WalSlotState::FreeClean;
                            recompute_min_ts = true;
                        } else {
                            self.wal_state[idx] = WalSlotState::FreeStale { seq, ts };
                        }
                    } else {
                        self.wal_state[idx] = WalSlotState::FreeStale { seq, ts };
                    }
                }
            }
            if recompute_min_ts {
                self.recompute_min_stale_wal_ts();
            }
            while let Some(&front) = self.pending_arena_reclaims.front() {
                if front.retire_epoch > synced {
                    break;
                }
                let item = self.pending_arena_reclaims.pop_front().unwrap();
                if self.zero_at_post_commit(
                    item.event,
                    item.loc.offset,
                    item.loc.slot_bytes as usize,
                ) {
                    self.recycle_zeroed_slot(item.loc);
                }
            }
            self.applied_sync_epoch = synced;
        }

        // Write deferred segments to Arena first so their `pinned_wal_slots` remain `Active`
        // until the segment is on disk, and new tail entries never consume slots needed by
        // deferred segments.
        if self.deferred_seg_count > 0 {
            self.flush_deferred_segments_best_effort();
        }
        if self.wal_slots.len() < self.entries.active_tail_slice().len()
            && self.free_wal_slot_count() > 0
        {
            let _ = self.flush_unpersisted_tail_to_wal();
        }
    }

    /// Last-resort close-time writeout when `sync_data` failed or timed out while `Store` still
    /// holds in-memory-only segments or tail entries: allocates space for in-memory
    /// data using existing free spans or file extension up to `MAX_BYTES` without zeroing
    /// `pending_arena_reclaims` (leaving superseded/compacted old slots intact on disk for the
    /// next open's recovery pass, avoiding power-loss hazards). Only if Arena space up to
    /// `hard_max` is genuinely exhausted does it recycle the minimum number of oldest pending
    /// slots needed to fit the remaining in-memory data.
    pub(super) fn flush_in_memory_without_barrier_on_close(&mut self) {
        self.open_batch_epoch = None;
        if self.deferred_seg_count > 0 {
            self.write_deferred_segments_on_close_preserving_reclaims();
        }
        if self.wal_slots.len() < self.entries.active_tail_slice().len() {
            let _ = self.flush_unpersisted_tail_to_wal();
        }
        // If unpersisted tail entries still remain (because remaining WAL slots are `PendingSync`,
        // `Active`, or `Quarantined`), seal the active tail directly into an Arena `WSEG` segment
        // without touching `pending_arena_reclaims` or `PendingSync` WAL slots unless `hard_max`
        // is genuinely full.
        if self.wal_slots.len() < self.entries.active_tail_slice().len() {
            self.force_seal_active_tail_on_close();
        }
        let _ = self.file.flush();
    }

    /// Deterministic test helper: flushes any open sync batch, waits for physical background
    /// `sync_data` completion, and applies all resulting WAL and Arena reclaims.
    #[cfg(test)]
    pub(super) fn sync_and_reclaim_for_test(&mut self) {
        self.flush_open_batch_request();
        let target = self.next_sync_epoch.saturating_sub(1);
        if target > 0 {
            self.wal_sync
                .wait_for_physical_sync_in_test(target, &self.file, &self.path);
        }
        self.poll_reclaim();
        if self.open_batch_epoch.is_some() {
            self.flush_open_batch_request();
            let target2 = self.next_sync_epoch.saturating_sub(1);
            self.wal_sync
                .wait_for_physical_sync_in_test(target2, &self.file, &self.path);
            self.poll_reclaim();
        }
    }

    pub(super) fn recompute_min_stale_wal_ts(&mut self) {
        let mut min_ts = i64::MAX;
        for slot_state in self.wal_state.iter() {
            match *slot_state {
                WalSlotState::FreeStale { ts, .. } | WalSlotState::PendingSync { ts, .. } => {
                    min_ts = min_ts.min(ts);
                }
                WalSlotState::FreeClean
                | WalSlotState::Active { .. }
                | WalSlotState::Quarantined => {}
            }
        }
        self.min_stale_wal_ts = min_ts;
    }

    pub(super) fn free_wal_slot_count(&self) -> usize {
        self.wal_state
            .iter()
            .filter(|st| matches!(st, WalSlotState::FreeClean | WalSlotState::FreeStale { .. }))
            .count()
    }

    pub(super) fn scan_free_wal_slot(&self) -> Option<u8> {
        let mut idx = usize::from(self.wal_hand) % WAL_SLOTS;
        for _ in 0..WAL_SLOTS {
            if matches!(
                self.wal_state[idx],
                WalSlotState::FreeClean | WalSlotState::FreeStale { .. }
            ) {
                return Some(idx as u8);
            }
            idx = (idx + 1) % WAL_SLOTS;
        }
        None
    }

    #[cfg(test)]
    pub(super) fn try_pick_free_wal_slot(&mut self) -> Option<u8> {
        self.poll_reclaim();
        self.scan_free_wal_slot()
    }

    /// Zeroes an uncommitted/orphan WAL slot on rollback; if zeroing itself fails, isolates the
    /// slot as `WalSlotState::Quarantined` so it cannot be reused until reopen repairs the file.
    fn zero_wal_slot_or_quarantine(&mut self, slot: u8) {
        let off = self.wal_start + (usize::from(slot) * WAL_SLOT_BYTES) as u64;
        if self.zero_at_post_commit("watch store orphan wal rollback zero", off, WAL_SLOT_BYTES) {
            self.wal_state[usize::from(slot)] = WalSlotState::FreeClean;
        } else {
            self.wal_state[usize::from(slot)] = WalSlotState::Quarantined;
            self.wal_hand = ((usize::from(slot) + 1) % WAL_SLOTS) as u8;
        }
    }

    pub(super) fn write_entry_to_wal_slot(
        &mut self,
        slot: u8,
        entry: &Entry,
    ) -> Result<(), WatchError> {
        self.check_injected_io_fault()
            .map_err(|_| WatchError::Storage)?;
        let encoded = encode_wal_slot(entry);
        let disk_off = self.wal_start + (usize::from(slot) * WAL_SLOT_BYTES) as u64;
        let write_res = self.file.seek(SeekFrom::Start(disk_off)).and_then(|_| {
            #[cfg(test)]
            if let Some(partial) = self.partial_wal_write_bytes.take() {
                let cut = partial.min(encoded.len());
                if cut > 0 {
                    let _ = self.file.write_all(&encoded[..cut]);
                }
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            self.file.write_all(&encoded)
        });
        if write_res.is_err() {
            self.zero_wal_slot_or_quarantine(slot);
            self.recompute_min_stale_wal_ts();
            return Err(WatchError::Storage);
        }
        let prev = std::mem::replace(
            &mut self.wal_state[usize::from(slot)],
            WalSlotState::Active {
                seq: entry.seq,
                ts: entry.point.ts,
            },
        );
        self.wal_slots.push_back(slot);
        self.wal_hand = ((usize::from(slot) + 1) % WAL_SLOTS) as u8;
        if let WalSlotState::FreeStale { ts, .. } = prev
            && ts == self.min_stale_wal_ts
        {
            self.recompute_min_stale_wal_ts();
        }
        Ok(())
    }

    fn find_contiguous_free_wal_run(&self, count: usize) -> Option<usize> {
        if count == 0 || count > WAL_SLOTS {
            return None;
        }
        let hand = usize::from(self.wal_hand) % WAL_SLOTS;
        for start in [hand, 0] {
            if start + count <= WAL_SLOTS
                && self.wal_state[start..start + count].iter().all(|st| {
                    matches!(st, WalSlotState::FreeClean | WalSlotState::FreeStale { .. })
                })
            {
                return Some(start);
            }
        }
        let mut run_start = 0usize;
        let mut run_len = 0usize;
        for (idx, st) in self.wal_state.iter().enumerate() {
            if matches!(st, WalSlotState::FreeClean | WalSlotState::FreeStale { .. }) {
                if run_len == 0 {
                    run_start = idx;
                }
                run_len += 1;
                if run_len == count {
                    return Some(run_start);
                }
            } else {
                run_len = 0;
            }
        }
        None
    }

    fn persist_entries_to_free_wal_slots(
        &mut self,
        entries: &[Entry],
    ) -> Result<usize, WatchError> {
        if entries.is_empty() {
            return Ok(0);
        }
        if let Some(start_slot) = self.find_contiguous_free_wal_run(entries.len()) {
            let total_bytes = entries.len() * WAL_SLOT_BYTES;
            if self.frame_scratch.len() < total_bytes {
                self.frame_scratch.resize(total_bytes, 0);
            }
            for (i, entry) in entries.iter().enumerate() {
                let slot_bytes = encode_wal_slot(entry);
                self.frame_scratch[i * WAL_SLOT_BYTES..(i + 1) * WAL_SLOT_BYTES]
                    .copy_from_slice(&slot_bytes);
            }
            let disk_off = self.wal_start + (start_slot * WAL_SLOT_BYTES) as u64;
            self.check_injected_io_fault()
                .map_err(|_| WatchError::Storage)?;
            let write_res = self.file.seek(SeekFrom::Start(disk_off)).and_then(|_| {
                #[cfg(test)]
                if let Some(partial) = self.partial_wal_write_bytes.take() {
                    let cut = partial.min(total_bytes);
                    if cut > 0 {
                        let _ = self.file.write_all(&self.frame_scratch[..cut]);
                    }
                    return Err(std::io::ErrorKind::WriteZero.into());
                }
                self.file.write_all(&self.frame_scratch[..total_bytes])
            });
            if write_res.is_err() {
                // A failed or partial contiguous `write_all` may have written part of
                // `start_slot .. start_slot + entries.len()` on disk; zero every touched slot or
                // quarantine it if zeroing fails so partial/duplicate records never survive.
                for i in 0..entries.len() {
                    self.zero_wal_slot_or_quarantine((start_slot + i) as u8);
                }
                self.recompute_min_stale_wal_ts();
                return Err(WatchError::Storage);
            }
            let mut need_recompute_min = false;
            for (i, entry) in entries.iter().enumerate() {
                let slot = start_slot + i;
                let prev = std::mem::replace(
                    &mut self.wal_state[slot],
                    WalSlotState::Active {
                        seq: entry.seq,
                        ts: entry.point.ts,
                    },
                );
                if let WalSlotState::FreeStale { ts, .. } = prev
                    && ts == self.min_stale_wal_ts
                {
                    need_recompute_min = true;
                }
                self.wal_slots.push_back(slot as u8);
            }
            self.wal_hand = ((start_slot + entries.len()) % WAL_SLOTS) as u8;
            if need_recompute_min {
                self.recompute_min_stale_wal_ts();
            }
            return Ok(entries.len());
        }

        let base_wal_len = self.wal_slots.len();
        let mut written = 0usize;
        for entry in entries {
            let Some(slot) = self.scan_free_wal_slot() else {
                break;
            };
            if let Err(err) = self.write_entry_to_wal_slot(slot, entry) {
                // Roll back all `written` orphan slots from `wal_slots` and scrub/quarantine
                // them on disk so `wal_slots.len()` stays aligned with `active_tail_slice().len()`
                // and no duplicate sequence numbers remain on disk.
                while self.wal_slots.len() > base_wal_len {
                    let orphan = self.wal_slots.pop_back().unwrap();
                    self.zero_wal_slot_or_quarantine(orphan);
                }
                self.recompute_min_stale_wal_ts();
                return Err(err);
            }
            written += 1;
        }
        Ok(written)
    }

    pub(super) fn flush_unpersisted_tail_to_wal(&mut self) -> Result<(), WatchError> {
        let persisted = self.wal_slots.len();
        let active_len = self.entries.active_tail_slice().len();
        if persisted >= active_len {
            return Ok(());
        }
        let free = self.free_wal_slot_count();
        if free == 0 {
            return Ok(());
        }
        let count = (active_len - persisted).min(free);
        let mut buf = [empty_store_entry(); SEG_POINTS];
        buf[..count]
            .copy_from_slice(&self.entries.active_tail_slice()[persisted..persisted + count]);
        self.persist_entries_to_free_wal_slots(&buf[..count])?;
        Ok(())
    }

    pub(super) fn append_tail_entries_nonblocking(
        &mut self,
        entries: &[Entry],
    ) -> Result<(), WatchError> {
        if entries.is_empty() {
            return Ok(());
        }
        self.poll_reclaim();
        self.flush_unpersisted_tail_to_wal()?;
        let can_persist = if self.wal_slots.len() == self.entries.active_tail_slice().len() {
            self.free_wal_slot_count().min(entries.len())
        } else {
            0
        };
        if can_persist > 0 {
            let written = self.persist_entries_to_free_wal_slots(&entries[..can_persist])?;
            for &entry in &entries[..written] {
                self.entries.push_tail(entry);
            }
            for &entry in &entries[written..] {
                self.entries.push_tail(entry);
            }
        } else {
            for &entry in entries {
                self.entries.push_tail(entry);
            }
        }
        Ok(())
    }

    pub(super) fn append_wal_entry_for_upgrade(&mut self, entry: &Entry) -> Result<u8, WatchError> {
        let slot = self.scan_free_wal_slot().ok_or(WatchError::Storage)?;
        self.write_entry_to_wal_slot(slot, entry)?;
        Ok(slot)
    }

    pub(super) fn scrub_expired_stale_wal_slots(&mut self, cutoff: i64) -> bool {
        if cutoff <= self.min_stale_wal_ts {
            return false;
        }
        self.poll_reclaim();
        let mut max_pending_expired_epoch = 0u64;
        let mut scrubbed = false;
        for idx in 0..WAL_SLOTS {
            match self.wal_state[idx] {
                WalSlotState::FreeStale { ts, .. } if ts < cutoff => {
                    let off = self.wal_start + (idx * WAL_SLOT_BYTES) as u64;
                    if self.zero_at_post_commit("watch store wal scrub zero", off, WAL_SLOT_BYTES) {
                        self.wal_state[idx] = WalSlotState::FreeClean;
                        scrubbed = true;
                    }
                }
                WalSlotState::PendingSync { seal_epoch, ts, .. } if ts < cutoff => {
                    max_pending_expired_epoch = max_pending_expired_epoch.max(seal_epoch);
                }
                WalSlotState::FreeClean
                | WalSlotState::FreeStale { .. }
                | WalSlotState::PendingSync { .. }
                | WalSlotState::Active { .. }
                | WalSlotState::Quarantined => {}
            }
        }
        if max_pending_expired_epoch > 0 {
            let req = self
                .open_batch_epoch
                .map_or(max_pending_expired_epoch, |e| {
                    e.max(max_pending_expired_epoch)
                });
            self.open_batch_epoch = Some(req);
        }
        self.recompute_min_stale_wal_ts();
        scrubbed
    }
}
