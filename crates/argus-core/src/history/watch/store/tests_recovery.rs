//! Crash recovery, corruption handling, torn writes, sequence-gap reporting, and WAL/seal I/O
//! failure rollback tests for `Store`.

use super::super::v2::{decode_wal_slot, encode_wal_slot};
use super::tests::{meta, path, point};
use super::*;

#[test]
fn expiry_erases_values_and_torn_record_does_not_become_a_measurement() {
    let path = path("expiry-torn-wal");
    let _ = std::fs::remove_file(&path);
    let start = super::super::now_ms();
    let mut store = Store::create(&path, meta()).unwrap();
    let wal_start = store.wal_start as usize;
    store.push(17, 100, &point(start, 12345)).unwrap();
    let first_len = WAL_SLOT_BYTES;
    // Keep a second non-expired record in slot 1 while slot 0 expires and gets zeroed.
    store
        .push(17, 100, &point(start + RETENTION_MS, 23456))
        .unwrap();
    let second_end = 2 * WAL_SLOT_BYTES;
    store
        .push(17, 100, &point(start + RETENTION_MS + 1, 34567))
        .unwrap();
    assert_eq!(store.entries.len(), 2);
    let mut raw = std::fs::read(&path).unwrap();
    assert!(
        raw[wal_start..wal_start + first_len]
            .iter()
            .all(|b| *b == 0)
    );
    drop(store);
    // Corrupt both surviving WAL records: neither may become a measurement.
    raw[wal_start + first_len + 16] ^= 1;
    raw[wal_start + second_end + 16] ^= 1;
    std::fs::write(&path, raw).unwrap();
    let store = Store::open(&path, start + RETENTION_MS + 1).unwrap();
    assert!(store.entries.is_empty());
    assert!(store.damaged);
    drop(store);
    std::fs::remove_file(path).unwrap();
}

// Seal I/O failure, WAL I/O failure, and eviction I/O failure never panic, never duplicate
// sequence numbers, never leak slots, and never misalign `seg_locs` with `sealed`.
#[test]
fn io_errors_during_seal_wal_and_eviction_keep_memory_and_disk_consistent() {
    let p = path("io-error-consistency");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let arena_start = store.arena_start;

    // 1. Fill WAL tail to 127 entries, then fail the 128th point's `WSEG` arena write.
    for i in 0..(SEG_POINTS - 1) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    assert_eq!(store.entries.len(), SEG_POINTS - 1);
    store.fail_write_countdown = Some(0);
    assert!(matches!(
        store.push(
            42,
            100,
            &point(t0 + ((SEG_POINTS - 1) as i64) * 5_000, 9_999)
        ),
        Err(WatchError::Storage)
    ));
    // Tail must remain at 127 (not 128), `next` at 128, and no arena slot leaked.
    assert_eq!(store.entries.len(), SEG_POINTS - 1);
    assert_eq!(store.entries.active_tail_slice().len(), SEG_POINTS - 1);
    assert_eq!(store.next, SEG_POINTS as u64);
    assert_eq!(store.seg_locs.len(), 0);
    assert_eq!(store.file_end, arena_start);

    // User clicks Stop after `Interrupted`: pushing Stopped marker seals 127 + 1 = 128 cleanly
    // without panicking in `WatchSegment::encode_into` or reusing sequence 127.
    store.fail_write_countdown = None;
    let stop_ts = t0 + (SEG_POINTS as i64) * 5_000;
    store
        .push(42, 100, &WatchPoint::marker(stop_ts, WatchState::Stopped))
        .unwrap();
    assert_eq!(store.entries.len(), SEG_POINTS);
    assert_eq!(store.entries.active_tail_slice().len(), 0);
    assert_eq!(store.seg_locs.len(), 1);
    assert_eq!(store.entries.back().unwrap().seq, SEG_POINTS as u64);
    assert_eq!(
        store.entries.back().unwrap().point.state,
        WatchState::Stopped
    );

    // 2. Fail a WAL write on point 129: memory and `next` remain untouched.
    store.fail_write_countdown = Some(0);
    assert!(matches!(
        store.push(42, 100, &point(stop_ts + 5_000, 129)),
        Err(WatchError::Storage)
    ));
    assert_eq!(store.entries.len(), SEG_POINTS);
    assert_eq!(store.next, SEG_POINTS as u64 + 1);
    store.fail_write_countdown = None;

    // 3. Fail `prune` segment eviction: `seg_locs` and `sealed` stay aligned (1 == 1).
    store.fail_write_countdown = Some(0);
    assert!(matches!(
        store.prune(stop_ts + RETENTION_MS + 10_000),
        Err(WatchError::Storage)
    ));
    assert_eq!(
        store.seg_locs.len(),
        store.entries.sealed_segments().len(),
        "seg_locs desynchronized from sealed segments on prune failure"
    );
    assert_eq!(store.seg_locs.len(), 1);
    store.fail_write_countdown = None;
    store.prune(stop_ts + RETENTION_MS + 10_000).unwrap();
    assert_eq!(store.seg_locs.len(), 0);
    assert_eq!(store.entries.len(), 0);
    drop(store);
    std::fs::remove_file(&p).unwrap();

    // 4. Fail post-commit `CAPACITY` eviction right after new `WSEG` seal succeeds.
    let p2 = path("cap-evict-fail");
    let _ = std::fs::remove_file(&p2);
    let mut store = Store::create(&p2, meta()).unwrap();
    let mut ts = t0;
    for i in 0..(CAPACITY + SEG_POINTS - 1) {
        ts += 10;
        store.push(42, 100, &point(ts, i as u64)).unwrap();
    }
    assert_eq!(store.entries.len(), CAPACITY);
    assert_eq!(store.entries.active_tail_slice().len(), SEG_POINTS - 1);
    store.sync_and_reclaim_for_test();
    // Write #0 (new WSEG seal) succeeds; post-commit zeroing failure logs a warning and continues without interrupting.
    store.fail_write_countdown = Some(1);
    ts += 10;
    store.push(42, 100, &point(ts, 777_777)).unwrap();
    store.sync_and_reclaim_for_test();
    assert_eq!(
        store.seg_locs.len(),
        store.entries.sealed_segments().len(),
        "seg_locs desynchronized on post-commit eviction failure"
    );
    assert_eq!(store.entries.len(), CAPACITY);
    store.fail_write_countdown = None;
    // Subsequent segment seals and evictions must never overlap or corrupt live segments.
    for i in 0..(2 * SEG_POINTS) {
        ts += 10;
        store.push(42, 100, &point(ts, 800_000 + i as u64)).unwrap();
    }
    assert_eq!(store.entries.len(), CAPACITY);
    assert_eq!(store.seg_locs.len(), store.entries.sealed_segments().len());
    drop(store);

    let reopened = Store::open(&p2, ts).unwrap();
    assert_eq!(reopened.entries.len(), CAPACITY);
    assert_eq!(
        reopened.entries.back().unwrap().point.memory,
        800_000 + (2 * SEG_POINTS - 1) as u64
    );
    drop(reopened);
    std::fs::remove_file(&p2).unwrap();
}

// Torn segment write, crash with unzeroed sealed WAL records, and half-written WAL slot lose at
// most the last uncommitted point and never falsely report damage for stale WAL slots.
#[test]
fn torn_segment_torn_wal_and_unzeroed_sealed_wal_preserve_committed_points() {
    let p = path("torn-durability");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let wal_start = store.wal_start as usize;

    // 1. Push 128 points (seals WSEG #1, leaving 1..=127 untouched in WAL slots 0..127).
    for i in 0..SEG_POINTS {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    drop(store);
    let raw_after_seal = std::fs::read(&p).unwrap();
    assert!(
        raw_after_seal[wal_start..wal_start + WAL_SLOT_BYTES]
            .iter()
            .any(|&b| b != 0),
        "WAL must not rely on zeroing to invalidate sealed records"
    );
    // Reopening with residual sealed WAL records must recover all 128 points with `damaged == false`.
    let mut store = Store::open(&p, t0 + (SEG_POINTS as i64) * 5_000).unwrap();
    assert_eq!(store.entries.len(), SEG_POINTS);
    assert!(!store.damaged);

    // 2. Push 127 more points into WAL (129..=255), then push 256 (sealing WSEG #2),
    //    and simulate a torn write in the middle of WSEG #2 on disk.
    for i in SEG_POINTS..(2 * SEG_POINTS) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    let seg2_loc = store.seg_locs[1].unwrap();
    drop(store);
    let mut torn_seg_bytes = std::fs::read(&p).unwrap();
    let tear_at = seg2_loc.offset as usize + (seg2_loc.slot_bytes as usize) / 2;
    torn_seg_bytes.truncate(tear_at);
    std::fs::write(&p, &torn_seg_bytes).unwrap();

    // Recovery must preserve 1..=128 (from WSEG #1) and 129..=255 (still intact in WAL),
    // losing only point 256 (the torn segment seal write).
    let recovered = Store::open(&p, t0 + (2 * SEG_POINTS as i64) * 5_000).unwrap();
    assert!(recovered.damaged);
    assert_eq!(recovered.entries.len(), 2 * SEG_POINTS - 1);
    assert_eq!(recovered.entries.front().unwrap().seq, 1);
    assert_eq!(
        recovered.entries.back().unwrap().seq,
        (2 * SEG_POINTS - 1) as u64
    );
    drop(recovered);

    // Next reopen is clean (`damaged == false`) and can seal point 256 + append 257..=260.
    let mut store = Store::open(&p, t0 + (2 * SEG_POINTS as i64) * 5_000).unwrap();
    assert!(!store.damaged);
    for i in (2 * SEG_POINTS - 1)..(2 * SEG_POINTS + 4) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    store.sync_and_reclaim_for_test();
    let next_free_slot = store.try_pick_free_wal_slot().unwrap() as usize;
    drop(store);

    // 3. Simulate a half-written WAL record in `next_free_slot` (tearing point 261 mid-slot).
    let mut raw_wal_tear = std::fs::read(&p).unwrap();
    let fake_entry = Entry {
        seq: (2 * SEG_POINTS + 5) as u64,
        pid: 42,
        created: 100,
        point: CompactPoint::from_watch_point(&point(
            t0 + ((2 * SEG_POINTS + 5) as i64) * 5_000,
            999_999,
        )),
    };
    let encoded_slot = encode_wal_slot(&fake_entry);
    let slot_off = wal_start + next_free_slot * WAL_SLOT_BYTES;
    raw_wal_tear[slot_off..slot_off + WAL_SLOT_BYTES / 2]
        .copy_from_slice(&encoded_slot[..WAL_SLOT_BYTES / 2]);
    std::fs::write(&p, &raw_wal_tear).unwrap();

    let recovered2 = Store::open(&p, t0 + ((2 * SEG_POINTS + 5) as i64) * 5_000).unwrap();
    assert!(recovered2.damaged);
    assert_eq!(recovered2.entries.len(), 2 * SEG_POINTS + 4);
    assert_eq!(
        recovered2.entries.back().unwrap().seq,
        (2 * SEG_POINTS + 4) as u64
    );
    drop(recovered2);

    let clean_reopen = Store::open(&p, t0 + ((2 * SEG_POINTS + 5) as i64) * 5_000).unwrap();
    assert!(!clean_reopen.damaged);
    assert_eq!(clean_reopen.entries.len(), 2 * SEG_POINTS + 4);
    drop(clean_reopen);
    std::fs::remove_file(&p).unwrap();
}

// Corrupting `slot_bytes` inside a damaged `WSEG` frame must not skip or zero following valid
// segments; recovery scans 8-byte aligned positions for a valid CRC-verified `WSEG`.
#[test]
fn corrupt_segment_slot_bytes_does_not_skip_or_zero_following_valid_segments() {
    let p = path("corrupt-slot-bytes");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    for i in 0..(3 * SEG_POINTS) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
        if (i + 1) % SEG_POINTS == 0 {
            store.sync_and_reclaim_for_test();
        }
    }
    let s0 = store.seg_locs[0].unwrap();
    let total_arena = (store.file_end - store.arena_start) as u16;
    drop(store);

    let mut raw = std::fs::read(&p).unwrap();
    let off0 = s0.offset as usize;
    // Forged 8-byte-aligned `slot_bytes` spanning across all 3 segments.
    let bogus_slot_bytes = total_arena & !7;
    raw[off0 + 4..off0 + 6].copy_from_slice(&bogus_slot_bytes.to_le_bytes());
    // Inject a decoy `"WSEG"` magic at an 8-byte aligned offset inside segment 0's payload.
    let decoy = off0 + 24;
    raw[decoy..decoy + 4].copy_from_slice(SEG_MAGIC);
    std::fs::write(&p, &raw).unwrap();

    let recovered = Store::open(&p, t0 + (3 * SEG_POINTS as i64) * 5_000).unwrap();
    assert!(recovered.damaged);
    // Segments 1 and 2 (`129..=384`, 256 points) survive intact, plus the 2 un-overwritten WAL
    // slots from Segment 0 (`126, 127`) that were not covered by Segments 1 or 2 = 258 points.
    assert_eq!(
        recovered.entries.len(),
        2 * SEG_POINTS + 2,
        "segments 1 and 2 (plus 2 uncovered WAL slots from segment 0) must survive corrupt slot_bytes"
    );
    assert_eq!(recovered.entries.front().unwrap().seq, 126);
    assert_eq!(
        recovered.entries.back().unwrap().seq,
        (3 * SEG_POINTS) as u64
    );
    drop(recovered);

    // The discovered gap `127 -> 129` is acknowledged on that first open, so subsequent
    // reopens report `damaged == false` while keeping all 258 surviving points intact.
    let clean = Store::open(&p, t0 + (3 * SEG_POINTS as i64) * 5_000).unwrap();
    assert!(!clean.damaged);
    assert_eq!(clean.entries.len(), 2 * SEG_POINTS + 2);
    drop(clean);
    std::fs::remove_file(&p).unwrap();
}

// When the latest sealed segment S is lost or corrupt after additional WAL points were written,
// reopening can recover >= 128 valid WAL points; `finish_open_v2` seals full 128-point chunks
// immediately so the next `push` never panics in `seal_tail_with_entry`.
#[test]
fn reopening_128_or_more_unsealed_wal_records_seals_overflow_and_never_panics() {
    let p = path("wal-overflow-reopen");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_paused_for_test(true);

    // 1. Exact 128-WAL-record scenario: 127 points in WAL + point 128 sealed into S, then point
    //    129 written to WAL, then S is lost/corrupted on disk -> 128 valid WAL points (1..=127 and 129).
    for i in 0..(SEG_POINTS + 1) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    let seg_s_loc = store.seg_locs[0].unwrap();
    drop(store);

    let mut raw = std::fs::read(&p).unwrap();
    // Corrupt S's CRC so S is discarded on reopen, leaving 128 valid WAL records.
    raw[seg_s_loc.offset as usize + 8] ^= 0xFF;
    std::fs::write(&p, &raw).unwrap();

    let mut reopened = Store::open(&p, t0 + (SEG_POINTS as i64 + 2) * 5_000).unwrap();
    assert!(reopened.damaged);
    assert_eq!(reopened.entries.len(), SEG_POINTS);
    assert_eq!(reopened.entries.sealed_segments().len(), 1);
    assert_eq!(reopened.entries.active_tail_slice().len(), 0);
    // Next push (and another full 128-point segment seal) must succeed without out-of-bounds panic.
    for k in 0..(SEG_POINTS + 5) {
        let ts = t0 + ((SEG_POINTS + 2 + k) as i64) * 5_000;
        reopened
            .push(42, 100, &point(ts, 10_000 + k as u64))
            .unwrap();
    }
    assert_eq!(reopened.entries.len(), 2 * SEG_POINTS + 5);
    drop(reopened);

    // 2. Also test > 128 valid WAL records (201 WAL records when 2 segments were lost before flush).
    let _ = std::fs::remove_file(&p);
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_paused_for_test(true);
    for i in 0..202 {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    let s0_off = store.seg_locs[0].unwrap().offset as usize;
    drop(store);
    let mut raw2 = std::fs::read(&p).unwrap();
    raw2.truncate(s0_off);
    std::fs::write(&p, &raw2).unwrap();

    // 201 valid WAL records (1..=127 and 129..=202) -> 1 sealed segment (128) + 73 tail records.
    let mut reopened2 = Store::open(&p, t0 + 210 * 5_000).unwrap();
    assert_eq!(reopened2.entries.len(), 201);
    assert_eq!(reopened2.entries.sealed_segments().len(), 1);
    assert_eq!(reopened2.entries.active_tail_slice().len(), 73);
    reopened2
        .push(42, 100, &point(t0 + 211 * 5_000, 999_999))
        .unwrap();
    assert_eq!(reopened2.entries.len(), 202);
    drop(reopened2);
    std::fs::remove_file(&p).unwrap();
}

// WAL superseded detection checks whether `seq` falls inside `[first_seq, last_seq]` of an
// intact `WSEG` segment rather than `seq <= max_seg_seq`: if segment K+1 lands on disk before
// segment K during power loss, segment K's un-overwritten WAL copies are recovered in order.
#[test]
fn interval_coverage_recovers_wal_when_later_segment_lands_before_earlier_segment() {
    let p = path("interval-coverage");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_paused_for_test(true);

    // Segment K-1: `seq 1..=128` (pushed via `push_batch` of 128 so WAL stays completely clean).
    let mut ts = t0;
    let seg_km1: Vec<(u32, i64, WatchPoint)> = (1..=SEG_POINTS as u64)
        .map(|s| {
            ts += 1_000;
            (42, 100, point(ts, s * 10))
        })
        .collect();
    store.push_batch(&seg_km1).unwrap();
    assert_eq!(store.seg_locs.len(), 1);

    // Segment K: push `127` points (`seq 129..=255`) into WAL Bank A, then point `256` seals Segment K.
    for s in (SEG_POINTS as u64 + 1)..=(2 * SEG_POINTS as u64) {
        ts += 1_000;
        store.push(42, 100, &point(ts, s * 10)).unwrap();
    }
    assert_eq!(store.seg_locs.len(), 2);
    let seg_k_loc = store.seg_locs[1].unwrap();

    // Segment K+1: push `128` points (`seq 257..=384`) sealing Segment K+1 + `2` tail points (`385..=386`,
    // filling the remaining 2 free slots of the 256-slot WAL while sync is paused).
    for s in (2 * SEG_POINTS as u64 + 1)..=(3 * SEG_POINTS as u64 + 2) {
        ts += 1_000;
        store.push(42, 100, &point(ts, s * 10)).unwrap();
    }
    assert_eq!(store.seg_locs.len(), 3);
    store.flush().unwrap();

    // Simulate power-loss reordering: K-1 (`1..=128`), K+1 (`257..=384`), and WAL landed on disk,
    // while K (`129..=256`) never reached the platter (zeroed out on disk).
    let mut raw = std::fs::read(&p).unwrap();
    drop(store);
    raw[seg_k_loc.offset as usize..(seg_k_loc.offset + u64::from(seg_k_loc.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&p, &raw).unwrap();

    // Both `read_only` and `Store::open` must recover `1..=128`, `129..=255` (127 WAL points of K),
    // `257..=384` (K+1), and `385..=386` (2 tail points) = 385 points in strictly sorted order,
    // and `Store::open` must report `damaged == true` because point `256` was lost with K.
    let ro_ring = Store::read_only(&p, ts).unwrap();
    assert_eq!(ro_ring.len(), 3 * SEG_POINTS + 2 - 1);
    let ro_seqs: Vec<u64> = ro_ring.iter().map(|e| e.seq).collect();
    let expected_seqs: Vec<u64> = (1..=(3 * SEG_POINTS as u64 + 2))
        .filter(|&s| s != (2 * SEG_POINTS as u64))
        .collect();
    assert_eq!(ro_seqs, expected_seqs);

    let reopened = Store::open(&p, ts).unwrap();
    assert!(
        reopened.damaged,
        "missing point 256 between recovered WAL 129..=255 and K+1 257..=384 must mark damaged"
    );
    let open_seqs: Vec<u64> = reopened.entries.iter().map(|e| e.seq).collect();
    assert_eq!(open_seqs, expected_seqs);
    drop(reopened);

    // The gap `255 -> 257` is reported once on `reopened` and acknowledged in the
    // ping-pong header watermark, so `reopened2` opens cleanly with `damaged == false`.
    let reopened2 = Store::open(&p, ts).unwrap();
    assert!(!reopened2.damaged);
    assert_eq!(reopened2.entries.len(), expected_seqs.len());
    drop(reopened2);
    std::fs::remove_file(&p).unwrap();
}

// Direct-written `push_batch` segments have no WAL copies; if a middle segment is lost on power
// loss, `parse_v2` marks `damaged = true` due to `prev.last_seq + 1 != next.first_seq`, whereas
// front capacity eviction, front 7-day eviction, and front 1-hour expiry compaction never trigger
// false-positive `damaged`.
#[test]
fn lost_direct_written_batch_segment_marks_damaged_while_front_eviction_and_compaction_do_not() {
    // 1. Interior lost `push_batch` segment (`[1..=128]`, `[257..=384]` with `[129..=256]` missing) -> `damaged == true`.
    let p = path("direct-batch-gap");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let mut ts = t0;
    for seg_idx in 0..3u64 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS as u64)
            .map(|k| {
                ts += 1_000;
                (42, 100, point(ts, seg_idx * 1_000 + k + 1))
            })
            .collect();
        store.push_batch(&batch).unwrap();
    }
    store.sync_and_reclaim_for_test();
    let middle_loc = store.seg_locs[1].unwrap();
    drop(store);

    let mut raw = std::fs::read(&p).unwrap();
    raw[middle_loc.offset as usize
        ..(middle_loc.offset + u64::from(middle_loc.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&p, &raw).unwrap();

    let reopened_gap = Store::open(&p, ts).unwrap();
    assert_eq!(reopened_gap.entries.len(), 2 * SEG_POINTS);
    assert!(
        reopened_gap.damaged,
        "interior sequence gap 128 -> 257 between direct-written segments must mark damaged = true"
    );
    drop(reopened_gap);
    std::fs::remove_file(&p).unwrap();

    // 2. Front 7-day whole-segment eviction + front 1h expiry compaction -> `damaged == false`.
    let p2 = path("front-prune-compact-clean");
    let _ = std::fs::remove_file(&p2);
    let day_ms: i64 = 24 * 60 * 60 * 1000;
    let mut store2 = Store::create(&p2, meta()).unwrap();
    // Segment 0: Day 0 (`seq 1..=128`, wholly expires at Day 8).
    let seg0_batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
        .map(|k| (42, 100, point(t0 + (k as i64) * 1_000, k as u64 + 1)))
        .collect();
    store2.push_batch(&seg0_batch).unwrap();
    // Segment 1: 64 points on Day 2 (`t0 + 2*day_ms..`) + 64 points on Day 5 (`t0 + 5*day_ms..`).
    let seg1_batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
        .map(|k| {
            let base = if k < 64 {
                t0 + 2 * day_ms + (k as i64) * 1_000
            } else {
                t0 + 5 * day_ms + (k as i64) * 1_000
            };
            (42, 100, point(base, 1_000 + k as u64))
        })
        .collect();
    store2.push_batch(&seg1_batch).unwrap();
    // Segment 2: Day 6 (`seq 257..=384`).
    let seg2_batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
        .map(|k| {
            (
                42,
                100,
                point(t0 + 6 * day_ms + (k as i64) * 1_000, 2_000 + k as u64),
            )
        })
        .collect();
    store2.push_batch(&seg2_batch).unwrap();
    store2.sync_and_reclaim_for_test();

    // Expire Segment 0 completely (`first_seq` advances to `129`): reopen must have `damaged == false`.
    let now_after_seg0 = t0 + day_ms + RETENTION_MS;
    store2.prune(now_after_seg0).unwrap();
    store2.sync_and_reclaim_for_test();
    drop(store2);

    let mut reopened_7d = Store::open(&p2, now_after_seg0).unwrap();
    assert_eq!(reopened_7d.entries.front_seq(), Some(129));
    assert!(
        !reopened_7d.damaged,
        "front 7-day eviction must not mark damaged"
    );

    // Compact expired 64-point prefix of Segment 1 (`first_seq` advances to `193`): reopen must have `damaged == false`.
    let now_after_half_seg1 =
        t0 + 2 * day_ms + 100_000 + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1;
    reopened_7d.prune(now_after_half_seg1).unwrap();
    reopened_7d.sync_and_reclaim_for_test();
    drop(reopened_7d);

    let reopened_compact = Store::open(&p2, now_after_half_seg1).unwrap();
    assert_eq!(reopened_compact.entries.front_seq(), Some(193));
    assert_eq!(reopened_compact.entries.len(), 64 + SEG_POINTS);
    assert!(
        !reopened_compact.damaged,
        "front expiry compaction must not mark damaged"
    );
    drop(reopened_compact);
    std::fs::remove_file(&p2).unwrap();
}

// WAL write failure mid-batch (both on the scattered slot-by-slot path and on a partial contiguous
// `write_all`) rolls back and zeroes orphan slots (or quarantines them as `WalSlotState::Quarantined`
// if zeroing also fails), keeping `wal_slots.len()` equal to `active_tail_slice().len()` and never
// leaving duplicate sequence numbers on disk.
#[test]
fn failed_wal_writes_rollback_or_quarantine_orphan_slots_without_duplicate_sequences() {
    let p = path("orphan-wal-rollback");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_paused_for_test(true);
    let wal_start = store.wal_start as usize;
    let arena_start = store.arena_start as usize;

    // 1. Contiguous `write_all` partial write: writes 1 full WAL slot + 61 torn bytes (`183 B`)
    //    out of a 4-point batch and returns `Err(WatchError::Storage)`.
    let batch4: Vec<(u32, i64, WatchPoint)> = (0..4)
        .map(|k| (42, 100, point(t0 + (k + 1) * 1_000, (k + 1) as u64 * 100)))
        .collect();
    store.partial_wal_write_bytes = Some(WAL_SLOT_BYTES + 61);
    assert!(matches!(
        store.push_batch(&batch4),
        Err(WatchError::Storage)
    ));
    assert_eq!(store.entries.len(), 0);
    assert_eq!(store.wal_slots.len(), 0);
    assert_eq!(store.next, 1);
    let raw_after_partial = std::fs::read(&p).unwrap();
    assert!(
        raw_after_partial[wal_start..arena_start]
            .iter()
            .all(|&b| b == 0),
        "partial contiguous WAL write must zero all touched slots on rollback"
    );

    // 2. Scattered WAL write failure after `j = 2` slots (`fail_write_once_at = Some(2)`):
    //    Force non-contiguous free WAL slots by temporarily marking every odd slot `PendingSync`
    //    so only single isolated free slots `[0, 2, 4, 6, ...]` exist (`find_contiguous_free_wal_run(4)` -> `None`).
    for idx in (1..WAL_SLOTS).step_by(2) {
        store.wal_state[idx] = WalSlotState::PendingSync {
            seal_epoch: 99,
            seq: 900_000 + idx as u64,
            ts: t0,
        };
    }
    store.wal_hand = 0;
    // Slots 0 and 2 succeed (`j = 2`), slot 4 fails once, and rollback zeroing of slots 2 and 0 succeeds.
    store.fail_write_once_at = Some(2);
    assert!(matches!(
        store.push_batch(&batch4),
        Err(WatchError::Storage)
    ));
    assert_eq!(
        store.wal_slots.len(),
        store.entries.active_tail_slice().len(),
        "scattered WAL failure must not leave orphan slots in wal_slots"
    );
    assert_eq!(store.entries.len(), 0);
    assert_eq!(store.next, 1);
    assert_eq!(store.wal_state[0], WalSlotState::FreeClean);
    assert_eq!(store.wal_state[2], WalSlotState::FreeClean);
    let raw_after_scattered = std::fs::read(&p).unwrap();
    assert!(
        raw_after_scattered[wal_start..arena_start]
            .iter()
            .all(|&b| b == 0),
        "orphan slots 0 and 2 must be zeroed on disk before returning Err"
    );

    // Retry the exact same 4-point batch (`seq 1..=4`): must succeed cleanly, write each `seq`
    // strictly once on disk, and reopen after simulated crash with `damaged == false`.
    let retry_batch4: Vec<(u32, i64, WatchPoint)> = (0..4)
        .map(|k| (42, 100, point(t0 + (k + 1) * 1_000, (k + 1) as u64 * 777)))
        .collect();
    store.push_batch(&retry_batch4).unwrap();
    assert_eq!(store.entries.len(), 4);
    assert_eq!(store.wal_slots.len(), 4);

    let raw_committed = std::fs::read(&p).unwrap();
    let mut disk_wal_seqs = Vec::new();
    for slot_bytes in raw_committed[wal_start..arena_start]
        .as_chunks::<WAL_SLOT_BYTES>()
        .0
    {
        if !slot_bytes.iter().all(|&b| b == 0) {
            let entry = decode_wal_slot(slot_bytes).expect("every non-zero WAL slot must be valid");
            disk_wal_seqs.push((entry.seq, entry.point.memory));
        }
    }
    disk_wal_seqs.sort_unstable();
    assert_eq!(
        disk_wal_seqs,
        vec![(1, 777), (2, 1554), (3, 2331), (4, 3108)],
        "no duplicate sequence numbers may exist in WAL after failed write + retry"
    );

    let p_crash = path("orphan-wal-crash-reopen");
    std::fs::write(&p_crash, &raw_committed).unwrap();
    let reopened = Store::open(&p_crash, t0 + 10_000).unwrap();
    assert!(!reopened.damaged);
    assert_eq!(reopened.entries.len(), 4);
    for (idx, e) in reopened.entries.iter().enumerate() {
        assert_eq!(e.seq, idx as u64 + 1);
        assert_eq!(e.point.memory, (idx as u64 + 1) * 777);
    }
    drop(reopened);
    std::fs::remove_file(&p_crash).unwrap();

    // 3. Double fault: scattered WAL write fails after `j = 2` slots and rollback zeroing also fails
    //    (`fail_write_countdown = Some(2)`): orphan slots must be isolated as `Quarantined` and
    //    `wal_slots.len()` must remain aligned (`4 == 4`).
    let batch_next4: Vec<(u32, i64, WatchPoint)> = (4..8)
        .map(|k| (42, 100, point(t0 + (k + 1) * 1_000, (k + 1) as u64 * 999)))
        .collect();
    store.fail_write_countdown = Some(2);
    assert!(matches!(
        store.push_batch(&batch_next4),
        Err(WatchError::Storage)
    ));
    store.fail_write_countdown = None;
    assert_eq!(
        store.wal_slots.len(),
        store.entries.active_tail_slice().len()
    );
    assert_eq!(store.entries.len(), 4);
    let quarantined_slots: Vec<usize> = store
        .wal_state
        .iter()
        .enumerate()
        .filter_map(|(i, st)| (*st == WalSlotState::Quarantined).then_some(i))
        .collect();
    assert_eq!(
        quarantined_slots.len(),
        2,
        "orphan slots whose rollback zeroing failed must be marked Quarantined"
    );
    // Subsequent writes skip `Quarantined` slots cleanly and keep `wal_slots` aligned.
    store.push(42, 100, &point(t0 + 9_000, 555_555)).unwrap();
    assert_eq!(store.entries.len(), 5);
    assert_eq!(store.wal_slots.len(), 5);
    for &q in &quarantined_slots {
        assert!(!store.wal_slots.contains(&(q as u8)));
    }
    drop(store);
    std::fs::remove_file(&p).unwrap();
}

// An interior sequence gap is reported (`damaged == true`) only on the first open that discovers
// it; reopening the same gap a second time reports `damaged == false` (and background
// `prune_saved_dir` before the first open does not swallow the unread report). Any new gap at a
// later sequence is still reported once on discovery.
#[test]
fn sequence_gap_reports_damaged_only_once_while_subsequent_new_gaps_still_report() {
    let dir = path("gap-report-once-dir");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v2_path = dir.join(FILE_NAME);
    let t0 = 1_700_000_000_000i64;

    let mut store = Store::create(&v2_path, meta()).unwrap();
    let mut ts = t0;
    for seg_idx in 0..3u64 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS as u64)
            .map(|k| {
                ts += 1_000;
                (42, 100, point(ts, seg_idx * 1_000 + k + 1))
            })
            .collect();
        store.push_batch(&batch).unwrap();
    }
    store.sync_and_reclaim_for_test();
    let lost_seg1 = store.seg_locs[1].unwrap();
    drop(store);

    // Zero out middle segment `[129..=256]` (simulating power-loss omission of a direct batch segment).
    let mut raw = std::fs::read(&v2_path).unwrap();
    raw[lost_seg1.offset as usize..(lost_seg1.offset + u64::from(lost_seg1.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&v2_path, &raw).unwrap();

    // Background `prune_saved_dir` before any session opens the view must not swallow the gap report.
    Store::prune_saved_dir(&dir, ts).unwrap();

    // Reopen #1: discovers gap `128 -> 257` -> `damaged == true`.
    let open1 = Store::open_dir(&dir, ts).unwrap().unwrap();
    assert!(
        open1.damaged,
        "first open after gap 128 -> 257 must report damaged == true"
    );
    assert_eq!(open1.entries.len(), 2 * SEG_POINTS);
    drop(open1);

    // Reopen #2 (same timestamp, gap `128 -> 257` still inside 7-day window): `damaged == false`.
    let mut open2 = Store::open_dir(&dir, ts).unwrap().unwrap();
    assert!(
        !open2.damaged,
        "reopening the already-reported gap 128 -> 257 a second time must have damaged == false"
    );
    assert_eq!(open2.entries.len(), 2 * SEG_POINTS);

    // Record 3 new segments (`[385..=512]`, `[513..=640]`, `[641..=768]`) and lose `[513..=640]`.
    for seg_idx in 3..6u64 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS as u64)
            .map(|k| {
                ts += 1_000;
                (42, 100, point(ts, seg_idx * 1_000 + k + 1))
            })
            .collect();
        open2.push_batch(&batch).unwrap();
    }
    open2.sync_and_reclaim_for_test();
    // `seg_locs` holds: [0]=`1..=128`, [1]=`257..=384`, [2]=`385..=512`, [3]=`513..=640`, [4]=`641..=768`.
    let lost_seg4 = open2.seg_locs[3].unwrap();
    drop(open2);

    let mut raw2 = std::fs::read(&v2_path).unwrap();
    raw2[lost_seg4.offset as usize..(lost_seg4.offset + u64::from(lost_seg4.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&v2_path, &raw2).unwrap();

    // Reopen #3: discovers new gap `512 -> 641` -> `damaged == true`.
    let open3 = Store::open_dir(&dir, ts).unwrap().unwrap();
    assert!(
        open3.damaged,
        "newly introduced gap 512 -> 641 must report damaged == true"
    );
    assert_eq!(open3.entries.len(), 4 * SEG_POINTS);
    drop(open3);

    // Reopen #4: both gaps (`128 -> 257` and `512 -> 641`) are now acknowledged -> `damaged == false`.
    let open4 = Store::open_dir(&dir, ts).unwrap().unwrap();
    assert!(
        !open4.damaged,
        "second reopen after acknowledging new gap 512 -> 641 must report damaged == false"
    );
    assert_eq!(open4.entries.len(), 4 * SEG_POINTS);
    drop(open4);
    std::fs::remove_dir_all(&dir).unwrap();
}
