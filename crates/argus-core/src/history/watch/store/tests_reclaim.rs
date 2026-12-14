//! WAL and Arena slot reclamation, background `sync_data` batching, barrier degradation, deferred
//! segments, and single-write slot zeroing tests for `Store`.

use super::tests::{high_entropy_point, meta, path, point, splitmix64};
use super::*;
use std::time::{Duration, Instant};

// Sealed WAL slots remain protected in `PendingSync` and are never overwritten until background
// `sync_data` confirms their sealed segment on disk; dual 128-slot banks allow full non-blocking
// rotation while background sync is in flight.
#[test]
fn dual_bank_wal_never_overwrites_sealed_slots_before_background_sync_completes() {
    let p = path("wal-ordering");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let empty_bytes = store.file.metadata().unwrap().len();
    assert!(
        empty_bytes > 16 * 1024 && empty_bytes <= 32 * 1024,
        "expected dual-bank empty fixed overhead in (16 KiB, 32 KiB], got {empty_bytes}"
    );
    let wal_start = store.wal_start as usize;

    // Hold background `sync_data` unconfirmed while sealing Bank A and writing all of Bank B.
    store.wal_sync.set_paused_for_test(true);
    for i in 0..SEG_POINTS {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    store.flush().unwrap();
    let disk_after_seg1 = std::fs::read(&p).unwrap();
    let bank_a_bytes =
        disk_after_seg1[wal_start..wal_start + (SEG_POINTS - 1) * WAL_SLOT_BYTES].to_vec();

    // Push 128 more points (sealing Segment #2) + 2 more points (filling all remaining free slots 254, 255).
    for i in SEG_POINTS..(2 * SEG_POINTS + 2) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    store.flush().unwrap();
    let disk_before_sync = std::fs::read(&p).unwrap();
    assert_eq!(
        &disk_before_sync[wal_start..wal_start + (SEG_POINTS - 1) * WAL_SLOT_BYTES],
        bank_a_bytes.as_slice(),
        "Bank A WAL slots must NOT be overwritten before Segment #1 sync_data completes"
    );

    // All 256 slots are now `PendingSync` (254) or `Active` (2): another push while sync is
    // blocked must neither block/fail (`Ok(())`) nor overwrite Bank A.
    store
        .push(
            42,
            100,
            &point(t0 + ((2 * SEG_POINTS + 2) as i64) * 5_000, 777),
        )
        .unwrap();
    let disk_after_spill = std::fs::read(&p).unwrap();
    assert_eq!(
        &disk_after_spill[wal_start..wal_start + (SEG_POINTS - 1) * WAL_SLOT_BYTES],
        bank_a_bytes.as_slice(),
    );

    // Simulate power-loss write reordering where Arena writes were lost completely while WAL writes landed.
    let p_reordered = path("wal-powerloss-copy");
    let mut truncated = disk_before_sync;
    truncated.truncate(store.arena_start as usize);
    std::fs::write(&p_reordered, &truncated).unwrap();
    let recovered = Store::open(&p_reordered, t0 + 300 * 5_000).unwrap();
    // 127 points from Bank A + 127 points from Bank B + 2 active points = 256 points survived.
    assert_eq!(recovered.entries.len(), WAL_SLOTS);
    assert_eq!(recovered.entries.front().unwrap().seq, 1);
    drop(recovered);
    std::fs::remove_file(&p_reordered).unwrap();

    // Confirm pending sync, unpause the real background worker thread, and push 300 more points.
    store
        .wal_sync
        .complete_pending_for_test(&store.file)
        .unwrap();
    store.wal_sync.set_paused_for_test(false);
    for i in (2 * SEG_POINTS + 3)..(2 * SEG_POINTS + 303) {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    store.sync_and_reclaim_for_test();
    assert!(
        store.wal_sync.bg_sync_calls_for_test() >= 1,
        "expected background sync worker thread to execute sync_data"
    );
    drop(store);
    std::fs::remove_file(&p).unwrap();
}

// `write_zeros_to` zeroes an entire >4 KiB slot in a single write call (never 4 KiB chunks),
// and post-commit slot-zeroing failures log a warning and return `Ok(())` without stopping recording.
#[test]
fn slot_zeroing_uses_single_write_and_post_commit_zero_failure_continues() {
    struct CountingWriter {
        calls: usize,
        bytes: Vec<u8>,
    }
    impl std::io::Write for CountingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.calls += 1;
            self.bytes.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut cw = CountingWriter {
        calls: 0,
        bytes: Vec::new(),
    };
    super::write_zeros_to(&mut cw, 24_576).unwrap();
    assert_eq!(
        cw.calls, 1,
        "24 KiB slot zeroing must issue a single write call, got {}",
        cw.calls
    );
    assert_eq!(cw.bytes.len(), 24_576);
    assert!(cw.bytes.iter().all(|&b| b == 0));

    let p = path("post-commit-zero");
    let _ = std::fs::remove_file(&p);
    let mut store = Store::create(&p, meta()).unwrap();
    let mut ts = 1_700_000_000_000i64;
    for i in 0..(CAPACITY + SEG_POINTS - 1) {
        ts += 10;
        store.push(42, 100, &point(ts, i as u64)).unwrap();
    }
    store.sync_and_reclaim_for_test();
    // Write #0 (new `WSEG` seal) succeeds; post-commit `zero_at_post_commit` on the evicted front
    // segment fails during reclaim and must warn and continue without interrupting recording.
    store.fail_write_countdown = Some(1);
    ts += 10;
    store
        .push(42, 100, &point(ts, 123_456_789))
        .expect("post-commit eviction zero failure must warn and continue, not fail push");
    store.sync_and_reclaim_for_test();
    assert_eq!(store.entries.len(), CAPACITY);
    assert_eq!(store.seg_locs.len(), store.entries.sealed_segments().len());
    store.fail_write_countdown = None;
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert!(!reopened.damaged);
    assert_eq!(reopened.entries.len(), CAPACITY);
    assert_eq!(reopened.entries.back().unwrap().point.memory, 123_456_789);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// Multi-instance `push_batch` with non-multiples of 128 (`N = 150` and `N = 200`, where
// `t > 0` and `N + t >= 256`) never blocks on `FlushFileBuffers` even when background `sync_data`
// is held. The sync is held for 30 s: a call that waited for it would take that long, while the
// bounds below leave room for a loaded machine. Clearing the delay ends the held sync at once.
#[test]
fn non_multiple_of_128_batches_and_slow_flush_never_block_sampler_thread() {
    let p = path("slow-flush-200");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_sync_delay_ms_for_test(30_000);
    let mut ts = t0;
    let mut seq_val = 0u64;
    let began_all = Instant::now();

    for n_inst in [150usize, 200usize] {
        for _tick in 0..16 {
            ts += 5_000;
            let batch: Vec<(u32, i64, WatchPoint)> = (0..n_inst)
                .map(|k| {
                    seq_val += 1;
                    ((1000 + k) as u32, 50_000 + k as i64, point(ts, seq_val))
                })
                .collect();
            let call_t0 = Instant::now();
            store.push_batch(&batch).unwrap();
            let call_elapsed = call_t0.elapsed();
            assert!(
                call_elapsed < Duration::from_secs(10),
                "sampler thread blocked for {call_elapsed:?} during held sync_data (n_inst={n_inst})"
            );
        }
    }
    let total_elapsed = began_all.elapsed();
    assert!(
        total_elapsed < Duration::from_secs(20),
        "32 multi-instance ticks took {total_elapsed:?} instead of running decoupled from the held flush"
    );
    assert_eq!(store.entries.len(), (150 + 200) * 16);

    // Clear the artificial delay so clean close drains any buffered WAL tail entries to disk,
    // then verify every point survives reopen in exact sequence order.
    store.wal_sync.set_sync_delay_ms_for_test(0);
    let expected_total = store.entries.len();
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert!(!reopened.damaged);
    assert_eq!(reopened.entries.len(), expected_total);
    for (idx, entry) in reopened.entries.iter().enumerate() {
        assert_eq!(entry.seq, idx as u64 + 1);
        assert_eq!(entry.point.memory, idx as u64 + 1);
    }
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// When `FlushFileBuffers` (`sync_data`) always fails, the background thread records the attempted
// epoch (never spinning a CPU core), logs the barrier degradation once, and falls back to
// barrierless reclamation so observation continues across arbitrary WAL rotations.
#[test]
fn always_failing_flush_does_not_spin_and_degrades_cleanly_to_barrierless_reclaim() {
    let p = path("sync-always-fails");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_retry_base_ms_for_test(10);
    store.wal_sync.set_always_fail_for_test(true);

    let mut ts = t0;
    // Push 10 full segments + 25 tail points (1,305 points -> >5 full dual-bank WAL rotations).
    for i in 0..(10 * SEG_POINTS + 25) {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
        if i == SEG_POINTS {
            store.wal_sync.wait_until_barrier_state_in_test(true);
        }
    }

    let attempts = store.wal_sync.bg_sync_attempts_for_test();
    assert!(
        (2..=12).contains(&attempts),
        "worker must back off instead of spinning on failed sync_data; expected 2..=12 attempts, got {attempts}"
    );
    assert!(
        store.wal_sync.is_barrier_disabled_for_test(),
        "repeated sync_data failure must disable write barrier and fall back to page-cache reclaim"
    );
    assert_eq!(
        store.wal_sync.degraded_logs_for_test(),
        1,
        "barrierless degradation warning must be logged strictly once"
    );
    assert_eq!(store.entries.len(), 10 * SEG_POINTS + 25);
    drop(store);

    let reopened = Store::open(&p, ts).unwrap();
    assert!(!reopened.damaged);
    assert_eq!(reopened.entries.len(), 10 * SEG_POINTS + 25);
    drop(reopened);
    std::fs::remove_file(&p).unwrap();
}

// Reopening a stopped, prune-only observation with stale WAL slots starts background sync on open
// and never blocks on `wait_until_synced` during `prune` when those stale slots expire.
#[test]
fn stopped_prune_only_store_never_waits_synchronously_on_stale_wal_expiry() {
    let p = path("stopped-prune");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;

    // Create a store with 1 sealed segment (leaving 127 stale WAL copies on disk) and close it.
    let mut store = Store::create(&p, meta()).unwrap();
    let wal_start = store.wal_start as usize;
    let arena_start = store.arena_start as usize;
    for i in 0..SEG_POINTS {
        store
            .push(42, 100, &point(t0 + (i as i64) * 5_000, i as u64 + 1))
            .unwrap();
    }
    drop(store);

    // Reopen at `t0 + 1_000_000` (all 127 stale WAL slots become `PendingSync(epoch 1)` on reopen,
    // synced in the background), and verify `prune` past 7-day expiry never blocks synchronously
    // on `wait_until_synced`.
    let mut stopped = Store::open(&p, t0 + 1_000_000).unwrap();
    // Also inject a fresh `PendingSync` slot whose sync is held for 30 s, so `prune` meets an
    // unconfirmed expired `PendingSync` slot even if `epoch 1` completed at once. A `prune` that
    // waited for it would take the 30 s; one that does not returns well within the 10 s allowed
    // below, however loaded the machine. Clearing the delay ends the held sync at once.
    stopped.wal_sync.set_sync_delay_ms_for_test(30_000);
    stopped.wal_state[0] = WalSlotState::PendingSync {
        seal_epoch: 2,
        seq: 1,
        ts: t0,
    };
    stopped.min_stale_wal_ts = t0;

    let prune_t0 = Instant::now();
    let expired_now = t0 + (SEG_POINTS as i64) * 5_000 + RETENTION_MS + 10_000;
    stopped.prune(expired_now).unwrap();
    let prune_elapsed = prune_t0.elapsed();
    assert!(
        prune_elapsed < Duration::from_secs(10),
        "stopped prune blocked for {prune_elapsed:?} waiting on slow background sync"
    );

    // Once the background sync batch completes, the next `prune` scrubs all expired stale WAL slots.
    stopped.wal_sync.set_sync_delay_ms_for_test(0);
    stopped
        .wal_sync
        .wait_for_physical_sync_in_test(2, &stopped.file, &stopped.path);
    stopped.prune(expired_now).unwrap();
    let raw = std::fs::read(&p).unwrap();
    assert!(
        raw[wal_start..arena_start].iter().all(|&b| b == 0),
        "all expired stale WAL slots must be zeroed once background sync completes"
    );
    drop(stopped);
    std::fs::remove_file(&p).unwrap();
}

// When a sealed segment is deferred in memory at `hard_max` (`SegSlot::Deferred`), its backing
// WAL slots must stay `WalSlotState::Active` (not `PendingSync`), and `poll_reclaim` flushes
// deferred segments before unpersisted tail entries so failed deferred-segment writes never allow
// new tail points to overwrite the deferred segment's WAL copies.
#[test]
fn deferred_in_memory_segment_keeps_wal_slots_active_until_segment_lands_on_disk() {
    let p = path("deferred-wal-pin");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    let wal_start = store.wal_start as usize;

    store.wal_sync.set_paused_for_test(true);

    let mut rng = 0x5151_ABCD_EF01_2345u64;
    let mut ts = t0;
    // Push 8 direct 128-point batches (~90 KB Arena > 64 KiB headroom budget, 0 WAL slots used),
    // clamp `test_max_bytes = Some(file_end)` so zero bytes remain below `hard_max`, and queue
    // older segments into `pending_arena_reclaims` while sync is paused.
    for _ in 0..8 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
            .map(|k| {
                let r = splitmix64(&mut rng);
                ts += 100;
                (42, 100, high_entropy_point(ts, r, k % 2 == 0))
            })
            .collect();
        store.push_batch(&batch).unwrap();
    }
    store.test_max_bytes = Some(store.file_end);
    store.ensure_arena_headroom_after_commit();
    assert!(!store.pending_arena_reclaims.is_empty());

    // Push 2 full 128-point segments via `push` while sync is paused:
    // - Segment 9 (`seq 1025..=1152`) becomes `SegSlot::Deferred` #1, pinning WAL slots `0..127`.
    // - Segment 10 (`seq 1153..=1280`) becomes `SegSlot::Deferred` #2, pinning WAL slots `127..254`.
    for k in 0..(2 * SEG_POINTS) {
        let r = splitmix64(&mut rng);
        ts += 100;
        store
            .push(42, 100, &high_entropy_point(ts, r, k % 2 == 1))
            .unwrap();
    }
    assert_eq!(
        store.deferred_seg_count, 2,
        "Segments 9 & 10 must be deferred in memory while Arena awaits sync reclamation at hard_max"
    );
    assert!(store.seg_locs.back().unwrap().is_deferred());

    // Check #1: Every single WAL slot `0..254` backing deferred Segments 9 & 10 must stay `Active`.
    let pinned_count = 2 * (SEG_POINTS - 1);
    for slot in 0..pinned_count {
        assert!(
            matches!(store.wal_state[slot], WalSlotState::Active { .. }),
            "WAL slot {slot} backing deferred segment was prematurely retired: {:?}",
            store.wal_state[slot]
        );
    }
    let pinned_disk_bytes =
        std::fs::read(&p).unwrap()[wal_start..wal_start + pinned_count * WAL_SLOT_BYTES].to_vec();

    // Complete the prior sync batch so `pending_arena_reclaims` can be zeroed, but fail Arena
    // `WSEG` writes so `flush_deferred_segments_best_effort` cannot write Segments 9 & 10 to Arena
    // while WAL tail writes continue to succeed.
    store
        .wal_sync
        .complete_pending_for_test(&store.file)
        .unwrap();
    store.fail_arena_writes = true;

    // Push 10 more tail points (2 into the only remaining free WAL slots `254, 255` + 8 in-memory
    // unpersisted tail points) while deferred Arena writes keep failing: all 254 pinned WAL slots
    // `0..254` must stay `Active` and untouched on disk.
    for k in 0..10usize {
        ts += 100;
        store.push(42, 100, &point(ts, 900_000 + k as u64)).unwrap();
    }
    store.fail_arena_writes = false;
    assert_eq!(store.deferred_seg_count, 2);
    for slot in 0..pinned_count {
        assert!(
            matches!(store.wal_state[slot], WalSlotState::Active { .. }),
            "WAL slot {slot} must remain Active when deferred segment write fails"
        );
    }
    let raw_after_tail_fill = std::fs::read(&p).unwrap();
    assert_eq!(
        &raw_after_tail_fill[wal_start..wal_start + pinned_count * WAL_SLOT_BYTES],
        pinned_disk_bytes.as_slice(),
        "deferred segment's WAL copies on disk must never be overwritten before segment lands on disk"
    );

    // Simulate power loss right here: all 254 WAL copies (`1025..=1151` and `1153..=1279`) of
    // deferred Segments 9 & 10 recover from disk.
    let p_crash = path("deferred-wal-crash-copy");
    std::fs::write(&p_crash, &raw_after_tail_fill).unwrap();
    let recovered = Store::open(&p_crash, ts).unwrap();
    let rec_seqs: Vec<u64> = recovered.entries.iter().map(|e| e.seq).collect();
    for expected_seq in (1025..=1151u64).chain(1153..=1279u64) {
        assert!(
            rec_seqs.contains(&expected_seq),
            "deferred segment WAL copy seq={expected_seq} was lost before deferred segment wrote to disk"
        );
    }
    drop(recovered);
    std::fs::remove_file(&p_crash).unwrap();

    // Lift tight test cap so both deferred segments fit in Arena without budget eviction, then run
    // `poll_reclaim`: Segments 9 & 10 write to Arena first (before draining the 8 unpersisted tail
    // entries), `deferred_seg_count` drops to 0, and only then do slots `0..254` transition from
    // `Active` to `PendingSync`.
    store.test_max_bytes = None;
    store.poll_reclaim();
    assert_eq!(store.deferred_seg_count, 0);
    for slot in 0..pinned_count {
        assert!(
            matches!(store.wal_state[slot], WalSlotState::PendingSync { .. }),
            "WAL slot {slot} should transition to PendingSync once deferred segment lands on disk, got {:?}",
            store.wal_state[slot]
        );
    }
    store.wal_sync.set_paused_for_test(false);
    store.sync_and_reclaim_for_test();
    assert!(!store.has_in_memory_only_data());
    drop(store);
    std::fs::remove_file(&p).unwrap();
}
