//! Frames read back as they were recorded: slower cadences pack a quarter hour into one
//! chunk, a recording group turned off and on within a chunk leaves the other readings intact,
//! and process names keep their exact case through reopen, tables and merged minutes.

use super::*;

const DAY: i64 = 20_750;
/// Midnight at the start of `DAY`.
const DAY_START: i64 = DAY * DAY_MS;

#[test]
fn slower_cadences_seal_a_quarter_hour_into_one_chunk() {
    for (cadence_ms, expected_frames) in [(10_000i64, 90usize), (30_000i64, 30usize)] {
        let dir = temp_dir(&format!("frames-cadence-{cadence_ms}"));
        let path = day_path(&dir, DAY);
        let mut rec = HistoryRecorder::new(dir.clone());
        let start = DAY_START + 900_000; // The start of a quarter hour.
        for k in 0..=expected_frames {
            let ts = start + (k as i64) * cadence_ms;
            rec.record(&snap_with_procs(
                ts,
                15.0 + (k % 7) as f32,
                vec![rich_proc(42, "CadenceApp.exe", 3.5, 32 << 20, 250, 2048)],
            ));
        }
        drop(rec);
        forget(&dir);

        let idx = index(&path).unwrap();
        // The first 15 minutes (`expected_frames` frames) pack into one chunk; one frame
        // follows at the next quarter hour.
        assert!(
            idx.v5_chunks.len() <= 2,
            "cadence {cadence_ms}ms produced {} chunks instead of <= 2",
            idx.v5_chunks.len()
        );
        assert_eq!(usize::from(idx.v5_chunks[0].count), expected_frames);
        assert_eq!(idx.frame_len(), expected_frames + 1);

        let f_mid = frame(
            &dir,
            start + (expected_frames as i64 / 2) * cadence_ms + 1000,
        )
        .unwrap();
        assert!(f_mid.processes.iter().any(|p| p.name == "CadenceApp.exe"));

        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_recording_group_turned_off_and_on_within_a_chunk_keeps_the_other_readings() {
    let dir = temp_dir("frames-group-toggle");
    let mut rec = HistoryRecorder::new(dir.clone());

    let make_snap = |ts: i64, net_on: bool| {
        let mut p = proc(77, "steady.exe", 10.0, 8 << 20);
        p.net_sent = 64_000;
        p.threads = 16;
        p.handles = 320;
        let mut s = snapshot(ts, 12.0, vec![p]);
        s.process_network = net_on;
        s
    };

    rec.record(&make_snap(DAY_START, true));

    let off_groups = RecordGroups {
        process_network: false,
        process_gpu: false,
        ..Default::default()
    };
    rec.configure(Recording {
        groups: off_groups,
        ..Default::default()
    });
    rec.record(&make_snap(DAY_START + FRAME_MS, false));

    rec.configure(Recording::default());
    rec.record(&make_snap(DAY_START + 2 * FRAME_MS, true));
    rec.record(&make_snap(DAY_START + 3 * FRAME_MS, true));
    drop(rec);

    let f0 = frame(&dir, DAY_START).unwrap();
    assert!(f0.processes[0].net > 60_000.0);
    assert_eq!(f0.processes[0].threads, Some(16));
    assert_eq!(f0.processes[0].handles, Some(320));

    let f1 = frame(&dir, DAY_START + FRAME_MS).unwrap();
    assert!(f1.processes[0].net.is_nan());
    assert_eq!(f1.processes[0].threads, None);
    assert_eq!(f1.processes[0].handles, None);

    let f2 = frame(&dir, DAY_START + 2 * FRAME_MS).unwrap();
    assert!(
        f2.processes[0].net > 60_000.0,
        "predictor desynced net after re-enabling group: {:?}",
        f2.processes[0].net
    );
    assert_eq!(f2.processes[0].threads, Some(16));
    assert_eq!(f2.processes[0].handles, Some(320));

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn traffic_nobody_collected_is_unknown_rather_than_zero() {
    let dir = temp_dir("frames-uncollected-traffic");
    let mut rec = HistoryRecorder::new(dir.clone());
    for (slot, collected) in [false, true, false].into_iter().enumerate() {
        let mut p = proc(77, "steady.exe", 10.0, 8 << 20);
        p.net_received = if collected { 64_000 } else { 0 };
        let mut s = snapshot(DAY_START + slot as i64 * FRAME_MS, 12.0, vec![p]);
        s.process_network = collected;
        rec.record(&s);
    }
    drop(rec);

    let net = |slot: i64| {
        let frame = frame(&dir, DAY_START + slot * FRAME_MS).unwrap();
        assert!(frame.processes[0].cpu > 9.);
        frame.processes[0].net
    };
    assert!(net(0).is_nan());
    assert!(net(1) > 60_000.);
    assert!(net(2).is_nan());

    // A range without any collection has no total, and a mixed one the total
    // of what was collected.
    let total = |from: i64, to: i64| {
        let (from, to) = (DAY_START + from * FRAME_MS, DAY_START + to * FRAME_MS);
        table(&dir, from, to, "net", 1).processes[0].net
    };
    assert_eq!(total(0, 1), None);
    assert!(total(0, 3).unwrap() > 0);

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn process_names_keep_their_case_through_reopen_tables_and_merged_minutes() {
    let dir = temp_dir("frames-name-case");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&snapshot(
        DAY_START,
        10.0,
        vec![
            proc(100, "chrome.exe", 8.0, 16 << 20),
            proc(200, "Chrome.exe", 6.0, 16 << 20),
        ],
    ));
    rec.record(&snapshot(
        DAY_START + FRAME_MS,
        10.0,
        vec![
            proc(100, "chrome.exe", 8.0, 16 << 20),
            proc(200, "Chrome.exe", 6.0, 16 << 20),
        ],
    ));
    drop(rec);

    let mut rec2 = HistoryRecorder::new(dir.clone());
    rec2.record(&snapshot(
        DAY_START + 2 * FRAME_MS,
        10.0,
        vec![proc(300, "CHROME.EXE", 4.0, 16 << 20)],
    ));
    rec2.record(&snapshot(DAY_START + 3 * FRAME_MS, 10.0, Vec::new()));
    drop(rec2);

    let f0 = frame(&dir, DAY_START).unwrap();
    let names0: Vec<&str> = f0.processes.iter().map(|p| p.name.as_str()).collect();
    assert!(names0.contains(&"chrome.exe"), "got {names0:?}");
    assert!(names0.contains(&"Chrome.exe"), "got {names0:?}");
    assert_eq!(f0.programs.first().map(|p| p.count), Some(2));

    let f2 = frame(&dir, DAY_START + 2 * FRAME_MS).unwrap();
    assert_eq!(f2.processes[0].name, "CHROME.EXE");

    minute::merge(&dir, DAY, 20).unwrap();
    let fm = frame(&dir, DAY_START + 60_000).unwrap();
    let merged_names: Vec<&str> = fm.processes.iter().map(|p| p.name.as_str()).collect();
    assert!(
        merged_names.contains(&"chrome.exe"),
        "v6 got {merged_names:?}"
    );
    assert!(
        merged_names.contains(&"Chrome.exe"),
        "v6 got {merged_names:?}"
    );
    assert!(
        merged_names.contains(&"CHROME.EXE"),
        "v6 got {merged_names:?}"
    );

    let _ = fs::remove_dir_all(dir);
}

#[test]
fn disk_totals_do_not_extend_an_exited_process_to_the_end_of_the_frame() {
    let dir = temp_dir("disk-exit-in-frame");
    let start = DAY_START + FRAME_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    // One sample per second. Burst exits after the first sample.
    for second in 0..5 {
        let mut steady = rich_proc(42, "Steady.exe", 0., 1 << 20, 0, 8_000_000);
        steady.disk_read = Some(4_000_000);
        steady.disk_write = Some(4_000_000);
        let mut rows = vec![steady];
        if second == 0 {
            let mut burst = rich_proc(43, "Burst.exe", 0., 1 << 20, 0, 20_000_000);
            burst.disk_read = Some(8_000_000);
            burst.disk_write = Some(12_000_000);
            rows.push(burst);
        }
        rec.record(&snap_with_procs(start + second * 1000, 0., rows));
    }
    drop(rec);
    forget(&dir);
    let t = table_sorted(&dir, start, start + FRAME_MS, "disk", 1, TableSort::Disk);
    let _ = fs::remove_dir_all(dir);
    assert_eq!(t.recorded, FRAME_MS);
    assert_eq!(t.processes.len(), 2);
    let burst = t.processes.iter().find(|p| p.pid == 43).unwrap();
    assert_eq!(burst.disk_read, Some(8_000_000));
    assert_eq!(burst.disk_write, Some(12_000_000));
    assert_eq!(burst.disk, Some(20_000_000));
    assert_eq!(t.processes[0].pid, 42);
    assert_eq!(t.processes[0].disk, Some(40_000_000));
}

#[test]
fn disk_ranking_keeps_the_busiest_reader_even_when_other_processes_exit() {
    let dir = temp_dir("disk-short-worker-ranking");
    let mut rec = HistoryRecorder::new(dir.clone());
    for second in 0..5 {
        // Other processes take the CPU, memory and general I/O slots.
        let mut rows: Vec<_> = (1..=5)
            .map(|pid| {
                let mut p = proc(pid, "Other.exe", 2., 8 << 20);
                p.io_read = 30_000_000;
                p
            })
            .collect();
        rows.push(rich_proc(42, "Steady.exe", 0., 1024, 0, 8_000_000));
        if second == 0 {
            for pid in 43..46 {
                rows.push(rich_proc(pid, "Worker.exe", 0., 1024, 0, 20_000_000));
            }
        }
        rec.record(&snapshot(DAY_START + second * 1000, 10., rows));
    }
    drop(rec);
    forget(&dir);
    let t = table_sorted(
        &dir,
        DAY_START,
        DAY_START + FRAME_MS,
        "disk",
        1,
        TableSort::Disk,
    );
    let _ = fs::remove_dir_all(dir);
    assert_eq!(t.processes[0].pid, 42);
    assert_eq!(t.processes[0].disk, Some(40_000_000));
}

#[test]
fn present_process_with_unavailable_disk_counters_keeps_the_known_rate() {
    let dir = temp_dir("disk-missing-in-frame");
    let mut rec = HistoryRecorder::new(dir.clone());
    for second in 0..5 {
        let mut p = proc(42, "Steady.exe", 1., 1024);
        p.disk_read = (second == 0).then_some(8_000_000);
        rec.record(&snapshot(DAY_START + second * 1000, 1., vec![p]));
    }
    drop(rec);
    forget(&dir);
    let t = table(&dir, DAY_START, DAY_START + FRAME_MS, "disk", 1);
    let _ = fs::remove_dir_all(dir);
    assert_eq!(t.processes[0].disk_read, Some(40_000_000));
    assert_eq!(t.processes[0].disk_write, None);
}
