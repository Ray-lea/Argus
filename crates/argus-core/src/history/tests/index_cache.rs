//! The process-wide cache of day indexes and decoded curves follows the files: a warm index
//! sees frames appended to a `.tail` and files broken or replaced on disk, a growing tail is
//! read without reading `.hist` again, a query decodes each chunk once, and the idle sweep
//! reclaims decoded system minutes.

use super::*;
use crate::hardware::{DiskInfo, DiskStats};
use std::sync::Arc;

const DAY: i64 = 20_750;
/// 01:00:00 of `DAY`.
const BASE: i64 = DAY * DAY_MS + 3_600_000;
/// Midnight at the start of `DAY`.
const DAY_START: i64 = DAY * DAY_MS;

#[test]
fn a_warm_index_sees_frames_appended_to_the_tail_in_every_query() {
    let dir = temp_dir("cache-tail-appends");
    let observer_dir = temp_dir("cache-tail-appends-observer");

    // A reader in another process (such as the MCP server) has no `Live` buffer: copies of the
    // files in `observer_dir` stand for it. `dir` itself is checked as well.
    let sync_to_observer = |src: &Path, dst: &Path| {
        for e in fs::read_dir(src).unwrap().flatten() {
            let name = e.file_name();
            if name == ".argus-history-maintenance.lock" {
                continue;
            }
            if e.file_type().unwrap().is_file() {
                fs::copy(e.path(), dst.join(name)).unwrap();
            }
        }
    };

    let make_disk = || DiskStats {
        info: Arc::new(DiskInfo {
            index: 0,
            model: "Contoso NVMe".into(),
            history_id: "CONTOSO_NVME_0".into(),
            size: 512 << 30,
            ..Default::default()
        }),
        active: Some(33.0),
        temperature: Some(44.0),
        ..Default::default()
    };

    let mut rec = HistoryRecorder::new(dir.clone());
    // 2 frames (`[0..5s)` and `[5..10s)`), unsealed in `.tail`.
    for i in 0..11i64 {
        let mut s = snap_with_procs(
            BASE + i * 1000,
            20.0,
            vec![rich_proc(11, "Alpha.exe", 5.0, 10 << 20, 300, 1024)],
        );
        s.hardware.disks.push(make_disk());
        rec.record(&s);
    }
    let hist_len_1 = fs::metadata(day_path(&dir, DAY)).unwrap().len();
    let tail_len_1 = fs::metadata(day_path(&dir, DAY).with_extension("tail"))
        .unwrap()
        .len();
    assert!(tail_len_1 > 5);

    sync_to_observer(&dir, &observer_dir);

    // Warm the `INDEXES` cache of `observer_dir` with every kind of query.
    let r1 = range(&observer_dir).expect("observer must see initial .tail frames");
    assert_eq!(r1, (BASE, BASE + FRAME_MS));
    let t1 = table(&observer_dir, BASE, BASE + 10 * FRAME_MS, "cpu", 4);
    assert_eq!(t1.recorded, 2 * FRAME_MS);
    let s1 = series(
        &observer_dir,
        BASE,
        BASE + 6 * FRAME_MS,
        FRAME_MS,
        BASE,
        &["cpu".into()],
    );
    assert_eq!(
        s1.series["cpu"].mean.iter().filter(|v| v.is_some()).count(),
        2
    );
    let _ = channels(&observer_dir, 0, i64::MAX);
    let _ = events(&observer_dir, BASE, BASE + 30 * MINUTE_MS);

    // 3 more frames (`[10..15s)`, `[15..20s)`, `[20..25s)`) with a new process `Beta.exe`, still
    // unsealed (`.hist` keeps its length).
    for i in 11..26i64 {
        let mut s = snap_with_procs(
            BASE + i * 1000,
            95.0,
            vec![
                rich_proc(11, "Alpha.exe", 5.0, 10 << 20, 300, 1024),
                rich_proc(22, "Beta.exe", 42.0, 64 << 20, 1500, 8192),
            ],
        );
        s.hardware.disks.push(make_disk());
        rec.record(&s);
    }
    let hist_len_2 = fs::metadata(day_path(&dir, DAY)).unwrap().len();
    let tail_len_2 = fs::metadata(day_path(&dir, DAY).with_extension("tail"))
        .unwrap()
        .len();
    assert_eq!(hist_len_2, hist_len_1, ".hist must still be unsealed");
    assert!(tail_len_2 > tail_len_1, ".tail must have grown");

    sync_to_observer(&dir, &observer_dir);

    // Without `forget()`, the warm cache notices that the `.tail` changed.
    let r2 = range(&observer_dir).unwrap();
    assert_eq!(r2, (BASE, BASE + 4 * FRAME_MS));
    let f4 = frame(&observer_dir, BASE + 4 * FRAME_MS + 1000)
        .expect("frame() must see newly appended .tail frame without cache flush");
    assert!(f4.processes.iter().any(|p| p.name == "Beta.exe"));
    let t2 = table(&observer_dir, BASE, BASE + 10 * FRAME_MS, "cpu", 4);
    assert_eq!(t2.recorded, 5 * FRAME_MS);
    assert!(t2.processes.iter().any(|p| p.name == "Beta.exe"));
    let ch2 = channels(&observer_dir, BASE + 2 * FRAME_MS, BASE + 5 * FRAME_MS);
    assert!(
        ch2.iter()
            .any(|c| c.group == "disk" && c.last >= BASE + 4 * FRAME_MS),
        "channels() must see updated last timestamp from newly appended .tail frames"
    );
    let s2 = series(
        &observer_dir,
        BASE,
        BASE + 6 * FRAME_MS,
        FRAME_MS,
        BASE,
        &["cpu".into()],
    );
    assert_eq!(
        s2.series["cpu"].mean.iter().filter(|v| v.is_some()).count(),
        5,
        "short-window series() fast path must see all 5 .tail frames"
    );

    // `dir` itself, read through the 10 minutes of live samples, sees them too.
    let f4_live = frame(&dir, BASE + 4 * FRAME_MS + 1000).unwrap();
    assert!(f4_live.processes.iter().any(|p| p.name == "Beta.exe"));

    drop(rec);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&observer_dir);
}

#[test]
fn a_cached_day_notices_files_broken_or_replaced_on_disk() {
    let dir = temp_dir("cache-replaced-files");
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..=4 {
        rec.record(&snapshot(
            DAY_START + i * FRAME_MS,
            15.0,
            vec![proc(88, "cached.exe", 5.0, 4 << 20)],
        ));
    }
    drop(rec);

    assert_eq!(
        frame(&dir, DAY_START).unwrap().processes[0].name,
        "cached.exe"
    );
    let path = day_path(&dir, DAY);
    let _ = fs::remove_file(path.with_extension("roll"));
    fs::write(path.with_extension("proc"), [0xff, 0x00]).unwrap();
    let tbl = table(&dir, DAY_START, DAY_START + 4 * FRAME_MS, "cpu", 1);
    assert_eq!(tbl.recorded, 4 * FRAME_MS);

    let dir2 = temp_dir("cache-replaced-files-src");
    let mut rec2 = HistoryRecorder::new(dir2.clone());
    rec2.record(&snapshot(
        DAY_START,
        77.0,
        vec![proc(99, "replaced.exe", 12.0, 8 << 20)],
    ));
    rec2.record(&snapshot(
        DAY_START + FRAME_MS,
        77.0,
        vec![proc(99, "replaced.exe", 12.0, 8 << 20)],
    ));
    drop(rec2);
    let path2 = day_path(&dir2, DAY);
    for ext in ["hist", "proc", "idx", "roll"] {
        let src_p = path2.with_extension(ext);
        let dst_p = path.with_extension(ext);
        if src_p.exists() {
            fs::copy(&src_p, &dst_p).unwrap();
        } else {
            let _ = fs::remove_file(&dst_p);
        }
    }
    assert_eq!(
        frame(&dir, DAY_START).unwrap().processes[0].name,
        "replaced.exe"
    );
    let _ = fs::remove_dir_all(dir2);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn queries_read_a_growing_tail_incrementally_and_decode_each_chunk_once() {
    let dir = temp_dir("cache-decode-once");
    let mut rec = HistoryRecorder::new(dir.clone());

    // 1. Frames go to `.tail` (unsealed) and are read through `index(&hist)` directly, as a
    // reader in another process does: frames appended to `.tail` never make it read `.hist`
    // again.
    let hist = day_path(&dir, DAY);
    for f in 0..4i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            25.0 + f as f32,
            vec![proc(
                4100 + f as u32,
                &format!("TailApp_{f}.exe"),
                3.0,
                24 << 20,
            )],
        ));
    }
    forget(&dir);
    index::HIST_FULL_READS.with(|c| c.set(0));
    let idx_a = index::index(&hist).unwrap();
    assert_eq!(idx_a.frame_len(), 3);
    assert_eq!(index::HIST_FULL_READS.with(|c| c.get()), 1);

    // Append 3 more frames into `.tail` (still unsealed) with newly spawned programs/instances.
    for f in 4..7i64 {
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            40.0 + f as f32,
            vec![proc(
                4100 + f as u32,
                &format!("TailApp_{f}.exe"),
                5.0,
                36 << 20,
            )],
        ));
    }
    let idx_b = index::index(&hist).unwrap();
    assert_eq!(
        idx_b.frame_len(),
        6,
        "incremental .tail cache must see all 6 frames"
    );
    assert_eq!(
        index::HIST_FULL_READS.with(|c| c.get()),
        1,
        "appending frames to .tail must update INDEXES incrementally without re-reading .hist"
    );

    // 2. Two full sealed chunks and more (frames 0..=365), closed cleanly: `frame()` decodes one chunk, not
    // 24, and `events()` decodes each sealed chunk at most once, not 12 times.
    for f in 7..=365i64 {
        let cpu = if (120..240).contains(&f) { 92.0 } else { 20.0 };
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            cpu,
            vec![proc(4200, "HeavyWorker.exe", cpu * 0.8, 64 << 20)],
        ));
    }
    drop(rec);
    forget(&dir);

    reading::V5_CHUNK_DECODES.with(|c| c.set(0));
    let probed = frame(&dir, BASE + 90 * FRAME_MS + 1_200).unwrap();
    let frame_decodes = reading::V5_CHUNK_DECODES.with(|c| c.get());
    assert_eq!(probed.ts, BASE + 90 * FRAME_MS);
    assert_eq!(
        frame_decodes, 1,
        "frame() must decode only the 1 winning sealed chunk instead of ~24, got {frame_decodes}"
    );

    let chunk_count = index::index(&hist).unwrap().v5_chunks.len();
    reading::V5_CHUNK_DECODES.with(|c| c.set(0));
    let ev = events(&dir, BASE, BASE + 366 * FRAME_MS).unwrap();
    assert!(!ev.events.is_empty(), "92% CPU run must trigger CPU event");
    let event_decodes = reading::V5_CHUNK_DECODES.with(|c| c.get());
    assert!(
        event_decodes <= chunk_count,
        "events::scan_day must decode each chunk at most once ({event_decodes} <= {chunk_count})"
    );

    // 3. Five more days: `usage()` reads them one after another and `table()` in batches.
    for d_off in 1..=5i64 {
        let mut r = HistoryRecorder::new(dir.clone());
        let b = (DAY + d_off) * DAY_MS + 3_600_000;
        for f in 0..4i64 {
            r.record(&snap_with_procs(
                b + f * FRAME_MS,
                18.0,
                vec![proc(5000 + d_off as u32, "MultiDay.exe", 4.0, 32 << 20)],
            ));
        }
    }
    forget(&dir);
    let u = usage(&dir);
    assert_eq!(u.days, 6);
    let tbl = table(&dir, BASE, (DAY + 6) * DAY_MS, "cpu", 24);
    assert!(tbl.processes.iter().any(|p| p.name == "MultiDay.exe"));

    let _ = fs::remove_dir_all(&dir);
}

/// A `.tail` may declare an instance again: the replay checks the repeat against the first
/// declaration and goes on. The writer does not repeat one (an instance is declared with the
/// first frame that has it, and a reopen replays and deletes the tails), but a tail that does
/// must read as the replay reads it, also when the instance was written out earlier in the
/// same read of the tail, and also when the tail is read in steps.
#[test]
fn an_instance_declared_again_in_a_tail_reads_as_the_replay_reads_it() {
    let src = temp_dir("cache-redeclared-src");
    let snap = temp_dir("cache-redeclared-snap");
    let mut rec = HistoryRecorder::new(src.clone());
    let alpha = || rich_proc(100, "Contoso.exe", 4.0, 32 << 20, 400, 2048);
    let beta = || rich_proc(200, "Fabrikam.exe", 2.0, 16 << 20, 800, 1024);
    // `Fabrikam.exe` joins at frame 1; the sample of frame 6 leaves frames 0..=5 in the tail.
    for f in 0..=6i64 {
        let procs = if f == 0 {
            vec![alpha()]
        } else {
            vec![alpha(), beta()]
        };
        rec.record(&snap_with_procs(
            BASE + f * FRAME_MS,
            10.0 + f as f32,
            procs,
        ));
    }
    rec.wait_background_idle_for_test();
    copy_day_files(&src, &snap);
    drop(rec);

    let snap_path = day_path(&snap, DAY);
    let (tail_ext, tail) = ["tail", "tail1"]
        .into_iter()
        .map(|ext| {
            (
                ext,
                fs::read(snap_path.with_extension(ext)).unwrap_or_default(),
            )
        })
        .find(|(_, bytes)| bytes.len() > v5::V5_TAIL_MAGIC.len())
        .expect("frames 0..=5 are in a tail");
    let mut packets = Vec::new();
    let mut rest = &tail[v5::V5_TAIL_MAGIC.len()..];
    while let Some((tag, _, total)) = v5::next_v5_packet(rest) {
        packets.push((tag, &rest[..total]));
        rest = &rest[total..];
    }
    assert!(rest.is_empty());
    let frame_at: Vec<usize> = (0..packets.len())
        .filter(|&i| packets[i].0 == v5::V5_TAIL_FRAME)
        .collect();
    assert_eq!(frame_at.len(), 6);
    // Both instances declared again after frame 1, the first frame `Fabrikam.exe` is in:
    // `Contoso.exe` was written out by frame 0, `Fabrikam.exe` by frame 1.
    let declarations: Vec<&[u8]> = packets[..frame_at[1]]
        .iter()
        .filter(|(tag, _)| *tag == v5::V5_INSTANCE)
        .map(|&(_, p)| p)
        .collect();
    assert_eq!(declarations.len(), 2);
    let mut tail_again = v5::V5_TAIL_MAGIC.to_vec();
    for (i, (_, p)) in packets.iter().enumerate() {
        tail_again.extend_from_slice(p);
        if i == frame_at[1] {
            declarations
                .iter()
                .for_each(|d| tail_again.extend_from_slice(d));
        }
    }
    // The first step of a read in steps ends after frame 0.
    let first_step = v5::V5_TAIL_MAGIC.len()
        + packets[..=frame_at[0]]
            .iter()
            .map(|(_, p)| p.len())
            .sum::<usize>();

    // The day as the snapshot holds it, with `tail_bytes` as its only tail.
    let day_with = |tag: &str, tail_bytes: Option<&[u8]>| {
        let d = temp_dir(tag);
        copy_day_files(&snap, &d);
        let p = day_path(&d, DAY);
        for ext in ["tail", "tail1"] {
            let _ = fs::remove_file(p.with_extension(ext));
        }
        if let Some(bytes) = tail_bytes {
            fs::write(p.with_extension(tail_ext), bytes).unwrap();
        }
        forget(&d);
        d
    };
    let read = |d: &Path| {
        let s = series(
            d,
            BASE,
            BASE + 5 * FRAME_MS,
            FRAME_MS,
            BASE,
            &["cpu".into()],
        );
        let last = frame(d, BASE + 5 * FRAME_MS).map(|f| (f.ts, f.processes.len()));
        (s.ts, s.series["cpu"].mean.clone(), last)
    };

    // The replay (a reopen) of the tail: the reference.
    let replayed = day_with("cache-redeclared-replayed", Some(&tail_again));
    drop(open_day(&replayed, DAY).unwrap());
    forget(&replayed);
    let want = read(&replayed);
    assert_eq!(want.0.len(), 6);
    assert_eq!(want.2, Some((BASE + 5 * FRAME_MS, 2)));

    // The tail read in two steps, the second taking the declarations again: the reader of a
    // day whose tail grew since it was last read.
    let base_dir = day_with("cache-redeclared-base", None);
    let base = index::index(&day_path(&base_dir, DAY)).unwrap();
    assert_eq!(base.frame_len(), 0);
    let g = usize::from(tail_ext == "tail1");
    let mut inc = v5::V5TailIncremental::new(g, base.clone());
    let magic = v5::V5_TAIL_MAGIC.len();
    let first = inc
        .append_slice(&base.ids, &tail_again[magic..first_step])
        .unwrap();
    assert_eq!(first.frame_len(), 1);
    let stepped = inc
        .append_slice(&base.ids, &tail_again[first_step..])
        .unwrap();
    assert_eq!(
        (stepped.frame_len(), inc.file_pos),
        (want.0.len(), tail_again.len()),
        "a read in steps must take the whole tail"
    );

    // The tail read whole by the incremental reader, as a cold read of the day does.
    let cold = day_with("cache-redeclared-cold", Some(&tail_again));
    let cold_idx = index::index(&day_path(&cold, DAY)).unwrap();
    assert_eq!(
        read(&cold),
        want,
        "a cold read of the tail ({} frames) must give the frames of its replay",
        cold_idx.frame_len()
    );
    let overlay = |idx: &Index| {
        let ov = idx.tail_overlay.as_ref().unwrap();
        (ov.hist_slice().to_vec(), ov.proc_slice().to_vec())
    };
    assert!(overlay(&stepped) == overlay(&cold_idx));

    for d in [src, snap, replayed, cold, base_dir] {
        let _ = fs::remove_dir_all(d);
    }
}

#[test]
fn the_incremental_tail_reader_keeps_no_encoder_tables() {
    // A reader keeps one per cached day: it decodes, so it carries no `CausalLzEncoder` hash
    // tables.
    assert!(
        std::mem::size_of::<v5::V5TailIncremental>() < 2048,
        "V5TailIncremental struct size unexpectedly large: {} B",
        std::mem::size_of::<v5::V5TailIncremental>()
    );
}

#[test]
fn the_idle_sweep_reclaims_decoded_system_minutes() {
    let dir = temp_dir("cache-sweep-decoded");
    let base = (DAY + 2) * DAY_MS + 7_200_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..24i64 {
        rec.record(&snapshot(
            base + f * FRAME_MS,
            20.0 + (f % 9) as f32,
            vec![proc(401, "ContosoApp.exe", 5.0, 32 << 20)],
        ));
    }
    drop(rec);
    forget(&dir);

    let keys = vec!["cpu".to_string(), "memUsed".to_string()];
    // A cold and a warm `v5` query return the same series.
    let s_v5_cold = series(&dir, base, base + 2 * MINUTE_MS, 10_000, base, &keys);
    let s_v5_warm = series(&dir, base, base + 2 * MINUTE_MS, 10_000, base, &keys);
    assert_eq!(s_v5_cold.ts, s_v5_warm.ts);
    assert_eq!(s_v5_cold.series["cpu"].mean, s_v5_warm.series["cpu"].mean);

    // Merged to `v6`: the cold query keeps the decoded minutes, the warm one gives the same
    // series, and the idle sweep reclaims them. Queries repeat while tests running alongside
    // hold the cache (a `forget` generation bump or a failed `try_lock`).
    minute::merge(&dir, DAY + 2, 20).unwrap();
    forget(&dir);
    assert_eq!(Index::cached_decoded_sys_bytes_for_dir(&dir), 0);
    let mut s_v6_cold = series(&dir, base, base + 2 * MINUTE_MS, 10_000, base, &keys);
    let mut after_cold = Index::cached_decoded_sys_bytes_for_dir(&dir);
    for _ in 0..50 {
        if after_cold > 0 {
            break;
        }
        s_v6_cold = series(&dir, base, base + 2 * MINUTE_MS, 10_000, base, &keys);
        after_cold = Index::cached_decoded_sys_bytes_for_dir(&dir);
    }
    assert!(
        after_cold > 0,
        "merged v6 series query must cache decoded system minute bands"
    );
    let s_v6_warm = series(&dir, base, base + 2 * MINUTE_MS, 10_000, base, &keys);
    assert_eq!(s_v6_cold.ts, s_v6_warm.ts);
    assert_eq!(s_v6_cold.series["cpu"].mean, s_v6_warm.series["cpu"].mean);

    let idle =
        std::time::Instant::now() + index::INDEX_IDLE_TTL + std::time::Duration::from_secs(1);
    let give_up = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while Index::cached_decoded_sys_bytes_for_dir(&dir) > 0 && std::time::Instant::now() < give_up {
        index::sweep_index_cache_in_at(&dir, idle);
        std::thread::yield_now();
    }
    assert_eq!(
        Index::cached_decoded_sys_bytes_for_dir(&dir),
        0,
        "sweep_index_cache must reclaim cached decoded v6 system minute bands"
    );

    let _ = fs::remove_dir_all(&dir);
}
