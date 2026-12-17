//! Crash-recovery parser (`parse_v2`), interval-coverage WAL recovery, and store reopen
//! hydration (`finish_open_v2`, `build_ring_from_parsed_v2`) for Process Watch v2.

use super::{
    super::{
        WatchError,
        v2::{
            SEG_POINTS, WAL_SLOT_BYTES, WAL_SLOTS, WatchEntryRing, WatchSegment, decode_wal_slot,
        },
    },
    ACK_BLOCK_BYTES, ACK_SLOT_BYTES, CAPACITY, EXPIRY_COMPACT_GRACE_MS, Entry, MAGIC, MAX_BYTES,
    MAX_META_LEN, Metadata, RETENTION_MS, SEG_HEADER_BYTES, Store, WAL_BYTES, align_up_64,
    arena::{SegDiskLoc, SegSlot, segment_front_trim, try_parse_valid_wseg},
    decode_ack_slot, empty_store_entry, encode_ack_slot, validate_meta,
    wal_sync::{PendingArenaReclaim, WalSlotState, WalSyncController},
    write_zeros,
};
use crate::history::quant::crc32c;
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::PathBuf,
    sync::Arc,
};

pub(super) struct V2ParsedStore {
    meta: Metadata,
    ack_start: u64,
    ack_gen: u64,
    ack_seq: u64,
    budget_floor: u64,
    next_ack_slot: u8,
    max_unreported_gap_seq: u64,
    wal_start: u64,
    arena_start: u64,
    file_end: u64,
    segments: Vec<(SegDiskLoc, Arc<WatchSegment>)>,
    superseded_locs: Vec<SegDiskLoc>,
    wal_entries: Vec<(u8, Entry)>,
    stale_wal_slots: Vec<(u8, u64, i64)>,
    zero_spans: Vec<(u64, usize)>,
    next: u64,
    damaged: bool,
}

/// Checks whether `seq` is covered by `[first_seq, last_seq]` of any intact `WSEG` segment in
/// `segments` (sorted with strictly disjoint `[first_seq, last_seq]` intervals).
fn is_seq_covered_by_segments(segments: &[(SegDiskLoc, Arc<WatchSegment>)], seq: u64) -> bool {
    let idx = segments.partition_point(|(_, s)| s.last_seq < seq);
    segments
        .get(idx)
        .is_some_and(|(_, s)| seq >= s.first_seq && seq <= s.last_seq)
}

impl Store {
    pub(super) fn parse_v2(
        file: &mut File,
        size: u64,
        cutoff: i64,
    ) -> Result<V2ParsedStore, WatchError> {
        if !(16..=MAX_BYTES).contains(&size) {
            return Err(WatchError::Invalid);
        }
        let mut raw = Vec::new();
        raw.try_reserve_exact(size as usize)
            .map_err(|_| WatchError::Storage)?;
        raw.resize(size as usize, 0);
        file.seek(SeekFrom::Start(0))
            .and_then(|_| file.read_exact(&mut raw))
            .map_err(|_| WatchError::Storage)?;

        if &raw[..8] != MAGIC {
            return Err(WatchError::Invalid);
        }
        let meta_len = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
        if meta_len == 0 || meta_len > MAX_META_LEN {
            return Err(WatchError::Invalid);
        }
        let ack_start = align_up_64(16 + meta_len as u64);
        let wal_start = ack_start + ACK_BLOCK_BYTES;
        let arena_start = wal_start + WAL_BYTES;
        if size < arena_start {
            return Err(WatchError::Invalid);
        }
        let meta_slice = &raw[16..16 + meta_len];
        if crc32c(meta_slice) != u32::from_le_bytes(raw[12..16].try_into().unwrap()) {
            return Err(WatchError::Invalid);
        }
        if raw[16 + meta_len..ack_start as usize]
            .iter()
            .any(|&b| b != 0)
        {
            return Err(WatchError::Invalid);
        }
        let meta: Metadata = serde_json::from_slice(meta_slice).map_err(|_| WatchError::Invalid)?;
        validate_meta(&meta)?;

        let mut zero_spans: Vec<(u64, usize)> = Vec::new();
        // Parse dual ping-pong state/gap-acknowledgment slots (`ack_start .. wal_start`, 2 * 32 B).
        let mut ack_gen = 0u64;
        let mut ack_seq = 0u64;
        let mut budget_floor = 0u64;
        let mut best_ack_slot: Option<u8> = None;
        for slot_i in 0..2usize {
            let off = ack_start as usize + slot_i * ACK_SLOT_BYTES;
            let slot_bytes: &[u8; ACK_SLOT_BYTES] =
                raw[off..off + ACK_SLOT_BYTES].try_into().unwrap();
            if slot_bytes.iter().all(|&b| b == 0) {
                continue;
            }
            match decode_ack_slot(slot_bytes) {
                Some((g, s, bf)) => {
                    if g > ack_gen {
                        ack_gen = g;
                        ack_seq = s;
                        budget_floor = bf;
                        best_ack_slot = Some(slot_i as u8);
                    }
                }
                None => {
                    zero_spans.push((ack_start + (slot_i * ACK_SLOT_BYTES) as u64, ACK_SLOT_BYTES));
                }
            }
        }
        let next_ack_slot = match best_ack_slot {
            Some(0) => 1,
            _ => 0,
        };
        let mut superseded_locs: Vec<SegDiskLoc> = Vec::new();
        let arena = &raw[arena_start as usize..];
        let mut damaged = !arena.len().is_multiple_of(8);

        // 1. Scan Arena (`arena_start .. size`) for 8-byte-aligned CRC-verified `WSEG` frames.
        //    Never trust `slot_bytes` of a frame whose CRC failed.
        let mut segments: Vec<(SegDiskLoc, Arc<WatchSegment>)> = Vec::new();
        let mut pos = 0usize;
        while pos < arena.len() {
            if pos + 8 <= arena.len() && arena[pos..pos + 8] == [0u8; 8] {
                pos += 8;
                while pos + 8 <= arena.len() && arena[pos..pos + 8] == [0u8; 8] {
                    pos += 8;
                }
                continue;
            }
            if let Some((slot_bytes, payload_len, seg)) = try_parse_valid_wseg(arena, pos) {
                let abs_off = arena_start + pos as u64;
                if arena[pos + SEG_HEADER_BYTES + payload_len..pos + slot_bytes]
                    .iter()
                    .any(|&b| b != 0)
                {
                    damaged = true;
                    zero_spans.push((
                        abs_off + (SEG_HEADER_BYTES + payload_len) as u64,
                        slot_bytes - (SEG_HEADER_BYTES + payload_len),
                    ));
                }
                segments.push((
                    SegDiskLoc {
                        offset: abs_off,
                        slot_bytes: slot_bytes as u32,
                    },
                    Arc::new(seg),
                ));
                pos += slot_bytes;
                continue;
            }
            if pos + 8 > arena.len() && arena[pos..].iter().all(|&b| b == 0) {
                break;
            }
            damaged = true;
            let bad_start = pos;
            pos = (pos + 8).min(arena.len());
            while pos + 8 <= arena.len() {
                if arena[pos..pos + 8] == [0u8; 8] || try_parse_valid_wseg(arena, pos).is_some() {
                    break;
                }
                pos += 8;
            }
            if pos < arena.len() && pos + 8 > arena.len() {
                pos = arena.len();
            }
            zero_spans.push((arena_start + bad_start as u64, pos - bad_start));
        }

        segments.sort_unstable_by_key(|(_, seg)| (seg.first_seq, std::cmp::Reverse(seg.last_seq)));
        // Deduplicate/reject overlapping segments keeping newer sequence numbers.
        let mut clean_segments: Vec<(SegDiskLoc, Arc<WatchSegment>)> =
            Vec::with_capacity(segments.len());
        for (loc, seg) in segments {
            while let Some(&(prev_loc, ref prev_seg)) = clean_segments.last() {
                if prev_seg.last_seq >= seg.first_seq {
                    let is_compaction_suffix =
                        prev_seg.first_seq < seg.first_seq && prev_seg.last_seq == seg.last_seq;
                    if is_compaction_suffix {
                        superseded_locs.push(prev_loc);
                    } else {
                        damaged = true;
                        zero_spans.push((prev_loc.offset, prev_loc.slot_bytes as usize));
                    }
                    clean_segments.pop();
                } else {
                    break;
                }
            }
            clean_segments.push((loc, seg));
        }

        // 2. Scan dual-bank fixed-slot WAL (`wal_start .. arena_start`, 256 * 122 B).
        let wal = &raw[wal_start as usize..arena_start as usize];
        let mut wal_entries: Vec<(u8, Entry)> = Vec::new();
        for (slot_idx, slot_bytes) in wal.as_chunks::<WAL_SLOT_BYTES>().0.iter().enumerate() {
            if slot_bytes.iter().all(|&b| b == 0) {
                continue;
            }
            match decode_wal_slot(slot_bytes) {
                Some(entry) => wal_entries.push((slot_idx as u8, entry)),
                None => {
                    damaged = true;
                    zero_spans.push((
                        wal_start + (slot_idx * WAL_SLOT_BYTES) as u64,
                        WAL_SLOT_BYTES,
                    ));
                }
            }
        }

        wal_entries.sort_by_key(|&(slot_idx, ref e)| (e.seq, slot_idx));
        let mut clean_wal: Vec<(u8, Entry)> = Vec::with_capacity(wal_entries.len());
        let mut stale_wal_slots: Vec<(u8, u64, i64)> = Vec::new();
        for (slot_idx, entry) in wal_entries {
            if is_seq_covered_by_segments(&clean_segments, entry.seq) {
                stale_wal_slots.push((slot_idx, entry.seq, entry.point.ts));
                continue;
            }
            if clean_wal
                .last()
                .is_some_and(|(_, prev)| entry.seq <= prev.seq)
            {
                damaged = true;
                zero_spans.push((
                    wal_start + (usize::from(slot_idx) * WAL_SLOT_BYTES) as u64,
                    WAL_SLOT_BYTES,
                ));
                continue;
            }
            clean_wal.push((slot_idx, entry));
        }

        let max_seg_seq = clean_segments.last().map(|(_, s)| s.last_seq);
        let max_wal_seq = clean_wal.last().map(|(_, e)| e.seq);
        let last_seq = match (max_seg_seq, max_wal_seq) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let next = last_seq
            .map_or(Some(1), |s| s.checked_add(1))
            .ok_or(WatchError::Invalid)?;
        let min_keep_seq = next.saturating_sub(CAPACITY as u64).max(budget_floor);

        clean_segments.retain(|(loc, seg)| {
            if seg.last_seq < min_keep_seq {
                zero_spans.push((loc.offset, loc.slot_bytes as usize));
                false
            } else {
                true
            }
        });
        clean_wal.retain(|&(slot_idx, ref e)| {
            if e.seq < min_keep_seq {
                zero_spans.push((
                    wal_start + (usize::from(slot_idx) * WAL_SLOT_BYTES) as u64,
                    WAL_SLOT_BYTES,
                ));
                false
            } else {
                true
            }
        });

        // Verify timestamp monotonicity and detect any interior sequence gaps (`prev + 1 != cur`)
        // across the merged stream of intact segments and uncovered WAL entries.
        // Front capacity eviction, front 7-day retention eviction, and front expiry compaction only
        // advance the starting sequence of the very first retained item (`prev_seq_end == None`),
        // so they never falsely report `damaged`. Each interior gap is reported only once when
        // first observed (`cur_first_seq > ack_seq`).
        let (mut si, mut wi) = (0usize, 0usize);
        let mut prev_ts: Option<i64> = None;
        let mut prev_seq_end: Option<u64> = None;
        let mut max_unreported_gap_seq = 0u64;
        while si < clean_segments.len() || wi < clean_wal.len() {
            let take_seg = match (clean_segments.get(si), clean_wal.get(wi)) {
                (Some((_, seg)), Some((_, wal_e))) => seg.first_seq < wal_e.seq,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if take_seg {
                let seg = &clean_segments[si].1;
                if prev_ts.is_some_and(|pt| pt > seg.first_ts) {
                    return Err(WatchError::Invalid);
                }
                if seg.last_ts >= cutoff {
                    if prev_seq_end.is_some_and(|prev| prev + 1 != seg.first_seq)
                        && seg.first_seq > ack_seq
                    {
                        damaged = true;
                        max_unreported_gap_seq = max_unreported_gap_seq.max(seg.first_seq);
                    }
                    prev_seq_end = Some(seg.last_seq);
                }
                prev_ts = Some(seg.last_ts);
                si += 1;
            } else {
                let wal_e = &clean_wal[wi].1;
                if prev_ts.is_some_and(|pt| pt > wal_e.point.ts) {
                    return Err(WatchError::Invalid);
                }
                if wal_e.point.ts >= cutoff {
                    if prev_seq_end.is_some_and(|prev| prev + 1 != wal_e.seq) && wal_e.seq > ack_seq
                    {
                        damaged = true;
                        max_unreported_gap_seq = max_unreported_gap_seq.max(wal_e.seq);
                    }
                    prev_seq_end = Some(wal_e.seq);
                }
                prev_ts = Some(wal_e.point.ts);
                wi += 1;
            }
        }

        Ok(V2ParsedStore {
            meta,
            ack_start,
            ack_gen,
            ack_seq,
            budget_floor,
            next_ack_slot,
            max_unreported_gap_seq,
            wal_start,
            arena_start,
            file_end: size,
            segments: clean_segments,
            superseded_locs,
            wal_entries: clean_wal,
            stale_wal_slots,
            zero_spans,
            next,
            damaged,
        })
    }

    pub(super) fn build_ring_from_parsed_v2(parsed: V2ParsedStore, cutoff: i64) -> WatchEntryRing {
        let min_keep_seq = parsed
            .next
            .saturating_sub(CAPACITY as u64)
            .max(parsed.budget_floor);
        let kept_segs: Vec<Arc<WatchSegment>> = parsed
            .segments
            .into_iter()
            .map(|(_, seg)| seg)
            .filter(|seg| seg.last_ts >= cutoff && seg.last_seq >= min_keep_seq)
            .collect();
        let kept_wal: Vec<Entry> = parsed
            .wal_entries
            .into_iter()
            .map(|(_, e)| e)
            .filter(|e| e.seq >= min_keep_seq && e.point.ts >= cutoff)
            .collect();

        let mut seg_deq: VecDeque<Arc<WatchSegment>> =
            VecDeque::with_capacity(kept_segs.len() + kept_wal.len() / SEG_POINTS + 1);
        let mut seg_scratch = Vec::new();
        let mut col_scratch = Vec::new();
        let mut wal_cursor = 0usize;

        for seg in kept_segs {
            let end =
                wal_cursor + kept_wal[wal_cursor..].partition_point(|e| e.seq < seg.first_seq);
            if wal_cursor < end {
                for chunk in kept_wal[wal_cursor..end].chunks(SEG_POINTS) {
                    seg_deq.push_back(Arc::new(WatchSegment::encode_into(
                        chunk,
                        &mut seg_scratch,
                        &mut col_scratch,
                    )));
                }
                wal_cursor = end;
            }
            seg_deq.push_back(seg);
        }

        let trailing = &kept_wal[wal_cursor..];
        let full_trailing = trailing.len() / SEG_POINTS;
        for chunk in trailing[..full_trailing * SEG_POINTS]
            .as_chunks::<SEG_POINTS>()
            .0
        {
            seg_deq.push_back(Arc::new(WatchSegment::encode_into(
                chunk,
                &mut seg_scratch,
                &mut col_scratch,
            )));
        }
        let tail = trailing[full_trailing * SEG_POINTS..].to_vec();

        let mut head_skip = 0usize;
        while let Some(front) = seg_deq.front() {
            let trim = segment_front_trim(front, min_keep_seq, cutoff);
            if trim >= front.len() {
                seg_deq.pop_front();
            } else {
                head_skip = trim;
                break;
            }
        }
        WatchEntryRing::from_segments_and_tail(seg_deq, head_skip, tail)
    }

    pub(super) fn finish_open_v2(
        mut file: File,
        path: PathBuf,
        mut parsed: V2ParsedStore,
        now: i64,
        ack_damage: bool,
    ) -> Result<Self, WatchError> {
        for (off, len) in parsed.zero_spans.drain(..) {
            write_zeros(&mut file, off, len).map_err(|_| WatchError::Storage)?;
        }
        let mut cur_ack_gen = parsed.ack_gen;
        let mut cur_ack_seq = parsed.ack_seq;
        let mut cur_next_ack_slot = parsed.next_ack_slot;
        let mut ack_written = false;
        if ack_damage && parsed.max_unreported_gap_seq > parsed.ack_seq {
            let new_gen = cur_ack_gen.saturating_add(1);
            let slot_bytes =
                encode_ack_slot(new_gen, parsed.max_unreported_gap_seq, parsed.budget_floor);
            let slot_off =
                parsed.ack_start + u64::from(cur_next_ack_slot) * (ACK_SLOT_BYTES as u64);
            file.seek(SeekFrom::Start(slot_off))
                .and_then(|_| file.write_all(&slot_bytes))
                .map_err(|_| WatchError::Storage)?;
            cur_ack_gen = new_gen;
            cur_ack_seq = parsed.max_unreported_gap_seq;
            cur_next_ack_slot ^= 1;
            ack_written = true;
        }

        let cutoff = now.saturating_sub(RETENTION_MS);
        let min_keep_seq = parsed
            .next
            .saturating_sub(CAPACITY as u64)
            .max(parsed.budget_floor);

        // Prune whole expired/evicted segments on disk.
        let mut kept_segs: Vec<(SegDiskLoc, Arc<WatchSegment>)> =
            Vec::with_capacity(parsed.segments.len());
        for (loc, seg) in parsed.segments {
            if seg.last_ts < cutoff || seg.last_seq < min_keep_seq {
                write_zeros(&mut file, loc.offset, loc.slot_bytes as usize)
                    .map_err(|_| WatchError::Storage)?;
                continue;
            }
            if kept_segs.is_empty() && segment_front_trim(&seg, min_keep_seq, cutoff) >= seg.len() {
                write_zeros(&mut file, loc.offset, loc.slot_bytes as usize)
                    .map_err(|_| WatchError::Storage)?;
                continue;
            }
            kept_segs.push((loc, seg));
        }

        let mut wal_state = Box::new([WalSlotState::FreeClean; WAL_SLOTS]);
        let mut min_stale_wal_ts = i64::MAX;
        let mut has_pending_open_sync = ack_written;

        // Scrub expired stale WAL slots (`ts < cutoff` or `seq < min_keep_seq`); gate non-expired
        // stale WAL slots behind open sync batch 1 before reuse.
        for (slot_idx, seq, ts) in parsed.stale_wal_slots {
            if ts < cutoff || seq < min_keep_seq {
                write_zeros(
                    &mut file,
                    parsed.wal_start + (usize::from(slot_idx) * WAL_SLOT_BYTES) as u64,
                    WAL_SLOT_BYTES,
                )
                .map_err(|_| WatchError::Storage)?;
            } else {
                wal_state[usize::from(slot_idx)] = WalSlotState::PendingSync {
                    seal_epoch: 1,
                    seq,
                    ts,
                };
                min_stale_wal_ts = min_stale_wal_ts.min(ts);
                has_pending_open_sync = true;
            }
        }

        // Filter uncovered WAL entries against `min_keep_seq` and `cutoff`.
        let mut retained_wal: Vec<(u8, Entry)> = Vec::with_capacity(parsed.wal_entries.len());
        for (slot_idx, entry) in parsed.wal_entries {
            if entry.seq < min_keep_seq || entry.point.ts < cutoff {
                write_zeros(
                    &mut file,
                    parsed.wal_start + (usize::from(slot_idx) * WAL_SLOT_BYTES) as u64,
                    WAL_SLOT_BYTES,
                )
                .map_err(|_| WatchError::Storage)?;
            } else {
                retained_wal.push((slot_idx, entry));
            }
        }

        // Reconstruct `free_spans` from unused gaps in `[arena_start .. file_end]`, keeping
        // unzeroed `superseded_locs` excluded until sync batch 1 confirms.
        let mut phys: Vec<(u64, u64)> =
            Vec::with_capacity(kept_segs.len() + parsed.superseded_locs.len());
        for &(loc, _) in &kept_segs {
            phys.push((loc.offset, u64::from(loc.slot_bytes)));
        }
        for &loc in &parsed.superseded_locs {
            phys.push((loc.offset, u64::from(loc.slot_bytes)));
        }
        phys.sort_unstable_by_key(|&(off, _)| off);
        let mut free_spans = Vec::with_capacity(16);
        let mut cursor = parsed.arena_start;
        for &(off, len) in &phys {
            if off > cursor {
                free_spans.push((cursor, off - cursor));
            }
            cursor = cursor.max(off + len);
        }
        let target_end = cursor.max(parsed.arena_start);
        if target_end < parsed.file_end {
            file.set_len(target_end).map_err(|_| WatchError::Storage)?;
        }

        let mut pending_arena_reclaims = VecDeque::with_capacity(8 + parsed.superseded_locs.len());
        for loc in parsed.superseded_locs {
            has_pending_open_sync = true;
            pending_arena_reclaims.push_back(PendingArenaReclaim {
                retire_epoch: 1,
                loc,
                event: "watch store reopen superseded compact zero",
            });
        }

        // Partition `retained_wal` into interior runs (`seq < max_kept_seg_seq`) and trailing
        // records (`seq > max_kept_seg_seq`). WAL slots for re-sealed chunks are marked
        // `PendingSync` only if their replacement segment actually writes to disk; if deferred in
        // memory, they stay `Active` inside `SegSlot::Deferred`.
        let max_kept_seg_seq = kept_segs.last().map_or(0, |(_, s)| s.last_seq);
        let interior_end = retained_wal.partition_point(|(_, e)| e.seq < max_kept_seg_seq);
        let trailing_wal = &retained_wal[interior_end..];
        let full_trailing_chunks = trailing_wal.len() / SEG_POINTS;
        let sealed_wal_end = interior_end + full_trailing_chunks * SEG_POINTS;

        let rem_wal = &retained_wal[sealed_wal_end..];
        let mut wal_slots = VecDeque::with_capacity(SEG_POINTS);
        let mut wal_hand = 0u8;
        for &(slot_idx, ref entry) in rem_wal {
            wal_state[usize::from(slot_idx)] = WalSlotState::Active {
                seq: entry.seq,
                ts: entry.point.ts,
            };
            wal_slots.push_back(slot_idx);
            wal_hand = ((usize::from(slot_idx) + 1) % WAL_SLOTS) as u8;
        }

        let open_batch_epoch = has_pending_open_sync.then_some(1);
        let next_sync_epoch = if has_pending_open_sync { 2 } else { 1 };

        let mut store = Self {
            file,
            path,
            meta: parsed.meta,
            entries: WatchEntryRing::new(),
            next: parsed.next,
            damaged: parsed.damaged,
            generation: 0,
            wal_start: parsed.wal_start,
            arena_start: parsed.arena_start,
            file_end: target_end,
            wal_hand,
            wal_slots,
            wal_state,
            wal_sync: WalSyncController::new(),
            next_sync_epoch,
            open_batch_epoch,
            applied_sync_epoch: 0,
            min_stale_wal_ts,
            min_retained_seq_floor: min_keep_seq,
            ack_gen: cur_ack_gen,
            ack_seq: cur_ack_seq,
            persisted_budget_floor: parsed.budget_floor,
            next_ack_slot: cur_next_ack_slot,
            pending_arena_reclaims,
            seg_locs: VecDeque::new(),
            deferred_seg_count: 0,
            free_spans,
            proj_scratch: Vec::with_capacity(16),
            seg_scratch: Vec::with_capacity(2048),
            col_scratch: Vec::with_capacity(1600),
            frame_scratch: Vec::with_capacity(2048),
            #[cfg(test)]
            fail_write_countdown: None,
            #[cfg(test)]
            fail_write_once_at: None,
            #[cfg(test)]
            partial_wal_write_bytes: None,
            #[cfg(test)]
            fail_arena_writes: false,
            #[cfg(test)]
            test_max_bytes: None,
        };

        let est_segs = kept_segs.len() + sealed_wal_end / SEG_POINTS + 2;
        let mut merged_locs: VecDeque<SegSlot> = VecDeque::with_capacity(est_segs);
        let mut merged_segs: VecDeque<Arc<WatchSegment>> = VecDeque::with_capacity(est_segs);
        let mut wal_cursor = 0usize;

        for (loc, seg) in kept_segs {
            let end = wal_cursor
                + retained_wal[wal_cursor..interior_end]
                    .partition_point(|(_, e)| e.seq < seg.first_seq);
            if wal_cursor < end {
                for chunk in retained_wal[wal_cursor..end].chunks(SEG_POINTS) {
                    let (slot, rec_seg) = store.seal_recovery_wal_chunk(chunk)?;
                    merged_locs.push_back(slot);
                    merged_segs.push_back(rec_seg);
                }
                wal_cursor = end;
            }
            merged_locs.push_back(SegSlot::OnDisk(loc));
            merged_segs.push_back(seg);
        }

        for chunk_idx in 0..full_trailing_chunks {
            let chunk = &trailing_wal[chunk_idx * SEG_POINTS..(chunk_idx + 1) * SEG_POINTS];
            let (slot, rec_seg) = store.seal_recovery_wal_chunk(chunk)?;
            merged_locs.push_back(slot);
            merged_segs.push_back(rec_seg);
        }

        let mut head_skip = 0usize;
        while let Some(front) = merged_segs.front() {
            let trim = segment_front_trim(front, min_keep_seq, cutoff);
            if trim >= front.len() {
                merged_segs.pop_front();
                if let Some(old_slot) = merged_locs.pop_front() {
                    store.retire_seg_slot(old_slot, "watch store reopen trim zero");
                }
            } else {
                head_skip = trim;
                break;
            }
        }

        let tail_vec: Vec<Entry> = rem_wal.iter().map(|&(_, e)| e).collect();
        store.seg_locs = merged_locs;
        store.entries = WatchEntryRing::from_segments_and_tail(merged_segs, head_skip, tail_vec);

        if !store.has_projected_arena_headroom() {
            store.ensure_arena_headroom_after_commit();
        }

        let compact_before = cutoff.saturating_sub(EXPIRY_COMPACT_GRACE_MS);
        if store
            .entries
            .sealed_segments()
            .front()
            .is_some_and(|seg| seg.first_ts < compact_before)
        {
            store.compact_expired_front_segment()?;
        }

        store.file.flush().map_err(|_| WatchError::Storage)?;
        store.flush_open_batch_request();
        Ok(store)
    }

    fn seal_recovery_wal_chunk(
        &mut self,
        chunk: &[(u8, Entry)],
    ) -> Result<(SegSlot, Arc<WatchSegment>), WatchError> {
        let mut batch = [empty_store_entry(); SEG_POINTS];
        for (dst, &(_, entry)) in batch.iter_mut().zip(chunk) {
            *dst = entry;
        }
        let rec_seg = Arc::new(WatchSegment::encode_into(
            &batch[..chunk.len()],
            &mut self.seg_scratch,
            &mut self.col_scratch,
        ));
        let soft_max = self.arena_soft_max();
        let mut rec_loc = self.write_wseg_to_new_slot(&rec_seg.data, soft_max)?;
        if rec_loc.is_none() {
            let hard_max = self.arena_hard_max();
            rec_loc = self.write_wseg_to_new_slot(&rec_seg.data, hard_max)?;
        }
        let slot = if let Some(loc) = rec_loc {
            let epoch = self.current_batch_epoch();
            for &(slot_idx, ref entry) in chunk {
                self.wal_state[usize::from(slot_idx)] = WalSlotState::PendingSync {
                    seal_epoch: epoch,
                    seq: entry.seq,
                    ts: entry.point.ts,
                };
                self.min_stale_wal_ts = self.min_stale_wal_ts.min(entry.point.ts);
            }
            SegSlot::OnDisk(loc)
        } else {
            // Replacement segment could not be written to disk yet: keep its WAL slots `Active`
            // until `flush_deferred_segments_best_effort` writes `rec_seg` to Arena.
            let _ = self.current_batch_epoch();
            let mut pinned = Vec::with_capacity(chunk.len());
            for &(slot_idx, ref entry) in chunk {
                self.wal_state[usize::from(slot_idx)] = WalSlotState::Active {
                    seq: entry.seq,
                    ts: entry.point.ts,
                };
                pinned.push(slot_idx);
            }
            self.deferred_seg_count += 1;
            SegSlot::Deferred {
                pinned_wal_slots: pinned,
            }
        };
        Ok((slot, rec_seg))
    }
}
