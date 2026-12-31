//! Retention expiry, sparse front-segment compaction, Arena size ceiling, headroom maintenance,
//! and fragmentation tests for `Store`.

use super::super::v2::decode_wal_slot;
use super::tests::{high_entropy_point, meta, path, point, splitmix64};
use super::*;

// Large high-entropy segments (> 8 KiB) encode, expire partially, and evict cleanly.
#[test]
fn large_high_entropy_segments_expire_and_roll_without_buffer_limit() {
    let p = path("large-segment");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut rng = 0x1234_5678_9abc_def0u64;
    let mut store = Store::create(&p, meta()).unwrap();
    let mut ts = t0;
    for i in 0..(2 * SEG_POINTS + 10) {
        let r = splitmix64(&mut rng);
        ts += 5_000 + ((r % 300) as i64) - 150;
        let pt = high_entropy_point(ts, r, i % 2 == 0);
        let pid = (i % 97) as u32 + 10;
        store.push(pid, 1_000 + i as i64, &pt).unwrap();
    }
    assert!(
        store.entries.sealed_segments()[0].data.len() > 8_192,
        "expected segment > 8192 B to exercise unbounded codec, got {} B",
        store.entries.sealed_segments()[0].data.len()
    );
    // Step retention cutoff point-by-point across the entire first >8 KiB segment and halfway into the second.
    let all_before: Vec<Entry> = store.entries.iter().collect();
    for step in 0..180usize {
        let cutoff_target = all_before[step].point.ts + 1;
        store.prune(cutoff_target + RETENTION_MS).unwrap();
        assert_eq!(store.entries.len(), all_before.len() - (step + 1));
    }
    let expected_front = all_before[180];
    assert_eq!(store.entries.front_seq(), Some(expected_front.seq));
    let now_after = all_before[179].point.ts + 1 + RETENTION_MS;
    drop(store);

    let reopened = Store::open(&p, now_after).unwrap();
    assert_eq!(reopened.entries.len(), all_before.len() - 180);
    assert_eq!(reopened.entries.front().unwrap().seq, expected_front.seq);
    assert!(!reopened.damaged);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// 5-second cadence reaching 7-day retention never rewrites partial front segments on disk
// and only zeroes the segment slot once the entire segment has expired.
#[test]
fn seven_day_five_second_expiry_avoids_partial_rewrites_and_caches_front_bounds() {
    let p = path("seven-day-whole-seg");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    for i in 0..(3 * SEG_POINTS) {
        let jitter = ((i % 7) as i64 - 3) * 11;
        store
            .push(
                42,
                100,
                &point(t0 + (i as i64) * 5_000 + jitter, i as u64 + 10),
            )
            .unwrap();
    }
    store.sync_and_reclaim_for_test();
    let seg0_loc = store.seg_locs[0].unwrap();
    let seg0_last_ts = store.entries.sealed_segments()[0].last_ts;
    let disk_before = std::fs::read(&p).unwrap();
    let seg0_bytes_before = &disk_before
        [seg0_loc.offset as usize..(seg0_loc.offset + u64::from(seg0_loc.slot_bytes)) as usize];

    // Expire 64 points inside segment 0: memory advances `head_skip`, disk segment 0 stays untouched.
    let ts_63 = store.entries.iter().nth(63).unwrap().point.ts;
    let partial_now = ts_63 + 1 + RETENTION_MS;
    store.prune(partial_now).unwrap();
    assert_eq!(store.entries.len(), 3 * SEG_POINTS - 64);
    assert_eq!(store.entries.front_seq(), Some(65));
    let disk_mid = std::fs::read(&p).unwrap();
    let seg0_bytes_mid = &disk_mid
        [seg0_loc.offset as usize..(seg0_loc.offset + u64::from(seg0_loc.slot_bytes)) as usize];
    assert_eq!(
        seg0_bytes_mid, seg0_bytes_before,
        "front segment must not be rewritten in place on partial expiry"
    );

    // Once segment 0's `last_ts` expires, the entire slot is zeroed on disk at once.
    let full_seg0_expired_now = seg0_last_ts + 1 + RETENTION_MS;
    store.prune(full_seg0_expired_now).unwrap();
    assert_eq!(store.entries.len(), 2 * SEG_POINTS);
    assert_eq!(store.entries.front_seq(), Some(SEG_POINTS as u64 + 1));
    let disk_after = std::fs::read(&p).unwrap();
    assert!(
        disk_after
            [seg0_loc.offset as usize..(seg0_loc.offset + u64::from(seg0_loc.slot_bytes)) as usize]
            .iter()
            .all(|&b| b == 0)
    );
    drop(store);
    std::fs::remove_file(&p).unwrap();
}

// Recording far past the capacity with random segment sizes keeps the file size strictly bounded
// and never fragments past `MAX_BYTES`. Every segment has been replaced twice after three times
// the capacity (393,216 points = 3,072 segments).
#[test]
fn random_segment_sizes_past_the_capacity_keep_the_file_bounded() {
    random_segment_sizes(3);
}

// The same over ten times the capacity (1,310,720 points = 10,240 segments).
#[test]
#[ignore = "takes a minute or more; the nightly live tests run it"]
fn ten_times_capacity_random_segment_sizes_keep_file_bounded() {
    random_segment_sizes(10);
}

fn random_segment_sizes(capacities: usize) {
    let p = path(&format!("random-fragmentation-{capacities}"));
    let _ = std::fs::remove_file(&p);
    let mut store = Store::create(&p, meta()).unwrap();
    let mut rng = 0x7777_8888_9999_aaaau64;
    let mut ts = 1_700_000_000_000i64;
    let total_points = CAPACITY * capacities;
    let mut mode = 0u64;
    let mut peak_bytes = 0u64;

    for i in 0..total_points {
        if i % SEG_POINTS == 0 {
            mode = splitmix64(&mut rng) % 4;
        }
        ts += 10;
        let pt = match mode {
            0 => WatchPoint::marker(ts, WatchState::Gap),
            1 => WatchPoint {
                ts,
                memory: Some(64 * 1024 * 1024),
                threads: Some(12),
                handles: Some(300),
                ..WatchPoint::marker(ts, WatchState::Recording)
            },
            2 => {
                let r = splitmix64(&mut rng);
                WatchPoint {
                    ts,
                    memory: Some((40_000 + (r % 500)) * 4096),
                    commit: Some((50_000 + ((r >> 12) % 500)) * 4096),
                    cpu: Some(((r >> 24) % 40_000) as f32 / 1_000.0),
                    io_read: Some((r >> 32) % 4_000_000),
                    threads: Some(16 + (r as u32 % 8)),
                    ..WatchPoint::marker(ts, WatchState::Recording)
                }
            }
            _ => {
                let r = splitmix64(&mut rng);
                high_entropy_point(ts, r, i % 2 == 0)
            }
        };
        let pid = if mode == 3 { (i % 32) as u32 + 1 } else { 42 };
        store.push(pid, 500, &pt).unwrap();
        peak_bytes = peak_bytes.max(store.file_end);
    }
    assert_eq!(store.entries.len(), CAPACITY);
    assert!(
        peak_bytes <= 18 << 20,
        "{capacities}x capacity random-size peak arena file_end {peak_bytes} exceeded 18 MiB bound"
    );
    let final_end = store.file_end;
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert_eq!(reopened.entries.len(), CAPACITY);
    assert!(!reopened.damaged);
    assert!(reopened.file_end <= final_end);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// Sparse observations (where one 128-point segment spans multiple days) compact expired prefixes
// on disk once they exceed `EXPIRY_COMPACT_GRACE_MS` (1 hour) and scrub expired stale WAL copies
// during active pruning as well as background maintenance.
#[test]
fn sparse_front_segment_and_stale_wal_slots_never_linger_past_expiry_bound() {
    let dir = path("sparse-expiry");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let p = dir.join(FILE_NAME);

    let day_ms: i64 = 24 * 60 * 60 * 1000;
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let wal_start = store.wal_start as usize;

    // Record 32 points per day across 4 days (Days 0..=3) -> 128 points seal into 1 segment
    // spanning >3 days (`first_ts = t0`, `last_ts = t0 + 3*day_ms + 155_000`), leaving 127 sealed
    // WAL copies in slots 0..127.
    for i in 0..SEG_POINTS {
        let day = (i / 32) as i64;
        let within_day = (i % 32) as i64 * 5_000;
        store
            .push(
                42,
                100,
                &point(t0 + day * day_ms + within_day, 10_000 + i as u64),
            )
            .unwrap();
    }
    let orig_seg0_loc = store.seg_locs[0].unwrap();
    // Wait for background sync so sealed WAL slots 0..127 transition to `FreeStale`.
    store.sync_and_reclaim_for_test();

    // 1. At `t0 + RETENTION_MS + 30 min` (within 1h grace):
    //    - Day 0's 32 points expire in memory (`head_skip == 32`).
    //    - Day 0's 32 stale WAL copies (`slots 0..32`, `ts < cutoff`) are zeroed on disk immediately.
    //    - Segment 0 on disk is not compacted yet because `cutoff - first_ts == 30 min < 1 hour`.
    let now_30m = t0 + RETENTION_MS + 30 * 60 * 1000;
    store.prune(now_30m).unwrap();
    assert_eq!(store.entries.len(), SEG_POINTS - 32);
    assert_eq!(store.seg_locs[0].unwrap().offset, orig_seg0_loc.offset);
    let raw_30m = std::fs::read(&p).unwrap();
    for slot in 0..32usize {
        let off = wal_start + slot * WAL_SLOT_BYTES;
        assert!(
            raw_30m[off..off + WAL_SLOT_BYTES].iter().all(|&b| b == 0),
            "expired stale WAL slot {slot} must be zeroed during active pruning"
        );
    }

    // 2. At `t0 + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1` (1 hour + 1 ms past Day 0 expiry,
    //    even though no new points expired since `now_30m`):
    //    `prune` must copy-on-write compact Segment 0 to a fresh Arena slot and zero `orig_seg0_loc`.
    let now_61m = t0 + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1;
    let cutoff_61m = now_61m - RETENTION_MS;
    store.prune(now_61m).unwrap();
    assert_eq!(store.entries.len(), SEG_POINTS - 32);
    assert_ne!(
        store.seg_locs[0].unwrap().offset,
        orig_seg0_loc.offset,
        "sparse front segment must relocate to a new slot before zeroing the old slot"
    );
    assert!(store.entries.sealed_segments()[0].first_ts >= cutoff_61m);
    // Let the background sync batch confirm and apply deferred reclamation before checking disk.
    store.sync_and_reclaim_for_test();

    // Verify on raw disk bytes: old segment slot is zeroed, and no point anywhere in WAL or Arena
    // has `ts < now_61m - RETENTION_MS - EXPIRY_COMPACT_GRACE_MS`.
    let raw_61m = std::fs::read(&p).unwrap();
    assert!(
        raw_61m[orig_seg0_loc.offset as usize
            ..(orig_seg0_loc.offset + u64::from(orig_seg0_loc.slot_bytes)) as usize]
            .iter()
            .all(|&b| b == 0),
        "old segment slot must be completely zeroed after front compaction"
    );
    let min_allowed_disk_ts = cutoff_61m - EXPIRY_COMPACT_GRACE_MS;
    for (slot_idx, slot_bytes) in raw_61m[wal_start..store.arena_start as usize]
        .as_chunks::<WAL_SLOT_BYTES>()
        .0
        .iter()
        .enumerate()
    {
        if !slot_bytes.iter().all(|&b| b == 0) {
            let dec = decode_wal_slot(slot_bytes).unwrap();
            assert!(
                dec.point.ts >= cutoff_61m,
                "WAL slot {slot_idx} retained expired ts {}",
                dec.point.ts
            );
        }
    }
    drop(store);

    // 3. Advance another `day_ms + EXPIRY_COMPACT_GRACE_MS + 1` while the store is closed, and run
    //    background maintenance (`Store::prune_saved_dir`): Day 1's prefix must also be compacted off disk.
    let now_day8 = t0 + day_ms + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1;
    Store::prune_saved_dir(&dir, now_day8).unwrap();
    let reopened = Store::open_dir(&dir, now_day8).unwrap().unwrap();
    assert_eq!(reopened.entries.len(), SEG_POINTS - 64);
    assert!(
        reopened.entries.sealed_segments()[0].first_ts >= now_day8 - RETENTION_MS,
        "background prune_saved_dir must also compact expired front-segment prefixes > {min_allowed_disk_ts}"
    );
    assert!(!reopened.damaged);
    drop(reopened);
    std::fs::remove_dir_all(&dir).unwrap();
}

// Reaching the Arena size ceiling writes the new segment first (so a write failure loses neither
// the old segment nor the WAL tail), then zeroes/evicts the oldest segment, marks `damaged = true`
// for the view, and keeps recording without error.
#[test]
fn near_limit_eviction_writes_new_segment_first_marks_damaged_and_keeps_recording() {
    let p = path("near-limit-eviction");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let test_cap_bytes: u64 = 192 * 1024;
    let mut store = Store::create(&p, meta()).unwrap();
    store.test_max_bytes = Some(test_cap_bytes);
    let soft_max = store.arena_soft_max();

    let mut rng = 0xCAFE_BABE_1234_5678u64;
    let mut ts = t0;
    let mut pushed = 0usize;

    // Fill segments until `file_end` is within one ~11 KB high-entropy segment of `soft_max`.
    loop {
        for _ in 0..(SEG_POINTS - 1) {
            let r = splitmix64(&mut rng);
            ts += 50;
            store
                .push(
                    42,
                    100,
                    &high_entropy_point(ts, r, pushed.is_multiple_of(2)),
                )
                .unwrap();
            pushed += 1;
        }
        // Estimate if sealing the 128th point will cross `soft_max`.
        if store.file_end + 11_500 > soft_max && !store.seg_locs.is_empty() {
            break;
        }
        let r = splitmix64(&mut rng);
        ts += 50;
        store
            .push(
                42,
                100,
                &high_entropy_point(ts, r, pushed.is_multiple_of(2)),
            )
            .unwrap();
        pushed += 1;
        store.sync_and_reclaim_for_test();
    }

    // Drive up to the exact seal that crosses `soft_max`.
    while store.file_end + 10_000 <= soft_max {
        let r = splitmix64(&mut rng);
        ts += 50;
        store
            .push(
                42,
                100,
                &high_entropy_point(ts, r, pushed.is_multiple_of(2)),
            )
            .unwrap();
        pushed += 1;
        if store.entries.active_tail_slice().is_empty() {
            store.sync_and_reclaim_for_test();
        }
        if store.entries.active_tail_slice().len() == SEG_POINTS - 1
            && store.file_end + 10_000 > soft_max
        {
            break;
        }
    }
    // Ensure tail is at `SEG_POINTS - 1` right before crossing `soft_max`.
    while store.entries.active_tail_slice().len() < SEG_POINTS - 1 {
        let r = splitmix64(&mut rng);
        ts += 50;
        store
            .push(
                42,
                100,
                &high_entropy_point(ts, r, pushed.is_multiple_of(2)),
            )
            .unwrap();
        pushed += 1;
    }
    store.sync_and_reclaim_for_test();
    assert!(!store.damaged);
    let seg0_loc = store.seg_locs[0].unwrap();
    let seg0_seq = store.entries.front_seq().unwrap();
    let count_before = store.entries.len();
    let disk_before = std::fs::read(&p).unwrap();
    let seg0_bytes_before = disk_before
        [seg0_loc.offset as usize..(seg0_loc.offset + u64::from(seg0_loc.slot_bytes)) as usize]
        .to_vec();

    // 1. Fail the new segment write when crossing `soft_max`: old segment 0 must remain intact.
    store.fail_write_countdown = Some(0);
    let r_fail = splitmix64(&mut rng);
    assert!(matches!(
        store.push(42, 100, &high_entropy_point(ts + 50, r_fail, true)),
        Err(WatchError::Storage)
    ));
    assert_eq!(store.entries.len(), count_before);
    assert_eq!(store.entries.front_seq(), Some(seg0_seq));
    let disk_after_fail = std::fs::read(&p).unwrap();
    assert_eq!(
        &disk_after_fail
            [seg0_loc.offset as usize..(seg0_loc.offset + u64::from(seg0_loc.slot_bytes)) as usize],
        seg0_bytes_before.as_slice(),
        "oldest segment must NOT be zeroed before new segment write succeeds"
    );

    // 2. Now allow writes and push 3 more full high-entropy segments past `soft_max`:
    //    observation keeps recording, `damaged` becomes `true`, and `file_end <= test_cap_bytes`.
    store.fail_write_countdown = None;
    for k in 0..(3 * SEG_POINTS) {
        let r = splitmix64(&mut rng);
        ts += 50;
        store
            .push(42, 100, &high_entropy_point(ts, r, k.is_multiple_of(2)))
            .unwrap();
        pushed += 1;
        if store.entries.active_tail_slice().is_empty() {
            store.sync_and_reclaim_for_test();
        }
    }
    store.sync_and_reclaim_for_test();
    assert!(
        store.damaged,
        "budget trim must set damaged = true so the view reports trimmed history"
    );
    assert!(
        store.file_end <= test_cap_bytes,
        "file_end {} exceeded test budget {}",
        store.file_end,
        test_cap_bytes
    );
    assert!(
        store.entries.front_seq().unwrap() > seg0_seq,
        "oldest segment should have been evicted after new segment commit"
    );
    let expected_len = store.entries.len();
    let expected_last_seq = pushed as u64;
    assert_eq!(store.entries.back().unwrap().seq, expected_last_seq);
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert_eq!(reopened.entries.len(), expected_len);
    assert_eq!(reopened.entries.back().unwrap().seq, expected_last_seq);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// Front-segment compaction (both during active `prune` and on `finish_open_v2` / `prune_saved_dir`)
// queues the superseded old segment slot behind the sync batch instead of zeroing it immediately,
// so power loss before `new_loc` hits disk never loses the surviving `< 7d` points in `old_loc`.
#[test]
fn compaction_defers_old_slot_zeroing_until_sync_batch_confirms() {
    let p = path("compaction-barrier");
    let _ = std::fs::remove_file(&p);
    let day_ms: i64 = 24 * 60 * 60 * 1000;
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();

    // Seal 128 points across Days 0..=3 (32 points/day).
    for i in 0..SEG_POINTS {
        let day = (i / 32) as i64;
        let within = (i % 32) as i64 * 5_000;
        store
            .push(
                42,
                100,
                &point(t0 + day * day_ms + within, 5_000 + i as u64),
            )
            .unwrap();
    }
    store.sync_and_reclaim_for_test();

    let orig_loc = store.seg_locs[0].unwrap();
    let orig_bytes = std::fs::read(&p).unwrap()
        [orig_loc.offset as usize..(orig_loc.offset + u64::from(orig_loc.slot_bytes)) as usize]
        .to_vec();

    // Pause background sync and trigger front-segment expiry compaction (`> 7d + 1h`).
    store.wal_sync.set_paused_for_test(true);
    let now_compact = t0 + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1;
    store.prune(now_compact).unwrap();
    let new_loc = store.seg_locs[0].unwrap();
    assert_ne!(new_loc.offset, orig_loc.offset);

    // 1. Before sync confirms, `orig_loc` must still hold its intact `WSEG` bytes on disk.
    let raw_unconfirmed = std::fs::read(&p).unwrap();
    assert_eq!(
        &raw_unconfirmed
            [orig_loc.offset as usize..(orig_loc.offset + u64::from(orig_loc.slot_bytes)) as usize],
        orig_bytes.as_slice(),
        "old compacted slot must NOT be zeroed before replacement segment sync batch confirms"
    );

    // 2. Simulate power loss where `new_loc` did not reach the platter: `orig_loc` recovers all 96 live points.
    let p_lost_new = path("compaction-powerloss-lost-new");
    let mut raw_lost_new = raw_unconfirmed.clone();
    raw_lost_new
        [new_loc.offset as usize..(new_loc.offset + u64::from(new_loc.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&p_lost_new, &raw_lost_new).unwrap();
    let recovered = Store::open(&p_lost_new, now_compact).unwrap();
    assert!(!recovered.damaged);
    assert_eq!(recovered.entries.len(), SEG_POINTS - 32);
    assert_eq!(recovered.entries.front().unwrap().seq, 33);
    drop(recovered);
    std::fs::remove_file(&p_lost_new).unwrap();

    // 3. Confirm sync batch and poll reclamation: `orig_loc` is now completely zeroed and recycled.
    store
        .wal_sync
        .complete_pending_for_test(&store.file)
        .unwrap();
    store.wal_sync.set_paused_for_test(false);
    store.poll_reclaim();
    let raw_confirmed = std::fs::read(&p).unwrap();
    assert!(
        raw_confirmed
            [orig_loc.offset as usize..(orig_loc.offset + u64::from(orig_loc.slot_bytes)) as usize]
            .iter()
            .all(|&b| b == 0),
        "old compacted slot must be zeroed once replacement sync batch confirms"
    );
    drop(store);
    std::fs::remove_file(&p).unwrap();
}

// `plan_arena_slot` respects `ceiling` (`soft_max`) on free spans, both commits and front
// compactions restore `64 KiB` projected headroom, and fragmented Arenas right at `hard_max`
// (where `hard_max - file_end < min_slot` and every individual `free_span < min_slot`) evict
// oldest segments and retry once rather than failing with `WatchError::Storage`.
#[test]
fn headroom_restored_above_soft_max_and_fragmented_hard_max_evicts_and_retries() {
    let p = path("fragmented-headroom");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let mut ts = t0;

    // 1. Pack 300 small uniform marker segments (~80 B each -> ~24 KiB Arena) while unbounded,
    //    then clamp `test_max_bytes = file_end + 512` so `hard_max - file_end < 11 KiB` and
    //    every individual segment/hole is < 512 B.
    for _seg_i in 0..300 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
            .map(|_| {
                ts += 100;
                (42, 100, WatchPoint::marker(ts, WatchState::Gap))
            })
            .collect();
        store.push_batch(&batch).unwrap();
    }
    assert_eq!(store.seg_locs.len(), 300);
    store.sync_and_reclaim_for_test();
    let small_slot_bytes = store.seg_locs[0].unwrap().slot_bytes;
    assert!(small_slot_bytes < 512);

    // Push a free span above `soft_max` to verify `plan_arena_slot` respects `ceiling`.
    let tight_hard_max = store.file_end + 512;
    store.test_max_bytes = Some(tight_hard_max);
    store
        .free_spans
        .push((store.file_end, tight_hard_max - store.file_end));

    // Verify `plan_arena_slot` never allocates from a free span sitting above `soft_max`.
    let soft_max = store.arena_soft_max();
    assert!(store.plan_arena_slot(64, soft_max).is_none());
    store.free_spans.pop();

    // Push a large ~11 KiB high-entropy 128-point segment when `hard_max - file_end == 512 B < 11 KiB`
    // and no single `free_span` can hold 11 KiB: the allocator must evict multiple small oldest
    // segments until coalesced space >= 11 KiB, retry `hard_max` once, succeed without error, and
    // set `damaged = true`.
    let mut rng = 0x1357_9BDF_2468_ACE0u64;
    let big_batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
        .map(|k| {
            let r = splitmix64(&mut rng);
            ts += 100;
            (42, 100, high_entropy_point(ts, r, k % 2 == 0))
        })
        .collect();
    store
        .push_batch(&big_batch)
        .expect("hard_max allocation failure under fragmentation must evict and retry, not fail");
    assert!(store.damaged);
    assert!(store.file_end <= tight_hard_max);
    let last_seq = store.entries.back().unwrap().seq;

    // 2. Also verify `has_projected_arena_headroom()` is maintained when `hard_max` has room for
    //    `64 KiB` headroom on at least one side of a live segment (`>= 3 * 64 KiB = 192 KiB`) and
    //    commits cross `soft_max`.
    let normal_budget = store.arena_start + 192 * 1024;
    store.test_max_bytes = Some(normal_budget);
    for _ in 0..16 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
            .map(|k| {
                let r = splitmix64(&mut rng);
                ts += 100;
                (42, 100, high_entropy_point(ts, r, k % 2 == 1))
            })
            .collect();
        store.push_batch(&batch).unwrap();
        assert!(
            store.has_projected_arena_headroom(),
            "every commit must restore 64 KiB projected headroom"
        );
        assert!(store.file_end <= normal_budget);
    }
    let final_last_seq = store.entries.back().unwrap().seq;
    assert!(final_last_seq > last_seq);
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert_eq!(reopened.entries.back().unwrap().seq, final_last_seq);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}
