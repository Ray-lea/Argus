//! The two `.tail` generations and the background seals keep every committed frame: while the
//! worker is held, across midnight, after a power loss, through a clear, while a reader watches
//! the growing tail, and when the tail cannot be opened at all. The sampler never waits for the
//! worker.

use super::*;

const RES_DAY: i64 = 20_751;
/// 01:00:00 of `RES_DAY`.
const RES_BASE: i64 = RES_DAY * DAY_MS + 3_600_000;

fn sample_at(ts: i64, cpu: f32, pid: u32, name: &str) -> Snapshot {
    snapshot(ts, cpu, vec![proc(pid, name, 1.5, 48 << 20)])
}

#[test]
fn repeated_seals_during_worker_stall_keep_unreleased_tail_intact_and_never_block_sampler() {
    let dir = temp_dir("repeated-seals-stalled-worker");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());

    for f in 0..180i64 {
        rec.record(&sample_at(RES_BASE + f * FRAME_MS, 10.0, 4000, "Alpha.exe"));
    }
    // Hold the worker in seal A; a sampler that waits for it trips the watchdog.
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);

    // Commits frame 179 (quarter boundary): seal A queued, rotates `.tail` -> `.tail1`.
    rec.record(&sample_at(
        RES_BASE + 180 * FRAME_MS,
        11.0,
        4000,
        "Alpha.exe",
    ));
    let gen0_after_seal_a = fs::read(hist.with_extension("tail")).unwrap();
    assert!(
        gen0_after_seal_a.len() > 500,
        "unsealed chunk A must reside in .tail"
    );

    // 2-minute gap commits frame 180 into `.tail1`; next frame seals [180] (seal B).
    // Because `.tail` is still owned by stalled seal A (`gen_released[0] == false`),
    // the sampler does not rotate back to `.tail` or truncate it.
    let gap_ts = RES_BASE + 180 * FRAME_MS + 120_000;
    rec.record(&sample_at(gap_ts, 12.0, 4001, "Beta.exe"));
    rec.record(&sample_at(gap_ts + FRAME_MS, 13.0, 4002, "Gamma.exe"));
    assert!(!dog.fired(), "second seal must stay non-blocking");

    let gen0_after_second_seal = fs::read(hist.with_extension("tail")).unwrap();
    assert_eq!(
        gen0_after_second_seal, gen0_after_seal_a,
        "sampler must never truncate or overwrite `.tail` while worker still owns seal A"
    );

    // Snapshot disk right after second seal (simulating sudden process termination while
    // chunk A is only in `.tail` and chunks B + partial C live together in `.tail1`).
    let killed = temp_dir("repeated-seals-killed");
    copy_day_files(&dir, &killed);

    // Third and fourth seals (with device/channel change + gap) while the worker is still held:
    // the sampler enqueues them via `try_send` without blocking on `sync_channel`.
    let gap2 = gap_ts + 120_000;
    let mut with_bat = sample_at(gap2, 14.0, 4003, "Delta.exe");
    with_bat
        .hardware
        .batteries
        .push(battery(82.0, Some(-9_500)));
    rec.record(&with_bat);

    let mut with_bat2 = sample_at(gap2 + FRAME_MS, 15.0, 4003, "Delta.exe");
    with_bat2
        .hardware
        .batteries
        .push(battery(81.5, Some(-9_200)));
    rec.record(&with_bat2);
    assert!(
        !dog.fired(),
        "third seal while worker is held must not wait for it"
    );

    // A reader of the disk alone (`V5TailOverlay` / `unpack_v5_tail_to_streams`, without
    // `LiveSamples`) reads all 184 committed frames across `.tail` (180) and the 3-chunk `.tail1` (4).
    let mid_stall_snap = temp_dir("repeated-seals-mid-stall-read");
    copy_day_files(&dir, &mid_stall_snap);
    let disk_mid_stall = frames(&mid_stall_snap, RES_BASE, gap2 + FRAME_MS);
    let _ = fs::remove_dir_all(&mid_stall_snap);
    assert_eq!(
        disk_mid_stall, 184,
        "disk reader during worker stall must see all 184 committed frames across .tail + multi-chunk .tail1"
    );
    let live_mid_stall = frames(&dir, RES_BASE, gap2 + FRAME_MS);
    assert_eq!(
        live_mid_stall, 185,
        "live reader during worker stall must see 184 committed frames + 1 live sample"
    );

    // Release the worker and let it drain every queued command, then pump one more frame.
    gate.open();
    rec.wait_background_idle_for_test();
    rec.record(&sample_at(gap2 + 2 * FRAME_MS, 16.0, 4004, "Epsilon.exe"));
    rec.stop(false);
    drop(rec);

    let settled = frames(&dir, RES_BASE, gap2 + 3 * FRAME_MS);
    assert_eq!(settled, 186, "settled dir must retain all 186 frames");

    // `killed` recovers all 182 committed frames (0..=179 in `.tail`, 180 and gap_ts in `.tail1`)
    // and neither quarantines a tail nor degrades later recording on that day.
    drop(open_day(&killed, RES_DAY).expect("recovery opens cleanly"));
    let killed_hist = day_path(&killed, RES_DAY);
    assert!(
        !killed_hist.with_extension("tail.bad").exists()
            && !killed_hist.with_extension("tail1.bad").exists(),
        "valid multi-chunk tail replay must not quarantine either tail file"
    );
    let recovered = frames(&killed, RES_BASE, gap_ts + FRAME_MS);
    assert_eq!(
        recovered, 182,
        "kill after second seal must recover all 182 committed frames"
    );

    // Recording further frames into `killed` must use `.tail` normally (not degraded).
    let mut rec2 = HistoryRecorder::new(killed.clone());
    rec2.record(&sample_at(gap_ts + 2 * FRAME_MS, 17.0, 4010, "Resumed.exe"));
    rec2.record(&sample_at(gap_ts + 3 * FRAME_MS, 18.0, 4010, "Resumed.exe"));
    assert!(
        killed_hist.with_extension("tail").exists(),
        "resumed day after multi-chunk recovery must continue normal WAL recording"
    );
    drop(rec2);
    assert_eq!(frames(&killed, RES_BASE, gap_ts + 4 * FRAME_MS), 184);

    let _ = fs::remove_dir_all(&killed);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn midnight_day_rollover_stays_bounded_and_new_day_never_blocks_on_abandoned_worker() {
    let dir = temp_dir("midnight-rollover-stalled-worker");
    let day0 = RES_DAY;
    let day1 = RES_DAY + 1;
    let d0_hist = day_path(&dir, day0);
    let mut rec = HistoryRecorder::new(dir.clone());

    let near_midnight = day1 * DAY_MS - 180 * FRAME_MS;
    for f in 0..179i64 {
        rec.record(&sample_at(
            near_midnight + f * FRAME_MS,
            12.0,
            5000,
            "Night.exe",
        ));
    }
    let gate = writer::set_test_bg_gate(d0_hist.clone(), writer::GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);
    writer::set_close_wait_for_test(Some(GIVE_UP));
    // Commit frame 178 and record the last frame of day0, then cross UTC midnight to day1.
    rec.record(&sample_at(
        near_midnight + 179 * FRAME_MS,
        13.0,
        5000,
        "Night.exe",
    ));

    // Crossing midnight seals day0 (180 frames -> the worker is held), closes day0 with
    // its budget (abandoning the wait), and opens and records day1.
    rec.record(&sample_at(day1 * DAY_MS, 14.0, 5001, "Morning.exe"));
    rec.record(&sample_at(
        day1 * DAY_MS + FRAME_MS,
        15.0,
        5001,
        "Morning.exe",
    ));
    assert!(
        !dog.fired(),
        "midnight rollover must bound the old-day close and open the new day without waiting for the old worker"
    );
    assert_eq!(rec.active_day(), Some(day1));

    writer::set_close_wait_for_test(None);
    gate.open();
    rec.stop(false);
    drop(rec);
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();

    drop(open_day(&dir, day0).expect("day0 recovers cleanly after abandoned rollover"));
    assert_eq!(frames(&dir, near_midnight, day1 * DAY_MS - 1), 180);
    assert_eq!(frames(&dir, day1 * DAY_MS, day1 * DAY_MS + 2 * FRAME_MS), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn standby_tail_preparation_never_overwrites_existing_tail_and_zero_filled_tails_recover_cleanly() {
    let dir = temp_dir("standby-preserve-tail");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    // Record frame 0 so `open_day` completes first, then plant a pre-existing `.tail1` file before
    // standby preparation triggers at frame 8.
    rec.record(&sample_at(RES_BASE, 20.0, 6000, "Keep.exe"));
    let sentinel = b"ARGT\x01preserved-unsealed-frame-bytes";
    fs::write(hist.with_extension("tail1"), sentinel).unwrap();

    for f in 1..15i64 {
        rec.record(&sample_at(RES_BASE + f * FRAME_MS, 20.0, 6000, "Keep.exe"));
    }
    // The standby request (8th frame) has been handled.
    rec.wait_background_idle_for_test();
    let on_disk = fs::read(hist.with_extension("tail1")).unwrap();
    assert_eq!(
        on_disk.as_slice(),
        sentinel,
        "prepare_standby_tail must use create_new and never truncate or overwrite an existing tail file"
    );
    fs::remove_file(hist.with_extension("tail1")).unwrap();
    rec.stop(false);
    drop(rec);

    // Simulate power loss leaving a 64 KiB zero-filled `.tail1` and 5-byte zero `.tail`:
    // the reopen deletes both without quarantining them or degrading.
    fs::write(hist.with_extension("tail"), [0u8; 5]).unwrap();
    fs::write(hist.with_extension("tail1"), vec![0u8; 65_536]).unwrap();

    let mut rec2 = HistoryRecorder::new(dir.clone());
    rec2.record(&sample_at(
        RES_BASE + 15 * FRAME_MS,
        21.0,
        6001,
        "AfterPowerLoss.exe",
    ));
    rec2.record(&sample_at(
        RES_BASE + 16 * FRAME_MS,
        22.0,
        6001,
        "AfterPowerLoss.exe",
    ));
    assert!(
        !hist.with_extension("tail.bad").exists() && !hist.with_extension("tail1.bad").exists(),
        "zero-filled tail files without new frames must be deleted cleanly, not quarantined"
    );
    assert!(
        hist.with_extension("tail").exists(),
        "recording after zero-filled tail cleanup must not degrade"
    );
    drop(rec2);
    assert_eq!(frames(&dir, RES_BASE, RES_BASE + 17 * FRAME_MS), 17);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn clearing_history_after_abandoned_close_waits_for_worker_handles_and_deletes_all_files() {
    // Path 1: `stop()` hits 1s timeout (`abandoned`), then caller immediately invokes `history::clear(&dir)`
    // (mirroring `argus-app::sampler::clear_history`).
    let dir = temp_dir("clear-after-abandoned-stop");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..180i64 {
        rec.record(&sample_at(
            RES_BASE + f * FRAME_MS,
            18.0,
            7000,
            "ClearA.exe",
        ));
    }
    // Clear waits for detached workers within its budget; the test budget only bounds a hang.
    files::set_clear_wait_for_test(Some(DETACHED_WAIT));
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    rec.record(&sample_at(
        RES_BASE + 180 * FRAME_MS,
        19.0,
        7000,
        "ClearA.exe",
    ));
    gate.wait_entered(1);
    // The close gives up on the held worker and leaves it detached.
    writer::set_close_wait_for_test(Some(GIVE_UP));
    rec.stop(true);
    drop(rec);
    writer::set_close_wait_for_test(None);
    gate.open();

    clear(&dir).expect("history::clear must wait for abandoned worker handles and succeed");
    assert!(
        days(&dir).is_empty() && range(&dir).is_none(),
        "directory must have zero day files after clear"
    );

    // Reopening the same day starts fresh, with no old frames.
    let mut rec_fresh = HistoryRecorder::new(dir.clone());
    rec_fresh.record(&sample_at(
        RES_BASE + 200 * FRAME_MS,
        25.0,
        7001,
        "Fresh.exe",
    ));
    drop(rec_fresh);
    assert_eq!(frames(&dir, RES_BASE, RES_BASE + 205 * FRAME_MS), 1);

    // Path 2: `rec.clear()` called directly while a background seal is stalled in-flight.
    let mut rec_live = HistoryRecorder::new(dir.clone());
    // The quarter-hour seal (frame 359) is held, so it is in flight when clear starts.
    let gate2 = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    for f in 210..390i64 {
        rec_live.record(&sample_at(
            RES_BASE + f * FRAME_MS,
            22.0,
            7002,
            "ClearB.exe",
        ));
    }
    rec_live.record(&sample_at(
        RES_BASE + 390 * FRAME_MS,
        23.0,
        7002,
        "ClearB.exe",
    ));
    gate2.wait_entered(1);
    gate2.open();
    rec_live
        .clear()
        .expect("HistoryRecorder::clear must release worker handles before deleting files");
    assert!(days(&dir).is_empty() && range(&dir).is_none());
    drop(rec_live);
    files::set_clear_wait_for_test(None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn incremental_tail_reader_shares_index_arc_and_accounts_real_cache_cost() {
    let dir = temp_dir("inc-tail-arc-and-cost");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());

    // Record 181 samples (`0..=180` -> 180 committed frames in chunk 0), then sample 181 flushes
    // frame 180, which triggers the background seal of chunk 0 and rotates the active tail to `.tail1`.
    for f in 0..=180i64 {
        rec.record(&sample_at(
            RES_BASE + f * FRAME_MS,
            15.0,
            8000 + (f as u32 % 30),
            "Inc.exe",
        ));
    }
    rec.record(&sample_at(
        RES_BASE + 181 * FRAME_MS,
        16.0,
        8050,
        "IncNext.exe",
    ));
    // Wait for chunk 0 to seal cleanly so `.hist` is settled, `.tail` is either deleted or a 5-byte
    // standby header (`len <= 5`), and `.tail1` is the single active WAL (`len > 5`).
    rec.wait_background_idle_for_test();
    assert!(
        fs::metadata(hist.with_extension("tail")).map_or(true, |m| m.len() <= 5),
        "chunk 0 must finish sealing .tail before single-tail incremental check"
    );

    rec.record(&sample_at(
        RES_BASE + 182 * FRAME_MS,
        17.0,
        8051,
        "IncStep1.exe",
    ));
    forget(&dir);
    index::HIST_FULL_READS.with(|c| c.set(0));

    let s1 = series(
        &dir,
        RES_BASE,
        RES_BASE + 182 * FRAME_MS - 1,
        FRAME_MS,
        RES_BASE,
        &["cpu".into()],
    );
    assert_eq!(s1.ts.len(), 182);
    assert_eq!(index::HIST_FULL_READS.with(|c| c.get()), 1);

    let (cost1, ptr_shared1) = {
        let cache = index::INDEXES.lock().unwrap_or_else(|e| e.into_inner());
        let entry = cache.get(&hist).expect("day must be cached in INDEXES");
        let inc = entry
            .tail_inc
            .as_ref()
            .expect("single active tail must maintain V5TailIncremental");
        // When shared via `Arc::ptr_eq`, `inc.heap_cost(&entry.idx)` must charge only the
        // incremental decoder's own state (64 KiB LZ decode window + dictionaries, with no
        // duplicate `Index` cost, no 314 KiB encoder hash table, and no flat 48 KiB guess).
        let inc_cost = inc.heap_cost(&entry.idx);
        let expected = entry.idx.heap_cost() + inc_cost;
        (
            entry.cost,
            inc.shares_index(&entry.idx) && entry.cost >= expected && inc_cost < 96 * 1024,
        )
    };
    assert!(
        cost1 > 512 && ptr_shared1,
        "CachedIndex must share Arc<Index> with V5TailIncremental and charge real heap_cost (cost={cost1})"
    );

    // Append several 5 s frames to `.tail1`: `HIST_FULL_READS` stays 1 (`.tail1` is read
    // incrementally).
    for f in 183..=187i64 {
        rec.record(&sample_at(
            RES_BASE + f * FRAME_MS,
            18.0,
            8060 + f as u32,
            "IncStep2.exe",
        ));
        let s = series(
            &dir,
            RES_BASE,
            RES_BASE + f * FRAME_MS - 1,
            FRAME_MS,
            RES_BASE,
            &["cpu".into()],
        );
        assert_eq!(s.ts.len(), f as usize);
    }
    assert_eq!(
        index::HIST_FULL_READS.with(|c| c.get()),
        1,
        "5s tail appends must update V5TailOverlay incrementally without re-reading .hist"
    );

    drop(rec);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn changing_recording_options_does_not_wait_on_stalled_background_worker() {
    let dir = temp_dir("configure-nonblocking");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());

    for f in 0..180i64 {
        rec.record(&sample_at(RES_BASE + f * FRAME_MS, 10.0, 9000, "Cfg.exe"));
    }
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);
    // Queue the seal of chunk 0 (`0..180`), then record 3 frames into `.tail1` and change options.
    for f in 180..=183i64 {
        rec.record(&sample_at(RES_BASE + f * FRAME_MS, 11.0, 9000, "Cfg.exe"));
    }
    let new_opts = Recording {
        processes: 40,
        ..Recording::default()
    };
    rec.configure(new_opts);

    rec.record(&sample_at(
        RES_BASE + 184 * FRAME_MS,
        12.0,
        9001,
        "CfgNew.exe",
    ));
    assert!(
        !dog.fired(),
        "configure() and the next frame must not wait for the held worker"
    );

    gate.open();
    rec.wait_background_idle_for_test();
    rec.stop(false);
    drop(rec);
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();

    assert_eq!(frames(&dir, RES_BASE, RES_BASE + 185 * FRAME_MS), 185);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stop_retains_live_open_day_and_samples_until_background_close_completes() {
    let dir = temp_dir("stop-keeps-live-during-close");
    let hist = day_path(&dir, RES_DAY);
    let mut rec = HistoryRecorder::new(dir.clone());

    // Record 180 frames so the background worker is active (`Async` mode), wait for chunk 0 to
    // finish, then hold the close's final seal and inspect `live(&dir)` from a reader thread.
    for f in 0..=182i64 {
        rec.record(&sample_at(
            RES_BASE + f * FRAME_MS,
            30.0,
            9100,
            "StopLive.exe",
        ));
    }
    rec.wait_background_idle_for_test();

    // The close waits for the held worker as long as the reader needs.
    writer::set_close_wait_for_test(Some(DETACHED_WAIT));
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    let dir_reader = dir.clone();
    let reader = std::thread::spawn(move || {
        gate.wait_entered(1);
        let l = live(&dir_reader);
        gate.open();
        (l.open_day, l.samples.len())
    });

    rec.stop(false);
    writer::set_close_wait_for_test(None);
    let (mid_stop_open_day, mid_stop_samples) = reader.join().unwrap();
    drop(rec);

    assert_eq!(
        mid_stop_open_day,
        Some(RES_DAY),
        "open_day must stay published during stop() close wait so FCB refresh remains active"
    );
    assert!(
        mid_stop_samples > 0,
        "recent live samples must stay published until close_with_stop_marker finishes"
    );
    assert!(
        live(&dir).open_day.is_none() && live(&dir).samples.is_empty(),
        "live state must clear once stop() completes"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn directory_generation_eviction_and_partial_hist_checks_never_serve_stale_cache() {
    // 1. The seal breakdown has functions of its own (feature `seal-breakdown`): paths in
    // `recent_memory` that once asked for it are plain paths now.
    assert!(recent_memory(Path::new("__argus_seal_breakdown__")).is_none());
    assert!(recent_memory(Path::new("__argus_seal_breakdown_reset__")).is_none());

    // 2. Evicting beyond capacity in `record_dir_generation_in` evicts only the single oldest
    // directory and monotonically advances generation counters without resetting to 0 (tested on
    // an isolated table so parallel sibling tests' `INDEXES` entries are not evicted mid-assert).
    let mut local_gens = std::collections::HashMap::new();
    let local_counter = std::sync::atomic::AtomicU64::new(1);
    let first_dir = PathBuf::from("dir-0");
    let (g0, ev0) = index::record_dir_generation_in(&mut local_gens, &local_counter, 8, &first_dir);
    assert_eq!((g0, ev0), (1, None));
    for i in 1..20 {
        let (gi, evi) = index::record_dir_generation_in(
            &mut local_gens,
            &local_counter,
            8,
            Path::new(&format!("dir-{i}")),
        );
        assert_eq!(gi, (i + 1) as u64);
        if i >= 8 {
            assert_eq!(evi, Some(PathBuf::from(format!("dir-{}", i - 8))));
        }
    }
    assert_eq!(local_gens.len(), 8);
    assert!(!local_gens.values().any(|&g| g == 0));

    let dir = temp_dir("gen-eviction-and-partial-hist");
    let hist = day_path(&dir, RES_DAY);
    {
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.record(&sample_at(RES_BASE, 10.0, 9200, "Part.exe"));
        rec.record(&sample_at(RES_BASE + FRAME_MS, 12.0, 9200, "Part.exe"));
    }
    let s_initial = series(
        &dir,
        RES_BASE,
        RES_BASE + 3 * FRAME_MS,
        FRAME_MS,
        RES_BASE,
        &["cpu".into()],
    );
    assert_eq!(s_initial.ts.len(), 2);

    // 3. Usage fallback estimate ignores 5-byte standby `.tail1` files when no unsealed overlay exists.
    let _ = fs::remove_file(hist.with_extension("measure"));
    let u_clean = usage(&dir);
    fs::write(hist.with_extension("tail1"), v5::V5_TAIL_MAGIC).unwrap();
    let u_with_standby = usage(&dir);
    assert_eq!(
        u_with_standby.estimate.bytes_per_day, u_clean.estimate.bytes_per_day,
        "5-byte header-only standby .tail1 must not skew fallback daily byte estimate"
    );
    let _ = fs::remove_file(hist.with_extension("tail1"));

    // 4. Simulate reader racing with an in-progress `.hist` append: file length is already the
    // final size, but trailing packet bytes are temporarily zeroed (incomplete write), then filled
    // in with the same `(len, modified)`. `hist_fully_valid()` makes the cache scan again.
    let mut rec2 = HistoryRecorder::new(dir.clone());
    rec2.record(&sample_at(RES_BASE + 2 * FRAME_MS, 14.0, 9200, "Part.exe"));
    rec2.record(&sample_at(RES_BASE + 3 * FRAME_MS, 16.0, 9200, "Part.exe"));
    drop(rec2);

    let full_bytes = fs::read(&hist).unwrap();
    let orig_mtime = fs::metadata(&hist).unwrap().modified().unwrap();
    let mut half_written = full_bytes.clone();
    // Corrupt the trailing bytes (stop marker + final frame packet) to simulate
    // a mid-write before the final bytes land, keeping len + mtime identical.
    // A sealed chunk now ends with a signature packet (~130 bytes), so wipe far
    // enough back to also destroy the last real frame packet, not just the
    // signature.
    let n = half_written.len();
    let wipe = 256.min(n.saturating_sub(5));
    for b in &mut half_written[n - wipe..n] {
        *b = 0;
    }
    {
        let f = fs::OpenOptions::new().write(true).open(&hist).unwrap();
        use std::io::Write;
        (&f).write_all(&half_written).unwrap();
        f.set_modified(orig_mtime).unwrap();
    }
    forget(&dir);
    let s_partial = series(
        &dir,
        RES_BASE,
        RES_BASE + 5 * FRAME_MS,
        FRAME_MS,
        RES_BASE,
        &["cpu".into()],
    );
    assert!(
        s_partial.ts.len() < 4,
        "torn trailing packet must not decode yet (got {})",
        s_partial.ts.len()
    );

    // Finish writing the real bytes, keeping the same `(len, modified)`.
    {
        let f = fs::OpenOptions::new().write(true).open(&hist).unwrap();
        use std::io::Write;
        (&f).write_all(&full_bytes).unwrap();
        f.set_modified(orig_mtime).unwrap();
    }
    // Without `forget(&dir)`, the next query notices `base.valid < len` and scans the rest.
    let s_completed = series(
        &dir,
        RES_BASE,
        RES_BASE + 5 * FRAME_MS,
        FRAME_MS,
        RES_BASE,
        &["cpu".into()],
    );
    assert_eq!(
        s_completed.ts.len(),
        4,
        "cache must not stay stuck on partial scan when base.valid < len"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn degraded_mode_frames_and_abandoned_worker_errors_do_not_block_sampler() {
    let dir = temp_dir("degraded-nonblocking-and-abandoned-err");
    let hist = day_path(&dir, RES_DAY);

    // Block `.tail` by placing a directory at `YYYY-MM-DD.tail`, forcing degraded mode (`tail_disabled`).
    fs::create_dir_all(hist.with_extension("tail")).unwrap();

    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&sample_at(RES_BASE, 10.0, 9300, "Deg.exe"));
    rec.record(&sample_at(RES_BASE + FRAME_MS, 11.0, 9300, "Deg.exe"));

    // Hold the worker and verify degraded frame submission does not wait for it.
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Degraded);
    let dog = gate.watchdog(WATCHDOG);
    for f in 2..=6i64 {
        rec.record(&sample_at(RES_BASE + f * FRAME_MS, 12.0, 9300, "Deg.exe"));
    }
    gate.wait_entered(1);

    // Stop while held so the close gives up after its budget (`abandoned = true`), then let
    // the detached worker drain.
    writer::set_close_wait_for_test(Some(GIVE_UP));
    rec.stop(false);
    writer::set_close_wait_for_test(None);
    assert!(
        !dog.fired(),
        "degraded frames and the close must not wait for the held worker"
    );
    gate.open();
    drop(rec);
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();

    assert_eq!(frames(&dir, RES_BASE, RES_BASE + 7 * FRAME_MS), 7);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn compressed_staging_and_lazy_sidecars_preserve_short_and_sealed_chunks() {
    let dir_short = temp_dir("lz-stage-short-day");
    {
        let mut rec = HistoryRecorder::new(dir_short.clone());
        // 1-second samples across 5 frames (`< 12` close threshold -> unsealed `visit_v5_lz_chunk_frames`).
        for sec in 0..25i64 {
            rec.record(&sample_at(
                RES_BASE + sec * 1000,
                10.0 + (sec % 5) as f32,
                9400 + (sec as u32 % 3),
                "ShortStage.exe",
            ));
        }
    }
    assert_eq!(frames(&dir_short, RES_BASE, RES_BASE + 30_000), 5);
    assert!(
        !table(&dir_short, RES_BASE, RES_BASE + 30_000, "cpu", 10)
            .processes
            .is_empty()
    );
    let _ = fs::remove_dir_all(&dir_short);

    let dir_sealed = temp_dir("lz-stage-sealed-day");
    {
        let mut rec = HistoryRecorder::new(dir_sealed.clone());
        // Record 1-second samples initially to exercise `warm_background_tail`, then 5s steps past 180 frames.
        for sec in 0..15i64 {
            rec.record(&sample_at(
                RES_BASE + sec * 1000,
                25.0,
                9500,
                "SealedStage.exe",
            ));
        }
        for f in 3..186i64 {
            rec.record(&sample_at(
                RES_BASE + f * FRAME_MS,
                25.0 + (f % 7) as f32,
                9500 + (f as u32 % 4),
                "SealedStage.exe",
            ));
        }
    }
    assert_eq!(
        frames(&dir_sealed, RES_BASE, RES_BASE + 190 * FRAME_MS),
        186
    );
    let tbl_before = table(&dir_sealed, RES_BASE, RES_BASE + 190 * FRAME_MS, "cpu", 24);
    assert_eq!(tbl_before.processes.len(), 4);
    assert!(frame(&dir_sealed, RES_BASE + 90 * FRAME_MS).is_some());
    let _ = fs::remove_dir_all(&dir_sealed);
}

#[test]
fn sliding_window_parallel_table_matches_single_day_folding_across_eight_days() {
    let dir = temp_dir("sliding-parallel-table-8d");
    let start_day = RES_DAY - 10;
    for d in 0..8i64 {
        let day_ts = (start_day + d) * DAY_MS + 3_600_000;
        let mut rec = HistoryRecorder::new(dir.clone());
        for f in 0..16i64 {
            rec.record(&sample_at(
                day_ts + f * FRAME_MS,
                15.0 + d as f32,
                9600 + (f as u32 % 3),
                "MultiDayFold.exe",
            ));
        }
    }
    let range_lo = start_day * DAY_MS + 3_602_500;
    let range_hi = (start_day + 7) * DAY_MS + 3_677_500;
    let multi = table(&dir, range_lo, range_hi, "cpu", 97);
    assert_eq!(multi.processes.len(), 3);

    // Sum per-day `recorded` across individual single-day queries (which take the sequential path)
    // and verify exact total `recorded` duration and process count parity.
    let mut seq_recorded = 0i64;
    for d in 0..8i64 {
        let d_lo = ((start_day + d) * DAY_MS).max(range_lo);
        let d_hi = (((start_day + d + 1) * DAY_MS) - 1).min(range_hi);
        let sub = table(&dir, d_lo, d_hi, "cpu", 16);
        seq_recorded += sub.recorded;
    }
    assert_eq!(multi.recorded, seq_recorded);
    let _ = fs::remove_dir_all(&dir);
}

/// A crash leaves frames past the last process summary: the reopen replays them from the
/// `.tail`, and no summary covers them. The hour packet later compacted from that hour's
/// summaries must leave them to the table, which then counts what it counts without `.roll`.
#[test]
fn hour_summary_compacted_after_a_crash_leaves_the_replayed_frames_to_the_table() {
    const MINUTE: i64 = 60_000;
    let record = |rec: &mut HistoryRecorder, from: i64, to: i64| {
        for ts in (from..to).step_by(FRAME_MS as usize) {
            rec.record(&sample_at(ts, 10.0, 7700, "Contoso.exe"));
        }
    };
    let src = temp_dir("hour-summary-crash-src");
    let mut rec = HistoryRecorder::new(src.clone());
    // 01:00 to 01:20: the first quarter's summary is written at 01:15; the frames since are in
    // a `.tail` only.
    record(&mut rec, RES_BASE, RES_BASE + 20 * MINUTE);
    rec.wait_background_idle_for_test();
    let dir = temp_dir("hour-summary-crash");
    copy_day_files(&src, &dir); // a crash at 01:20
    drop(rec);
    let _ = fs::remove_dir_all(&src);

    // Restarted at 01:25, recording into the next hour: the hour's summaries are compacted.
    let mut rec = HistoryRecorder::new(dir.clone());
    record(&mut rec, RES_BASE + 25 * MINUTE, RES_BASE + 65 * MINUTE);
    drop(rec);

    let (from, to) = (RES_BASE, RES_BASE + 60 * MINUTE);
    let roll_path = day_path(&dir, RES_DAY).with_extension("roll");
    forget(&dir);
    let idx = index(&day_path(&dir, RES_DAY)).unwrap();
    let rolls = fs::read(&roll_path).unwrap();
    assert!(
        table::parse_valid_v5_rolls(&rolls, &idx)
            .iter()
            .any(|&(a, b, _, _)| a >= from && b <= to && b - a > PROCESS_ROLL_MS),
        "the hour's summaries since the restart are compacted"
    );
    let with_summaries = table(&dir, from, to, "cpu", 1);
    fs::remove_file(&roll_path).unwrap();
    forget(&dir);
    let from_frames = table(&dir, from, to, "cpu", 1);
    assert_eq!(with_summaries.recorded, from_frames.recorded);
    assert_eq!(
        serde_json::to_value(&with_summaries).unwrap(),
        serde_json::to_value(&from_frames).unwrap()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_blocked_tail_name_records_straight_to_the_day_without_losing_frames() {
    // A directory at `YYYY-MM-DD.tail` makes opening `.tail` fail on every frame. Recording
    // neither stops nor loses frames: it writes straight to `.hist` and `.proc` instead.
    let dir = temp_dir("blocked-tail-degrades");
    let path = day_path(&dir, RES_DAY);
    let tail_dir_blocker = path.with_extension("tail");
    fs::create_dir_all(&tail_dir_blocker).unwrap();

    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..15i64 {
        for sec in 0..5i64 {
            rec.record(&snap_with_procs(
                RES_BASE + (f * 5 + sec) * 1000,
                30.0 + f as f32,
                vec![rich_proc(88, "Resilient.exe", 6.0, 28 << 20, 400, 2048)],
            ));
        }
    }
    rec.stop(false);
    assert!(
        write_failure(&dir).is_none(),
        ".tail open failure must degrade cleanly without marking history failing"
    );
    drop(rec);
    forget(&dir);

    let r = range(&dir).expect("all 15 frames must be recorded despite blocked .tail");
    assert_eq!(r, (RES_BASE, RES_BASE + 14 * FRAME_MS));
    let f14 = frame(&dir, RES_BASE + 14 * FRAME_MS + 1000).unwrap();
    assert!(f14.processes.iter().any(|p| p.name == "Resilient.exe"));

    let _ = fs::remove_dir_all(&tail_dir_blocker);
    let _ = fs::remove_dir_all(&dir);
}
