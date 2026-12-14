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
