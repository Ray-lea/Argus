//! What a frame adds to the day's summaries: the program counts of its last sample, and its
//! share of the quarter's process summary, which the sealing worker writes from packet rows.
//! A summary that fails to write is kept for the next write, and the table counts each span
//! once: a quarter summary left after the hour summary and repeated summaries are ignored and
//! cut on reopen.

use super::*;
use summaries::DenseRoll;

const FS_DAY: i64 = 20_813;
/// 01:00:00 of `FS_DAY`, a quarter-hour boundary.
const FS_BASE: i64 = FS_DAY * DAY_MS + 3_600_000;

#[test]
fn program_counts_fold_case_and_keep_the_busiest_by_name() {
    let dir = temp_dir("fs-program-counts");
    let names = [
        "Code.exe",
        "code.EXE",
        "CODE.exe",
        "b.exe",
        "b.exe",
        "a.exe",
        "A.EXE",
        "Ünï.exe",
        "üNÏ.exe",
        "m6.exe",
        "m1.exe",
        "M2.exe",
        "m4.exe",
        "m3.exe",
        "m5.exe",
    ];
    let procs: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| proc(1_000 + i as u32, name, 1.0, 16 << 20))
        .collect();
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&snapshot(FS_BASE, 10.0, procs.clone()));
    rec.record(&snapshot(FS_BASE + FRAME_MS, 10.0, procs));
    drop(rec);
    forget(&dir);
    let f = frame(&dir, FS_BASE).expect("the first frame");
    let got: Vec<(&str, u32)> = f
        .programs
        .iter()
        .map(|p| (p.name.as_str(), p.count))
        .collect();
    // Spelled as first seen; the most processes first, then by name with case set aside.
    assert_eq!(
        got,
        [
            ("Code.exe", 3),
            ("a.exe", 2),
            ("b.exe", 2),
            ("Ünï.exe", 2),
            ("m1.exe", 1),
            ("M2.exe", 1),
            ("m3.exe", 1),
            ("m4.exe", 1),
        ]
    );
    assert_eq!(f.program_count, 10);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_process_summary_written_from_its_rows_matches_the_streamed_packet() {
    let mut roll = DenseRoll::default();
    roll.first = FS_BASE;
    for f in 0..3i64 {
        let ts = FS_BASE + f * FRAME_MS;
        roll.recorded += FRAME_MS;
        roll.end = ts + FRAME_MS;
        roll.reserve_first_frame(4, 41);
        for id in [2usize, 3, 7, 40] {
            if f == 2 && id == 40 {
                continue;
            }
            let m = Metrics {
                cpu: 1.5 + id as f64 + f as f64,
                mem: (id as u64 + 1) << 20,
                io: 2_048.0 * f as f64,
                net: f64::NAN,
                disk_read: Some(512.0),
                disk_write: Some(0.0),
                ..Default::default()
            };
            roll.merge_obs(id, Totals::observation(m, ts, FRAME_MS));
        }
    }
    let rows = roll.totals_for_test();
    assert_eq!(rows.len(), 4);
    let mut streamed = Vec::new();
    v5::encode_v5_totals_iter(
        1,
        roll.first,
        roll.end,
        roll.recorded,
        rows.len(),
        rows,
        &mut streamed,
    );
    assert!(!streamed.is_empty());
    let mut written = Vec::new();
    let n = roll.into_raw().write_v5(1, &mut written).unwrap();
    assert_eq!(n as usize, written.len());
    assert_eq!(written, streamed);
}

#[test]
fn a_summary_that_fails_to_write_is_kept_for_the_next_write() {
    struct FailWriter;
    impl Write for FailWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("simulated disk full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("simulated disk full"))
        }
    }

    let mut roll = DenseRoll::default();
    roll.first = FS_BASE;
    roll.end = FS_BASE + FRAME_MS;
    roll.recorded = FRAME_MS;
    roll.merge_obs(
        0,
        Totals::observation(
            Metrics {
                cpu: 25.0,
                mem: 8 << 20,
                ..Default::default()
            },
            FS_BASE,
            FRAME_MS,
        ),
    );
    assert!(roll.write_v5(1, &mut FailWriter).is_err());
    assert_eq!(roll.recorded, FRAME_MS);

    let mut ok_buf = Vec::new();
    assert!(roll.write_v5(1, &mut ok_buf).unwrap() > 0);
    assert_eq!(roll.recorded, 0);
}

#[test]
fn a_quarter_summary_left_after_the_hour_summary_is_ignored_and_cut() {
    let dir = temp_dir("summaries-leftover-quarter");
    let path = day_path(&dir, FS_DAY);
    let roll_path = path.with_extension("roll");
    let hour_start = FS_BASE;

    // 4 quarter hours (720 frames) and 1 frame of the next hour, which compacts the hour.
    let mut rec = HistoryRecorder::new(dir.clone());
    let mut saved_q2_packet: Option<Vec<u8>> = None;
    for f in 0..=720i64 {
        let ts = hour_start + f * FRAME_MS;
        // A sample at the start of each 5 s slot and one 4 s later, so each frame spans 5 s.
        rec.record(&snap_with_procs(
            ts,
            20.0,
            vec![rich_proc(77, "HourlySvc.exe", 10.0, 20 << 20, 1000, 4096)],
        ));
        rec.record(&snap_with_procs(
            ts + 4000,
            20.0,
            vec![rich_proc(77, "HourlySvc.exe", 10.0, 20 << 20, 1000, 4096)],
        ));
        if f == 361 && saved_q2_packet.is_none() {
            // Grab a valid `tag = 1` 15m roll packet from `.roll` before hour compaction replaces it
            // (the worker writes it in the background: wait until it has caught up).
            rec.wait_background_idle_for_test();
            if let Ok(rb) = fs::read(&roll_path)
                && rb.starts_with(v5::V5_ROLL_MAGIC)
            {
                let mut sl = &rb[5..];
                while let Some((tag, _, total)) = v5::next_v5_packet(sl) {
                    if tag == 1 {
                        saved_q2_packet = Some(sl[..total].to_vec());
                    }
                    sl = &sl[total..];
                }
            }
        }
    }
    drop(rec);
    forget(&dir);

    let baseline_tbl = table(&dir, hour_start, hour_start + 3_600_000, "cpu", 4);
    assert_eq!(baseline_tbl.recorded, 3_600_000);

    // A crash between `write_all` (the hour packet, `tag = 2`) and `set_len` leaves a valid
    // quarter packet (`tag = 1`) after the hour packet.
    let leftover = saved_q2_packet.expect("must have captured a 15m roll packet");
    let clean_roll_len = fs::metadata(&roll_path).unwrap().len();
    {
        let mut rb = fs::read(&roll_path).unwrap();
        assert!(rb.starts_with(v5::V5_ROLL_MAGIC));
        rb.extend_from_slice(&leftover);
        fs::write(&roll_path, &rb).unwrap();
    }
    forget(&dir);

    let after_tbl = table(&dir, hour_start, hour_start + 3_600_000, "cpu", 4);
    assert_eq!(
        after_tbl.recorded, 3_600_000,
        "table() must reject leftover overlapping 15m packet after 1h roll"
    );

    // `open_day` cuts the leftover quarter packet.
    let _df = open_day(&dir, FS_DAY).unwrap();
    drop(_df);
    assert!(
        fs::metadata(&roll_path).unwrap().len() <= clean_roll_len,
        "open_day must truncate leftover post-compaction 15m packet"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn repeated_summaries_count_once_and_are_cut_on_reopen() {
    let dir = temp_dir("summaries-repeated");
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..=2 {
        rec.record(&snapshot(
            FS_BASE + i * FRAME_MS,
            10.0,
            vec![proc(11, "once.exe", 20.0, 4 << 20)],
        ));
    }
    drop(rec);

    let path = day_path(&dir, FS_DAY);
    let roll_path = path.with_extension("roll");
    let orig_roll = fs::read(&roll_path).unwrap();
    assert!(orig_roll.starts_with(v5::V5_ROLL_MAGIC));
    let mut dup_roll = orig_roll.clone();
    for _ in 0..5 {
        dup_roll.extend_from_slice(&orig_roll[v5::V5_ROLL_MAGIC.len()..]);
    }
    fs::write(&roll_path, &dup_roll).unwrap();
    forget(&dir);

    let tbl = table(&dir, FS_BASE, FS_BASE + ROLL_MS, "cpu", 1);
    assert_eq!(tbl.recorded, 3 * FRAME_MS);
    drop(open_day(&dir, FS_DAY).unwrap());
    assert_eq!(fs::read(&roll_path).unwrap().len(), orig_roll.len());
    let _ = fs::remove_dir_all(dir);
}
