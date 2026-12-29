//! Close-path, sync retry/backoff, barrier re-enablement, close timeout, hung worker detachment,
//! and barrierless close writeout tests for `Store`.

use super::tests::{high_entropy_point, meta, path, point, splitmix64};
use super::*;
use crate::history::tests::DETACHED_WAIT;
use crate::history::watch::{ProcessBirthMs, SeriesQuery, WatchRecorder};
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

// 1. A failed background `sync_data` batch is automatically retried after exponential backoff
//    even when no newer batch is allocated (for example, on a plain WAL append).
// 2. When consecutive `sync_data` failures disable the write barrier, a subsequent successful
//    `sync_data` automatically re-enables the write barrier.
// 3. On `Store::drop`, if in-memory-only segments or tail points remain and both background and
//    synchronous `sync_data` fail, `Store::drop` writes them out without a barrier rather than
//    silently losing committed points.
#[test]
fn failed_sync_retries_with_backoff_reenables_barrier_and_drop_flushes_in_memory_points() {
    // Part A: Automatic backoff retry without new batch + barrier disable & re-enable.
    let p = path("sync-retry-and-reenable");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store.wal_sync.set_retry_base_ms_for_test(15);
    store.wal_sync.set_fail_next_calls_for_test(1);

    let mut ts = t0;
    // Seal 1 segment (`epoch = 1`) + 1 plain WAL append (does not allocate a new sync batch).
    for i in 0..(SEG_POINTS + 1) {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while store.wal_sync.synced_epoch() < 1 {
        assert!(
            Instant::now() < deadline,
            "worker never retried failed sync batch 1 without a new batch request"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!store.wal_sync.is_barrier_disabled_for_test());
    assert!(store.wal_sync.bg_sync_calls_for_test() >= 1);

    // Consecutive failures disable the write barrier.
    store.wal_sync.set_always_fail_for_test(true);
    for i in 0..SEG_POINTS {
        ts += 1_000;
        store.push(42, 100, &point(ts, 10_000 + i as u64)).unwrap();
    }
    store.wal_sync.wait_until_barrier_state_in_test(true);
    assert!(store.wal_sync.is_barrier_disabled_for_test());

    // Once the volume recovers, a subsequent batch's `sync_data` succeeds and re-enables the barrier.
    store.wal_sync.set_always_fail_for_test(false);
    std::thread::sleep(Duration::from_millis(35));
    for i in 0..SEG_POINTS {
        ts += 1_000;
        store.push(42, 100, &point(ts, 20_000 + i as u64)).unwrap();
    }
    store.wal_sync.wait_until_barrier_state_in_test(false);
    assert!(
        !store.wal_sync.is_barrier_disabled_for_test(),
        "successful sync_data must re-enable write barrier after temporary degradation"
    );
    drop(store);
    std::fs::remove_file(&p).unwrap();

    // Part B: `Drop` with both a `SegSlot::Deferred` segment and unpersisted in-memory tail points
    // while `sync_data` always fails (both worker and synchronous close retry fail) writes every
    // point out without a barrier so zero points are lost on close.
    let p2 = path("drop-no-data-loss");
    let _ = std::fs::remove_file(&p2);
    let mut store2 = Store::create(&p2, meta()).unwrap();
    let tight_max = store2.arena_start + 36 * 1024;
    store2.test_max_bytes = Some(tight_max);
    store2.wal_sync.set_paused_for_test(true);

    let mut rng = 0x7272_9999_AAAA_BBBBu64;
    let mut ts2 = t0;
    for _ in 0..3 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
            .map(|k| {
                let r = splitmix64(&mut rng);
                ts2 += 100;
                (42, 100, high_entropy_point(ts2, r, k % 2 == 0))
            })
            .collect();
        store2.push_batch(&batch).unwrap();
    }
    // Seal 1 deferred segment (pinning 127 WAL slots) + push 160 more points (129 WAL slots + 31
    // in-memory-only unpersisted tail points).
    for k in 0..(SEG_POINTS + 160) {
        let r = splitmix64(&mut rng);
        ts2 += 100;
        store2
            .push(42, 100, &high_entropy_point(ts2, r, k % 2 == 1))
            .unwrap();
    }
    assert!(store2.deferred_seg_count >= 1);
    assert!(store2.wal_slots.len() < store2.entries.active_tail_slice().len());

    // Lift artificial Arena cap so close-time barrierless flush needs zero budget trim, force all
    // `sync_data` calls (background and close synchronous retry) to fail, unpause, and drop.
    store2.test_max_bytes = None;
    let expected_seqs: Vec<u64> = store2.entries.iter().map(|e| e.seq).collect();
    store2.wal_sync.set_always_fail_for_test(true);
    store2.wal_sync.set_paused_for_test(false);
    drop(store2);

    let reopened = Store::open(&p2, ts2).unwrap();
    let actual_seqs: Vec<u64> = reopened.entries.iter().map(|e| e.seq).collect();
    assert_eq!(
        actual_seqs, expected_seqs,
        "Store::drop must flush deferred segments and unpersisted tail points without barrier when sync_data fails"
    );
    drop(reopened);
    std::fs::remove_file(&p2).unwrap();
}

// When `FlushFileBuffers` (`sync_data`) hangs indefinitely:
// - `Store::drop` + `WalSyncController::drop` bound their total wait via `wait_timeout`, detach
//   the hung worker thread without blocking on `join()`, and flush all in-memory points without a barrier.
// - While the detached worker thread still holds its duplicated `sync_file` handle (`FILE_SHARE_READ`):
//   1. `Store::read_only_dir` / `WatchRecorder::query_series` succeeds and reads all flushed points;
//   2. `Store::open_dir` / `WatchRecorder::open` and `WatchRecorder::delete_saved` on the same
//      directory return `Err(WatchError::Storage)` cleanly without panicking;
//   3. `crate::history::move_records` copies and publishes 100% of `program-watch.v2.bin` to the
//      new directory (`left_behind == 1` on the old directory) and `WatchRecorder::open` on the
//      new directory succeeds immediately with all points intact.
#[test]
fn hung_flush_times_out_detaches_worker_flushes_memory_and_handles_reopen_delete_and_move() {
    let dir = path("hung-flush-src-dir");
    let dest_dir = path("hung-flush-dest-dir");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dest_dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    crate::history::prepare_directory(&dest_dir, None).unwrap();

    let v2_path = dir.join(FILE_NAME);
    let t0 = super::super::now_ms() - 600_000;
    let mut store = Store::create(&v2_path, meta()).unwrap();
    store
        .wal_sync
        .set_close_timeout_for_test(Duration::from_millis(150));

    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_hook = Arc::clone(&gate);
    store
        .wal_sync
        .set_custom_hook_for_test(Some(Arc::new(move || {
            let (lock, cv) = &*gate_hook;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            Ok(())
        })));

    // 1. Seal Segment 1 (`1..=128`, pinning 127 WAL slots in `PendingSync(1)`) so the worker enters
    //    the hung `sync_data` hook while holding `sync_file`.
    let mut ts = t0;
    for i in 0..SEG_POINTS {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
    }
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let wait_deadline = Instant::now() + Duration::from_secs(3);
        while !st.0 {
            assert!(
                Instant::now() < wait_deadline,
                "worker did not enter sync hook"
            );
            let (g, _) = cv
                .wait_timeout(st, Duration::from_millis(20))
                .unwrap_or_else(|e| e.into_inner());
            st = g;
        }
    }

    // 2. Seal Segment 2 (`129..=256`, pinning another 127 WAL slots -> 254 `PendingSync`) and push
    //    50 more tail points (`257..=306`: 2 in WAL + 48 in-memory-only unpersisted tail points).
    for i in SEG_POINTS..(2 * SEG_POINTS + 50) {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
    }
    let expected_total = 2 * SEG_POINTS + 50;
    assert_eq!(store.entries.len(), expected_total);
    assert!(store.has_in_memory_only_data());

    // 3. Drop `store` while worker is hung: must return promptly after ~150 ms timeout (never hang),
    //    detach the hung worker thread, and write all 48 in-memory tail points to disk without a barrier.
    let is_detached = store.wal_sync.detached_probe_for_test();
    let drop_t0 = Instant::now();
    drop(store);
    let drop_elapsed = drop_t0.elapsed();
    assert!(
        is_detached(),
        "hung FlushFileBuffers worker must be marked detached on timeout"
    );
    // The upper bound only catches a hang (the hook holds the sync until released).
    assert!(
        drop_elapsed >= Duration::from_millis(120) && drop_elapsed < Duration::from_secs(10),
        "Drop with hung FlushFileBuffers must time out cleanly (~150ms), took {drop_elapsed:?}"
    );

    // 4. While the detached worker thread still holds `sync_file` (`FILE_SHARE_READ`):
    //    (a) Read-only queries succeed and see all 306 points.
    let ro_ring = Store::read_only_dir(&dir, ts).unwrap();
    assert_eq!(ro_ring.len(), expected_total);
    let series = WatchRecorder::query_series(
        &dir,
        &SeriesQuery {
            pid: 42,
            create_time: ProcessBirthMs::from_raw(100),
            from: t0,
            to: ts + 1_000,
            bucket: 1_000,
            origin: 0,
            keys: vec!["memory".into()],
        },
    )
    .unwrap();
    assert_eq!(series.ts.len(), expected_total);

    //    (b) Writer reopen and delete on `dir` hit `ERROR_SHARING_VIOLATION` cleanly (`WatchError::Storage`) without panic.
    assert!(matches!(
        Store::open_dir(&dir, ts),
        Err(WatchError::Storage)
    ));
    assert!(matches!(
        WatchRecorder::open(dir.clone()),
        Err(WatchError::Storage)
    ));
    assert!(matches!(
        WatchRecorder::delete_saved(&dir),
        Err(WatchError::Storage)
    ));
    assert!(v2_path.exists());

    //    (c) Directory migration (`history::move_records`) copies 100% of `program-watch.v2.bin` to
    //        `dest_dir` via `FILE_SHARE_READ`, reports `left_behind == 1` on `dir`, and
    //        `WatchRecorder::open(dest_dir)` opens immediately with all 306 points intact.
    let moved = crate::history::move_records(&dir, &dest_dir, || Ok(())).unwrap();
    assert_eq!(moved.left_behind, 1);
    let migrated_rec = WatchRecorder::open(dest_dir.clone()).unwrap();
    let migrated_view = migrated_rec.view().unwrap();
    assert_eq!(migrated_view.total_points, expected_total);
    assert!(!migrated_view.damaged);
    drop(migrated_rec);

    // 5. Release the hung worker hook so `sync_file` closes, then verify cleanup succeeds.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        cv.notify_all();
    }
    let release_deadline = Instant::now() + DETACHED_WAIT;
    loop {
        match WatchRecorder::delete_saved(&dir) {
            Ok(()) => break,
            Err(WatchError::Storage) if Instant::now() < release_deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(other) => {
                panic!("expected delete_saved to succeed after worker exit, got {other:?}")
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&dest_dir).unwrap();
}

// Default close sync timeout is `1s`, and when close waiting times out, `Store::drop` writes
// remaining in-memory data directly without issuing any extra synchronous `sync_data` calls.
#[test]
fn close_timeout_is_1s_and_skips_extra_sync_calls_on_timeout() {
    let p = path("close-timeout-1s");
    let _ = std::fs::remove_file(&p);
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();

    let sync_invocations = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let calls_hook = Arc::clone(&sync_invocations);
    let gate_hook = Arc::clone(&gate);
    store
        .wal_sync
        .set_custom_hook_for_test(Some(Arc::new(move || {
            calls_hook.fetch_add(1, Ordering::AcqRel);
            let (lock, cv) = &*gate_hook;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            Ok(())
        })));

    let mut ts = t0;
    for i in 0..SEG_POINTS {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
    }
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + Duration::from_secs(3);
        while !st.0 {
            assert!(Instant::now() < deadline, "worker did not enter sync hook");
            let (g, _) = cv
                .wait_timeout(st, Duration::from_millis(10))
                .unwrap_or_else(|e| e.into_inner());
            st = g;
        }
    }
    // Buffer unpersisted tail points in memory (`2 * SEG_POINTS + 20` = `276` points).
    for i in SEG_POINTS..(2 * SEG_POINTS + 20) {
        ts += 1_000;
        store.push(42, 100, &point(ts, i as u64 + 1)).unwrap();
    }
    assert!(store.has_in_memory_only_data());

    // Drop with the product's `CLOSE_SYNC_TIMEOUT` (1 s; other tests have longer): it waits
    // the timeout out, then returns instead of hanging on the held sync, and issues no extra
    // `sync_data` call. The upper bound only catches a hang: writing the buffered points after the
    // timeout can take long on a loaded machine.
    assert_eq!(super::wal_sync::CLOSE_SYNC_TIMEOUT, Duration::from_secs(1));
    store
        .wal_sync
        .set_close_timeout_for_test(super::wal_sync::CLOSE_SYNC_TIMEOUT);
    let drop_t0 = Instant::now();
    drop(store);
    let drop_elapsed = drop_t0.elapsed();
    assert!(
        drop_elapsed >= Duration::from_millis(900) && drop_elapsed < Duration::from_secs(10),
        "drop must wait out the 1 s close timeout and then return; elapsed={drop_elapsed:?}"
    );
    assert_eq!(
        sync_invocations.load(Ordering::Acquire),
        1,
        "timed-out close must not issue extra sync_data calls"
    );

    let ro = Store::read_only(&p, ts).unwrap();
    assert_eq!(ro.len(), 2 * SEG_POINTS + 20);

    // Release detached worker and remove temporary file.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        cv.notify_all();
    }
    // The released worker still has to finish sync_data and close its
    // duplicate handle. Only a sharing violation can be due to that handle.
    let clean_deadline = Instant::now() + DETACHED_WAIT;
    while let Err(error) = std::fs::remove_file(&p) {
        #[cfg(windows)]
        let sharing = error.raw_os_error()
            == Some(windows::Win32::Foundation::ERROR_SHARING_VIOLATION.0 as i32);
        #[cfg(not(windows))]
        let sharing = false;
        assert!(
            sharing && Instant::now() < clean_deadline,
            "failed to remove temp file after releasing the sync worker: {error}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

// When close waiting times out (or fails), barrierless close writeout allocates space for
// in-memory data by extending the file (within `MAX_BYTES`) or using confirmed free spans without
// zeroing `pending_arena_reclaims` (preserving power-loss safety on compacted old slots); only
// when space up to `hard_max` is genuinely exhausted does it recycle the oldest pending slot(s).
#[test]
fn timed_out_close_writeout_preserves_pending_arena_reclaims_unless_space_exhausted() {
    // Part A: Normal file (< `MAX_BYTES`) with a compacted old front segment in `pending_arena_reclaims`
    // and unpersisted in-memory tail points on timed-out close -> old compacted slot stays intact.
    let p = path("close-preserve-pending-reclaims");
    let _ = std::fs::remove_file(&p);
    let day_ms: i64 = 24 * 60 * 60 * 1000;
    let t0 = 1_700_000_000_000i64;
    let mut store = Store::create(&p, meta()).unwrap();
    store
        .wal_sync
        .set_close_timeout_for_test(Duration::from_millis(100));

    // Seal 128 points across Days 0..=3 (32 points/day) at `orig_loc` and confirm on disk.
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

    // Hang background `FlushFileBuffers`, trigger front expiry compaction (`new_loc` replaces
    // `orig_loc`, queuing `orig_loc` into `pending_arena_reclaims`), and push 270 points so all
    // WAL slots fill up and unpersisted tail entries sit in memory.
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new()));
    let gate_hook = Arc::clone(&gate);
    store
        .wal_sync
        .set_custom_hook_for_test(Some(Arc::new(move || {
            let (lock, cv) = &*gate_hook;
            let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
            Ok(())
        })));

    let now_compact = t0 + RETENTION_MS + EXPIRY_COMPACT_GRACE_MS + 1;
    store.prune(now_compact).unwrap();
    let new_loc = store.seg_locs[0].unwrap();
    assert_ne!(new_loc.offset, orig_loc.offset);
    assert_eq!(store.pending_arena_reclaims.len(), 1);

    let mut ts = now_compact;
    for k in 0..(2 * SEG_POINTS + 14) {
        ts += 1_000;
        store.push(42, 100, &point(ts, 50_000 + k as u64)).unwrap();
    }
    assert!(store.has_in_memory_only_data());
    let expected_len = store.entries.len();

    // Drop `store`: close times out after 100 ms and flushes in-memory tail points to Arena.
    drop(store);

    // Check #1: `orig_loc` (the compacted old front segment in `pending_arena_reclaims`) must
    // still hold its intact `WSEG` bytes on disk after the timed-out close.
    let raw_after_timeout = std::fs::read(&p).unwrap();
    assert_eq!(
        &raw_after_timeout
            [orig_loc.offset as usize..(orig_loc.offset + u64::from(orig_loc.slot_bytes)) as usize],
        orig_bytes.as_slice(),
        "timed-out barrierless close writeout must NOT zero pending_arena_reclaims when space < MAX_BYTES"
    );

    // Check #2: If power fails before `new_loc` reaches the platter (`raw[new_loc] = 0`),
    // `orig_loc` preserves all 96 live `< 7d` points across the timed-out close.
    let p_powerloss = path("close-compaction-powerloss");
    let mut raw_lost_new = raw_after_timeout.clone();
    raw_lost_new
        [new_loc.offset as usize..(new_loc.offset + u64::from(new_loc.slot_bytes)) as usize]
        .fill(0);
    std::fs::write(&p_powerloss, &raw_lost_new).unwrap();
    let recovered_old = Store::open(&p_powerloss, ts).unwrap();
    assert!(!recovered_old.damaged);
    assert_eq!(recovered_old.entries.len(), expected_len);
    assert_eq!(recovered_old.entries.front().unwrap().seq, 33);
    drop(recovered_old);
    std::fs::remove_file(&p_powerloss).unwrap();

    // Release hung worker, reopen `p` normally: `parse_v2` deduplicates `orig_loc` as superseded
    // by `new_loc` (`!damaged`) and retains all `expected_len` points.
    {
        let (lock, cv) = &*gate;
        let mut st = lock.lock().unwrap_or_else(|e| e.into_inner());
        st.1 = true;
        cv.notify_all();
    }
    let reopen_deadline = Instant::now() + Duration::from_secs(2);
    let mut reopened = loop {
        match Store::open(&p, ts) {
            Ok(s) => break s,
            Err(WatchError::Storage) if Instant::now() < reopen_deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => panic!("expected reopen after worker exit to succeed, got {e:?}"),
        }
    };
    assert!(!reopened.damaged);
    assert_eq!(reopened.entries.len(), expected_len);
    reopened.sync_and_reclaim_for_test();
    drop(reopened);
    std::fs::remove_file(&p).unwrap();

    // Part B: When Arena is right at `hard_max` (`file_end == hard_max`, 0 free spans), barrierless
    // close writeout recycles only the oldest `pending_arena_reclaims` slot needed to fit the
    // deferred segment and leaves newer `pending_arena_reclaims` slots untouched.
    let p2 = path("close-exhausted-recycles-oldest-only");
    let _ = std::fs::remove_file(&p2);
    let mut store2 = Store::create(&p2, meta()).unwrap();
    store2.wal_sync.set_paused_for_test(true);

    let mut rng = 0x6464_1111_2222_3333u64;
    let mut ts2 = t0;
    for _ in 0..8 {
        let batch: Vec<(u32, i64, WatchPoint)> = (0..SEG_POINTS)
            .map(|k| {
                let r = splitmix64(&mut rng);
                ts2 += 100;
                (42, 100, high_entropy_point(ts2, r, k % 2 == 0))
            })
            .collect();
        store2.push_batch(&batch).unwrap();
    }
    // Clamp `test_max_bytes = Some(file_end)` so zero room remains below `hard_max` and queue
    // multiple oldest segments into `pending_arena_reclaims`.
    store2.test_max_bytes = Some(store2.file_end);
    store2.ensure_arena_headroom_after_commit();
    assert!(store2.pending_arena_reclaims.len() >= 3);
    let newest_pending_loc = store2.pending_arena_reclaims.back().unwrap().loc;
    let newest_pending_bytes = std::fs::read(&p2).unwrap()[newest_pending_loc.offset as usize
        ..(newest_pending_loc.offset + u64::from(newest_pending_loc.slot_bytes)) as usize]
        .to_vec();

    // Seal 1 smaller uniform segment via `push` so it becomes `SegSlot::Deferred` (easily fitting
    // inside the single oldest ~11.2 KB pending slot).
    for _ in 0..SEG_POINTS {
        ts2 += 100;
        store2.push(42, 100, &point(ts2, 777_888)).unwrap();
    }
    assert_eq!(store2.deferred_seg_count, 1);
    let expected_last_seq = store2.entries.back().unwrap().seq;

    // Force close sync failure so `flush_in_memory_without_barrier_on_close` runs at `hard_max`.
    store2.wal_sync.set_always_fail_for_test(true);
    store2.wal_sync.set_paused_for_test(false);
    drop(store2);

    let raw_p2 = std::fs::read(&p2).unwrap();
    assert_eq!(
        &raw_p2[newest_pending_loc.offset as usize
            ..(newest_pending_loc.offset + u64::from(newest_pending_loc.slot_bytes)) as usize],
        newest_pending_bytes.as_slice(),
        "only the oldest pending slot needed for space may be recycled; newer pending slots must stay untouched"
    );
    let reopened2 = Store::open(&p2, ts2).unwrap();
    assert_eq!(reopened2.entries.back().unwrap().seq, expected_last_seq);
    drop(reopened2);
    std::fs::remove_file(&p2).unwrap();
}
