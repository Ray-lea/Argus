//! Reopening a day replays its `.tail` files into `.hist`: frames already sealed are
//! skipped, torn or half-sealed writes are rolled back and replayed, both tail generations are
//! read in order, and a tail that cannot be replayed but holds a new frame is kept aside as
//! `.bad`. A tail never unpacks past its budget, and a close that gives up keeps the tails.

use super::*;

const DAY: i64 = 20_750;
/// 01:00:00 of `DAY`.
const BASE: i64 = DAY * DAY_MS + 3_600_000;
/// Midnight at the start of `DAY`.
const DAY_START: i64 = DAY * DAY_MS;

#[test]
fn a_committed_overlapping_or_torn_tail_replays_only_its_new_frames() {
    let dir = temp_dir("replay-committed-tail");
    let path = day_path(&dir, DAY);
    let tail_path = path.with_extension("tail");

    // 1. Record 4 frames (unsealed in `.tail`), snapshot `.tail` bytes, then seal via `stop(false)`.
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..4i64 {
        for sec in 0..5i64 {
            rec.record(&snap_with_procs(
                BASE + (f * 5 + sec) * 1000,
                12.5 + f as f32,
                vec![
                    rich_proc(100, "Contoso.exe", 4.0, 32 << 20, 400, 2048),
                    rich_proc(200, "Fabrikam.exe", 2.0, 16 << 20, 800, 1024),
                ],
            ));
        }
    }
    // Flush frame 3 by advancing into frame 4's slot, grab `.tail` while frames 0..=3 are in `.tail`.
    rec.record(&snap_with_procs(
        BASE + 20_000,
        18.0,
        vec![rich_proc(100, "Contoso.exe", 5.0, 32 << 20, 400, 2048)],
    ));
    let saved_tail_4f = fs::read(&tail_path).expect("live .tail must exist before seal");
    assert!(saved_tail_4f.starts_with(v5::V5_TAIL_MAGIC));
    drop(rec); // Cleanly seals frames 0..=4 into `.hist` + `.proc` and removes `.tail`.
    assert!(!tail_path.exists());

    let sealed_hist_len = fs::metadata(&path).unwrap().len();

    // Case 1A: a power cut right after the `.hist` flush and before the `.tail` reset, with torn
    // bytes after the last packet of `.hist` (this once panicked or committed the garbage).
    {
        let mut hist_with_torn = fs::read(&path).unwrap();
        hist_with_torn.extend_from_slice(&[0x6f, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]);
        fs::write(&path, &hist_with_torn).unwrap();
        fs::write(&tail_path, &saved_tail_4f).unwrap();
    }

    // The reopen does not panic on `&bytes[..idx.valid]`: it cuts the torn bytes of `.hist` back
    // to `sealed_hist_len`, skips the duplicate dictionary packets and the frames before
    // `min_ts`, and removes `.tail`.
    {
        let _df = open_day(&dir, DAY).expect("open_day must succeed with stale duplicate .tail");
    }
    assert!(
        !tail_path.exists(),
        "cleanly superseded .tail should be removed"
    );
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        sealed_hist_len,
        "torn .hist tail must be truncated and no duplicate metadata appended"
    );

    // Case 1B: a `.tail` that starts with `CHANNEL`/`PRESENCE`/`PROGRAM`/`INSTANCE` packets the
    // day already has and the chunk-0 frames (IDs 0..1, frames 0..=3, sealed in `.hist`), followed
    // by a new chunk with a new program and instance (`Northwind.exe`, ID 2) and frames at or
    // after `recorded_until`.
    let dir2 = temp_dir("replay-committed-tail-src");
    let path2 = day_path(&dir2, DAY);
    let mut rec2 = HistoryRecorder::new(dir2.clone());
    for f in 0..4i64 {
        for sec in 0..5i64 {
            rec2.record(&snap_with_procs(
                BASE + (f * 5 + sec) * 1000,
                12.5 + f as f32,
                vec![
                    rich_proc(100, "Contoso.exe", 4.0, 32 << 20, 400, 2048),
                    rich_proc(200, "Fabrikam.exe", 2.0, 16 << 20, 800, 1024),
                ],
            ));
        }
    }
    // A gap of more than 60 s (`+90_000`) makes `rec2` seal chunk 0 and start chunk 1 in `.tail`.
    for f in 0..2i64 {
        for sec in 0..5i64 {
            rec2.record(&snap_with_procs(
                BASE + 90_000 + (f * 5 + sec) * 1000,
                15.0,
                vec![
                    rich_proc(100, "Contoso.exe", 4.0, 32 << 20, 400, 2048),
                    rich_proc(200, "Fabrikam.exe", 2.0, 16 << 20, 800, 1024),
                    rich_proc(300, "Northwind.exe", 7.5, 48 << 20, 600, 4096),
                ],
            ));
        }
    }
    rec2.record(&snap_with_procs(BASE + 100_000, 15.0, Vec::new()));
    let chunk1_tail = fs::read(path2.with_extension("tail1"))
        .ok()
        .filter(|b| b.len() > v5::V5_TAIL_MAGIC.len())
        .unwrap_or_else(|| fs::read(path2.with_extension("tail")).unwrap());
    drop(rec2);

    // `saved_tail_4f` (duplicate `CHANNEL`, `PRESENCE`, `PROGRAM 0..=1`, `INSTANCE 0..=1`, and
    // frames 0..=3 already in `dir`'s `.hist`) followed by `chunk1_tail[5..]` (`Northwind.exe`,
    // ID 2, and the new chunk).
    let mut overlap_tail = saved_tail_4f.clone();
    overlap_tail.extend_from_slice(&chunk1_tail[v5::V5_TAIL_MAGIC.len()..]);
    fs::write(&tail_path, &overlap_tail).unwrap();
    forget(&dir);
    {
        let _df = open_day(&dir, DAY).expect("overlapping .tail must replay only new chunk");
    }
    assert!(!tail_path.exists());
    forget(&dir);
    let f_new = frame(&dir, BASE + 95_000 + 1000).expect("replayed chunk-1 frame must be readable");
    assert!(
        f_new
            .processes
            .iter()
            .any(|p| p.name == "Northwind.exe" && p.pid == 300),
        "new dictionary entry from overlapping .tail must survive replay: {:?}",
        f_new.processes
    );

    // The recovered day merges into minutes.
    minute::merge(&dir, DAY, 20).expect("merge_day_v6 after .tail recovery must succeed");
    forget(&dir);
    let f_merged = frame(&dir, BASE + 95_000 + 1000).unwrap();
    assert!(f_merged.processes.iter().any(|p| p.name == "Northwind.exe"));

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn corrupt_or_overflowing_tails_are_deleted_or_kept_aside() {
    let dir = temp_dir("replay-corrupt-tail");
    let path = day_path(&dir, DAY);
    let tail_path = path.with_extension("tail");
    let bad_tail_path = path.with_extension("tail.bad");

    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..11 {
        rec.record(&snap_with_procs(
            BASE + i * 1000,
            20.0,
            vec![rich_proc(10, "Contoso.exe", 3.0, 8 << 20, 200, 1024)],
        ));
    }
    drop(rec);

    // 1. A `.tail` with a wrong magic and no complete new frame is deleted without degrading.
    let bad_magic = b"NOPE\x99corrupt-forensic-bytes".to_vec();
    fs::write(&tail_path, &bad_magic).unwrap();
    {
        let mut rec2 = HistoryRecorder::new(dir.clone());
        for i in 20..31 {
            rec2.record(&snap_with_procs(
                BASE + i * 1000,
                25.0,
                vec![rich_proc(10, "Contoso.exe", 6.0, 8 << 20, 200, 1024)],
            ));
        }
        drop(rec2);
    }
    assert!(
        !tail_path.exists() && !bad_tail_path.exists(),
        "corrupt-header .tail with no complete new frames must be deleted without degrading"
    );
    forget(&dir);
    assert!(
        frame(&dir, BASE + 20_000).is_some(),
        "recording must continue normally after deleting header-corrupt .tail"
    );

    // 2. A crafted `.tail` with a timestamp near `i64::MAX` (a clock outside the day) does not
    // overflow in debug builds: the tail is deleted, and the day still merges.
    let mut crafted = v5::V5_TAIL_MAGIC.to_vec();
    let mut bad_frame = vec![1u8, 253]; // kf=1, clock mode=253
    quant::put_svar(&mut bad_frame, i64::MAX - 7);
    quant::put_svar(&mut bad_frame, 5000);
    quant::put_uvar(&mut bad_frame, 5000);
    bad_frame.push(0); // empty lz frame
    v5::write_v5_packet(&mut crafted, v5::V5_TAIL_FRAME, &bad_frame);
    fs::write(&tail_path, &crafted).unwrap();
    forget(&dir);

    assert!(frame(&dir, BASE).is_some());
    let _df = open_day(&dir, DAY).expect("crafted overflow .tail must not fail open_day");
    drop(_df);
    assert!(!tail_path.exists());

    // 3. A rejected `.tail` that holds a complete new frame (`ts >= min_ts`) after an invalid
    // dictionary packet is kept aside as `.tail.bad`, so its data is not lost, and later
    // recording does not degrade.
    let unreplayable_with_new_frame = unreplayable_tail(BASE + 40_000);
    fs::write(&tail_path, &unreplayable_with_new_frame).unwrap();
    let _df2 = open_day(&dir, DAY).expect("quarantined .tail must not fail open_day");
    drop(_df2);
    assert!(
        !tail_path.exists() && fs::read(&bad_tail_path).unwrap() == unreplayable_with_new_frame,
        "un-replayable .tail containing complete new frame(s) must be quarantined to .tail.bad"
    );
    minute::merge(&dir, DAY, 20).expect("merge_day_v6 must succeed");
    // The quarantined copy stays with the merged day until retention removes the day.
    assert!(
        !tail_path.exists() && fs::read(&bad_tail_path).unwrap() == unreplayable_with_new_frame,
        "merging the day must keep the quarantined .tail.bad"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tails_without_new_frames_do_not_degrade_recording_and_a_short_replay_seals_whole() {
    let dir = temp_dir("replay-empty-tails");
    let base = BASE;
    let hist_path = day_path(&dir, DAY);
    let tail0 = hist_path.with_extension("tail");
    let tail1 = hist_path.with_extension("tail1");
    let bad0 = hist_path.with_extension("tail.bad");
    let bad1 = hist_path.with_extension("tail1.bad");

    // Record an initial sealed block (20 frames = 100s).
    {
        let mut rec = HistoryRecorder::new(dir.clone());
        for f in 0..=20i64 {
            rec.record(&snapshot(
                base + f * FRAME_MS,
                15.0 + (f % 7) as f32,
                vec![proc(301, "ContosoWorker.exe", 4.5, 48 << 20)],
            ));
        }
        drop(rec);
    }

    // 1. A zero-filled `.tail` (`[0; 5]`) and a `.tail1` of magic and zeros (`ARGT\x01\0\0\0\0`),
    // as a power loss leaves them, hold no complete frame at or after `min_ts`: the reopen
    // deletes both, and later recording does not degrade (it seals into `V5_SEALED_CHUNK`).
    fs::write(&tail0, [0u8; 5]).unwrap();
    fs::write(&tail1, b"ARGT\x01\0\0\0\0").unwrap();
    {
        let mut rec = HistoryRecorder::new(dir.clone());
        for f in 22..=42i64 {
            rec.record(&snapshot(
                base + f * FRAME_MS,
                22.0 + (f % 5) as f32,
                vec![proc(301, "ContosoWorker.exe", 5.5, 48 << 20)],
            ));
        }
        // Before the drop, `.tail` or `.tail1` is being written: the writer has not degraded.
        assert!(
            tail0.exists() || tail1.exists(),
            "writer must keep using .tail/.tail1 after deleting zero-filled power-loss tails"
        );
        drop(rec);
    }
    assert!(!tail0.exists() && !tail1.exists() && !bad0.exists() && !bad1.exists());
    forget(&dir);
    let idx = index::index(&hist_path).unwrap();
    assert_eq!(
        idx.v5_chunks.len(),
        2,
        "second session must produce a sealed columnar chunk, not degraded frames"
    );

    // 2. Torn first packet in `.tail` + already-committed (`ts < min_ts`) frame in `.tail1`:
    // capture a real active `.tail` with 4 new frames, truncate its first packet (`torn`),
    // and also test a `.tail1` holding only an old (`ts = base`) frame.
    let saved_short_tail = {
        let dir_src = temp_dir("replay-empty-tails-src");
        let hp_src = day_path(&dir_src, DAY);
        let mut rec = HistoryRecorder::new(dir_src.clone());
        for f in 0..=20i64 {
            rec.record(&snapshot(
                base + f * FRAME_MS,
                15.0 + (f % 7) as f32,
                vec![proc(301, "ContosoWorker.exe", 4.5, 48 << 20)],
            ));
        }
        drop(rec);
        let mut rec2 = HistoryRecorder::new(dir_src.clone());
        for f in 44..=48i64 {
            rec2.record(&snapshot(
                base + f * FRAME_MS,
                31.0,
                vec![proc(301, "ContosoWorker.exe", 7.0, 48 << 20)],
            ));
        }
        // Copy the live `.tail` (4 committed frames: 44..=47) before the clean close.
        let live_tail = if hp_src.with_extension("tail").exists() {
            fs::read(hp_src.with_extension("tail")).unwrap()
        } else {
            fs::read(hp_src.with_extension("tail1")).unwrap()
        };
        drop(rec2);
        let _ = fs::remove_dir_all(&dir_src);
        live_tail
    };
    assert!(saved_short_tail.len() > 24);
    // Truncate inside the very first packet so 0 complete packets remain (`torn first packet`).
    fs::write(&tail0, &saved_short_tail[..12]).unwrap();
    let mut old_only_tail1 = v5::V5_TAIL_MAGIC.to_vec();
    let mut old_frame = vec![1u8, 253];
    quant::put_svar(&mut old_frame, base); // already committed (`< min_ts`)
    quant::put_svar(&mut old_frame, base);
    quant::put_uvar(&mut old_frame, FRAME_MS as u64);
    old_frame.extend_from_slice(&[0, 0]);
    v5::write_v5_packet(&mut old_only_tail1, v5::V5_TAIL_FRAME, &old_frame);
    fs::write(&tail1, &old_only_tail1).unwrap();

    {
        let _df = open_day(&dir, DAY).unwrap();
    }
    assert!(
        !tail0.exists() && !tail1.exists() && !bad0.exists() && !bad1.exists(),
        "torn-first-packet .tail and stale-only .tail1 must both be deleted without quarantine"
    );

    // 3. An unreplayable `.tail1` with a complete new frame (`ts >= min_ts`) is kept aside as
    // `.tail1.bad`, and recording resumes at once with fresh `.tail` / `.tail1` (no degrading).
    let unreplayable_t1 = unreplayable_tail(base + 43 * FRAME_MS);
    fs::write(&tail1, &unreplayable_t1).unwrap();

    // `saved_short_tail` (4 frames, fewer than `V5_MIN_SEAL_ON_CLOSE = 12`) goes in `.tail`.
    // `open_day` replays it with `seal_threshold = 1` into one `V5_SEALED_CHUNK`, so a crash in
    // the middle of writing it to `.hist` rolls back whole instead of leaving half a sequence of
    // frame packets.
    let hist_len_before = fs::metadata(&hist_path).unwrap().len();
    fs::write(&tail0, &saved_short_tail).unwrap();
    {
        let _df = open_day(&dir, DAY).unwrap();
    }
    assert!(!tail0.exists() && !tail1.exists());
    assert_eq!(
        fs::read(&bad1).unwrap(),
        unreplayable_t1,
        ".tail1 with un-replayable new frame must be quarantined to .tail1.bad"
    );
    let hist_after = fs::read(&hist_path).unwrap();
    let mut appended = &hist_after[hist_len_before as usize..];
    let mut appended_tags = Vec::new();
    while let Some((tag, _, total)) = v5::next_v5_packet(appended) {
        appended_tags.push(tag);
        appended = &appended[total..];
    }
    assert!(
        appended_tags.contains(&v5::V5_SEALED_CHUNK)
            && !appended_tags.contains(&v5::V5_KEYFRAME)
            && !appended_tags.contains(&v5::V5_DELTA_FRAME),
        "short (<12 frames) tail replay must seal into a single CRC-protected V5_SEALED_CHUNK, got tags {appended_tags:?}"
    );
    forget(&dir);
    assert_eq!(index::index(&hist_path).unwrap().frame_len(), 46);

    // A power loss in the middle of replaying that short chunk (`.hist` 5 bytes short, `.tail`
    // not yet deleted): the next reopen replays all 4 frames.
    fs::OpenOptions::new()
        .write(true)
        .open(&hist_path)
        .unwrap()
        .set_len(hist_after.len() as u64 - 5)
        .unwrap();
    fs::write(&tail0, &saved_short_tail).unwrap();
    {
        let _df = open_day(&dir, DAY).unwrap();
    }
    forget(&dir);
    assert_eq!(
        index::index(&hist_path).unwrap().frame_len(),
        46,
        "mid-replay crash on <12-frame tail must recover all 46 frames on next reopen"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reopen_recovers_a_half_sealed_chunk_a_leftover_tail_and_both_tail_generations() {
    // Step 0: Capture two consecutive live `.tail` / `.tail1` generations (`0..180` and `180..195`)
    // plus the committed sealed `.hist` / `.proc` for chunk 0 (`0..180`).
    let src_dir = temp_dir("replay-generations-src");
    let src_hist = day_path(&src_dir, DAY);
    let mut rec = HistoryRecorder::new(src_dir.clone());

    // Frames `0..179`: 179 committed frames in `.tail` (generation 0), not yet sealed.
    for f in 0..179i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            10.0 + (f % 40) as f32,
            vec![proc(
                (1000 + (f % 30)) as u32,
                &format!("Worker{}.exe", f % 10),
                2.5,
                (32 + (f as u64 % 16)) << 20,
            )],
        ));
    }
    // The sample at `179 * 5 s` flushes frame 178. The one at `180 * 5 s` flushes frame 179, the
    // 180th (a quarter-hour boundary), and the chunk seals in the background. Holding the
    // worker's seal keeps the 180-frame `.tail` on disk long enough to copy it.
    let gate = writer::set_test_bg_gate(src_hist.clone(), writer::GatePoint::Seal);

    rec.record(&snap_with_procs(
        BASE + 179 * FRAME_MS,
        25.0,
        vec![proc(1099, "Boundary0.exe", 4.0, 48 << 20)],
    ));
    // Commits frame 179 to `.tail`, rotates to `.tail1` and queues `SealChunk`, which the gate
    // holds before it deletes `.tail`.
    rec.record(&snap_with_procs(
        BASE + 180 * FRAME_MS,
        26.0,
        vec![proc(2001, "ChunkTwoA.exe", 5.0, 64 << 20)],
    ));
    let tail_gen0_bytes = fs::read(src_hist.with_extension("tail"))
        .expect("old .tail must still exist while background seal is in-flight");

    // Frames `180..195`: 15 more frames into `.tail1`, with new programs and instances.
    for f in 181..=195i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            30.0 + (f % 20) as f32,
            vec![proc(
                (2000 + (f - 180)) as u32,
                &format!("ChunkTwo_{}.exe", f - 180),
                3.5,
                (50 + (f as u64 - 180)) << 20,
            )],
        ));
    }
    let tail_gen1_bytes = fs::read(src_hist.with_extension("tail1"))
        .expect("active .tail1 must hold frames 180..195");

    // Let the worker finish sealing chunk 0 (`0..180`).
    gate.open();
    rec.wait_background_idle_for_test();

    // A reader sees all 195 frames while `rec` is still open.
    forget(&src_dir);
    let live_s = series(
        &src_dir,
        BASE,
        BASE + 195 * FRAME_MS - 1,
        FRAME_MS,
        BASE,
        &["cpu".into()],
    );
    assert_eq!(
        live_s.ts.len(),
        195,
        "live reader across sealed + .tail1 must see 195 frames"
    );

    let sealed_chunk0_hist = fs::read(&src_hist).unwrap();
    let sealed_chunk0_proc = fs::read(src_hist.with_extension("proc")).unwrap();
    drop(rec);

    let expected_180: Vec<i64> = (0..180).map(|k| BASE + k * FRAME_MS).collect();
    let expected_195: Vec<i64> = (0..195).map(|k| BASE + k * FRAME_MS).collect();

    // Case 1: Half-written sealed chunk in `.hist` & `.proc` + `.tail` intact -> recovers all 180 frames.
    {
        let d1 = temp_dir("replay-half-sealed");
        let h1 = day_path(&d1, DAY);
        fs::write(&h1, &sealed_chunk0_hist[..sealed_chunk0_hist.len() - 19]).unwrap();
        fs::write(
            h1.with_extension("proc"),
            &sealed_chunk0_proc[..sealed_chunk0_proc.len() / 2],
        )
        .unwrap();
        fs::write(h1.with_extension("tail"), &tail_gen0_bytes).unwrap();

        drop(open_day(&d1, DAY).expect("open_day recovers half-written sealed chunk from .tail"));
        assert!(!h1.with_extension("tail").exists());
        forget(&d1);
        let s1 = series(
            &d1,
            BASE,
            BASE + 180 * FRAME_MS,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        assert_eq!(
            s1.ts, expected_180,
            "half-written chunk recovery must yield exact 180 frames"
        );
        assert_eq!(
            frame(&d1, BASE + 179 * FRAME_MS).unwrap().processes[0].name,
            "Boundary0.exe"
        );
        let _ = fs::remove_dir_all(&d1);
    }

    // Case 2: the sealed chunk committed to `.hist` and `.proc`, the old `.tail` not yet deleted:
    // no frame is replayed twice.
    {
        let d2 = temp_dir("replay-leftover-tail");
        let h2 = day_path(&d2, DAY);
        fs::write(&h2, &sealed_chunk0_hist).unwrap();
        fs::write(h2.with_extension("proc"), &sealed_chunk0_proc).unwrap();
        fs::write(h2.with_extension("tail"), &tail_gen0_bytes).unwrap();

        drop(open_day(&d2, DAY).expect("open_day deduplicates already-committed old .tail"));
        assert!(!h2.with_extension("tail").exists());
        forget(&d2);
        let s2 = series(
            &d2,
            BASE,
            BASE + 180 * FRAME_MS,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        assert_eq!(
            s2.ts, expected_180,
            "undeleted old .tail must produce zero duplicate frames"
        );
        let _ = fs::remove_dir_all(&d2);
    }

    // Case 3A and 3B: `.tail` and `.tail1` both present (with a torn `.hist`), in either order of
    // generations.
    for swap_gens in [false, true] {
        let d3 = temp_dir(if swap_gens {
            "replay-generations-swapped"
        } else {
            "replay-generations"
        });
        let h3 = day_path(&d3, DAY);
        // With `.hist` torn, chunk 0 (`0..180`) comes from the older tail and chunk 1
        // (`180..195`) from the newer one, after chunk 0's dictionary.
        fs::write(&h3, &sealed_chunk0_hist[..17]).unwrap();
        fs::write(h3.with_extension("proc"), &[] as &[u8]).unwrap();
        if swap_gens {
            // `.tail1` is older (`0..180`), `.tail` is newer (`180..195`).
            fs::write(h3.with_extension("tail1"), &tail_gen0_bytes).unwrap();
            fs::write(h3.with_extension("tail"), &tail_gen1_bytes).unwrap();
        } else {
            fs::write(h3.with_extension("tail"), &tail_gen0_bytes).unwrap();
            fs::write(h3.with_extension("tail1"), &tail_gen1_bytes).unwrap();
        }

        // A reader before `open_day` orders `.tail` and `.tail1` by time as well.
        forget(&d3);
        let s_pre = series(
            &d3,
            BASE,
            BASE + 195 * FRAME_MS,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        assert_eq!(
            s_pre.ts, expected_195,
            "dual-tail live overlay (swap={swap_gens}) must see all 195 frames"
        );

        drop(
            open_day(&d3, DAY)
                .expect("open_day recovers dual .tail + .tail1 in chronological order"),
        );
        assert!(!h3.with_extension("tail").exists());
        assert!(!h3.with_extension("tail1").exists());
        forget(&d3);
        let s_post = series(
            &d3,
            BASE,
            BASE + 195 * FRAME_MS,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        assert_eq!(
            s_post.ts, expected_195,
            "dual-tail open_day recovery (swap={swap_gens}) must yield exact 195 frames"
        );
        assert_eq!(
            frame(&d3, BASE + 194 * FRAME_MS).unwrap().processes[0].name,
            "ChunkTwo_14.exe"
        );
        let _ = fs::remove_dir_all(&d3);
    }

    let _ = fs::remove_dir_all(&src_dir);
}

#[test]
fn a_close_that_gives_up_keeps_the_tails_for_the_next_open() {
    let dir = temp_dir("replay-close-gives-up");
    let hist = day_path(&dir, DAY);
    let mut rec = HistoryRecorder::new(dir.clone());

    for f in 0..179i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            15.0,
            vec![proc(3001, "Steady.exe", 3.0, 40 << 20)],
        ));
    }

    // Hold `SealChunk` so `CloseDay` always hits its close wait budget; a close that waits for
    // the worker instead trips the watchdog.
    let gate = writer::set_test_bg_gate(hist.clone(), writer::GatePoint::Seal);
    let dog = gate.watchdog(WATCHDOG);

    for f in 179..=185i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            20.0,
            vec![proc(3002, "AfterSeal.exe", 4.0, 52 << 20)],
        ));
    }

    // The production budget (tests otherwise wait longer for closes).
    writer::set_close_wait_for_test(Some(Duration::from_secs(1)));
    rec.stop(false);
    writer::set_close_wait_for_test(None);
    assert!(
        !dog.fired(),
        "stop() must abandon the background wait after its budget"
    );

    // A copy of the directory as `stop()` returns, as if the process exited then: the seal
    // `SealChunk(0..180)` is still held and `CloseDay(180..185)` has not run yet.
    let killed_dir = temp_dir("replay-close-gives-up-killed");
    copy_day_files(&dir, &killed_dir);

    gate.open();
    drop(rec);
    files::await_pending_closes(&dir, DETACHED_WAIT).unwrap();

    // Both the copy taken at once (`killed_dir`) and the directory after the worker finished
    // (`dir`) keep `.tail`/`.tail1`, and `open_day` recovers all 186 frames from either.
    for check_dir in [&killed_dir, &dir] {
        let ch = day_path(check_dir, DAY);
        let listing: Vec<_> = fs::read_dir(check_dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|x| x.file_name()))
            .collect();
        assert!(
            ch.with_extension("tail1").exists() || ch.with_extension("tail").exists(),
            "abandoned close must preserve .tail/.tail1 on disk in {check_dir:?}; files={listing:?}"
        );
        drop(open_day(check_dir, DAY).expect("open_day recovers frames after 1s close timeout"));
        forget(check_dir);
        let s = series(
            check_dir,
            BASE,
            BASE + 186 * FRAME_MS - 1,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        assert_eq!(
            s.ts.len(),
            186,
            "all 186 frames (0..=185) must survive 1s close timeout + reopen"
        );
        assert_eq!(
            frame(check_dir, BASE + 185 * FRAME_MS).unwrap().processes[0].name,
            "AfterSeal.exe"
        );
    }

    let _ = fs::remove_dir_all(&killed_dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn reopen_cuts_a_damaged_trailing_process_frame() {
    let dir = temp_dir("replay-damaged-proc-frame");
    let mut rec = HistoryRecorder::new(dir.clone());
    // Record 2 frames (`< V5_MIN_SEAL_ON_CLOSE` so frames stay per-frame in `.hist` / `.proc`).
    for i in 0..=2 {
        rec.record(&snapshot(
            DAY_START + i * FRAME_MS,
            10.0 + i as f32,
            vec![proc(55, "victim.exe", 5.0 + i as f32, 8 << 20)],
        ));
    }
    drop(rec);

    let path = day_path(&dir, DAY);
    let mut proc_bytes = fs::read(path.with_extension("proc")).unwrap();
    assert!(proc_bytes.len() >= 6);
    let tail_start = proc_bytes.len() - 4;
    proc_bytes[tail_start..].fill(0xff);
    let last = proc_bytes.len() - 1;
    proc_bytes[last] &= 0x7f;
    proc_bytes[last] ^= 0x55;
    fs::write(path.with_extension("proc"), &proc_bytes).unwrap();
    forget(&dir);

    let mut rec2 = HistoryRecorder::new(dir.clone());
    rec2.record(&snapshot(
        DAY_START + 20_000,
        30.0,
        vec![proc(66, "fresh.exe", 7.0, 12 << 20)],
    ));
    rec2.record(&snapshot(DAY_START + 25_000, 30.0, Vec::new()));
    drop(rec2);

    let pts = series(
        &dir,
        DAY_START,
        DAY_START + 30_000,
        5_000,
        DAY_START,
        &["cpu".into()],
    );
    assert_eq!(
        pts.ts,
        vec![
            DAY_START,
            DAY_START + 5_000,
            DAY_START + 20_000,
            DAY_START + 25_000
        ]
    );
    assert_eq!(
        frame(&dir, DAY_START).unwrap().processes[0].name,
        "victim.exe"
    );
    assert_eq!(
        frame(&dir, DAY_START + 20_000).unwrap().processes[0].name,
        "fresh.exe"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_tail_that_unpacks_past_its_budget_stops_replaying() {
    // A crafted tiny `.tail` whose CausalLZ back-references would inflate past 16 MiB stops
    // within `MAX_TAIL_UNPACK_BYTES`, without a panic and without running out of memory.
    let dir = temp_dir("replay-unpack-budget");
    let path = day_path(&dir, DAY);
    let tail_path = path.with_extension("tail");

    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..6 {
        rec.record(&snap_with_procs(BASE + i * 1000, 10.0, Vec::new()));
    }
    drop(rec);

    // 4 frames of 6 MiB each: 24 MiB, more than the 16 MiB budget.
    let mut bomb_tail = v5::V5_TAIL_MAGIC.to_vec();
    let mut enc = lz::CausalLzEncoder::with_window_log(15);
    let six_mib_zeros = vec![0u8; 6 * 1024 * 1024];
    for k in 0..4i64 {
        let mut comb = Vec::with_capacity(six_mib_zeros.len() + 8);
        quant::put_uvar(&mut comb, 0); // slen = 0
        comb.extend_from_slice(&six_mib_zeros);
        let mut fpay = Vec::new();
        fpay.push(u8::from(k == 0));
        v5::put_clock_header(
            &mut fpay,
            k == 0,
            BASE + (k + 2) * FRAME_MS,
            (k + 2) * FRAME_MS,
            FRAME_MS,
            BASE + (k + 1) * FRAME_MS,
            (k + 1) * FRAME_MS,
        );
        enc.encode_frame(&comb, &mut fpay);
        v5::write_v5_packet(&mut bomb_tail, v5::V5_TAIL_FRAME, &fpay);
    }
    assert!(
        bomb_tail.len() < 128 * 1024,
        "compressed bomb tail is tiny: {} bytes",
        bomb_tail.len()
    );
    fs::write(&tail_path, &bomb_tail).unwrap();
    forget(&dir);

    let idx = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    let unpacked = v5::unpack_v5_tail_to_streams(&bomb_tail, &idx, 2, 1);
    assert!(
        unpacked.replayed_frames <= 2 && unpacked.discarded_bytes > 0,
        "unpack must stop at 16 MiB budget instead of unpacking 24 MiB (got {} frames)",
        unpacked.replayed_frames
    );

    let _ = fs::remove_dir_all(&dir);
}
