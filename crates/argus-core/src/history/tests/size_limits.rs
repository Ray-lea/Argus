//! Large inputs stay within the size caps: a process file past the cap stays readable, long
//! program names split into batches under the metadata cap, buffers shrink after a burst, and
//! a table across days folds them one by one.

use super::*;
use crate::history::quant::put_uvar;

const DAY: i64 = 20_740;
/// Midnight at the start of `DAY`.
const DAY_START: i64 = DAY * DAY_MS;

#[test]
fn a_process_file_past_the_size_cap_stays_readable_and_mergeable() {
    let dir = temp_dir("size-large-proc");
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..=5 {
        rec.record(&snapshot(
            DAY_START + i * FRAME_MS,
            20.0,
            vec![proc(9, "large_proc.exe", 12.0, 24 << 20)],
        ));
    }
    drop(rec);

    let path = day_path(&dir, DAY);
    let _ = fs::remove_file(path.with_extension("roll"));
    let proc_file = OpenOptions::new()
        .write(true)
        .open(path.with_extension("proc"))
        .unwrap();
    proc_file
        .set_len((MAX_FILE_BYTES as u64) + (2 << 20))
        .unwrap();
    drop(proc_file);
    forget(&dir);

    let f = frame(&dir, DAY_START).expect("frame should still decode with >128 MiB .proc");
    assert_eq!(f.processes[0].name, "large_proc.exe");
    let tbl = table(&dir, DAY_START, DAY_START + 5 * FRAME_MS, "cpu", 2);
    assert_eq!(tbl.processes.len(), 1);
    assert_eq!(tbl.processes[0].name, "large_proc.exe");

    minute::merge(&dir, DAY, 20).unwrap();
    let tbl_merged = table(&dir, DAY_START, DAY_START + 60_000, "cpu", 2);
    assert_eq!(tbl_merged.processes.len(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn long_program_names_split_into_batches_under_the_metadata_cap() {
    let dir = temp_dir("size-metadata-batches");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        processes: 0,
        ..Default::default()
    });
    let mut big_procs = Vec::with_capacity(64);
    for idx in 0..64u32 {
        let mut name = format!("prog_{idx:03}_");
        for k in 0..110u32 {
            let ch = (b'a' + (((idx * 31 + k * 17) % 26) as u8)) as char;
            let ch2 = (b'A' + (((idx * 13 + k * 29) % 26) as u8)) as char;
            let ch3 = (b'0' + (((idx * 7 + k * 11) % 10) as u8)) as char;
            name.push(ch);
            name.push(ch2);
            name.push(ch3);
            name.push('_');
        }
        name.push_str(".exe");
        big_procs.push(proc(1000 + idx, &name, 1.0 + (idx as f32) * 0.1, 4 << 20));
    }
    rec.record(&snapshot(DAY_START, 30.0, big_procs.clone()));
    rec.record(&snapshot(DAY_START + FRAME_MS, 31.0, big_procs));
    drop(rec);

    // Reopen must not hit `MAX_METADATA_BYTES` (`limited = true`) and must keep appending.
    let mut rec2 = HistoryRecorder::new(dir.clone());
    rec2.record(&snapshot(
        DAY_START + 2 * FRAME_MS,
        15.0,
        vec![proc(9999, "after.exe", 5.0, 8 << 20)],
    ));
    rec2.record(&snapshot(DAY_START + 3 * FRAME_MS, 15.0, Vec::new()));
    drop(rec2);

    let f0 = frame(&dir, DAY_START).unwrap();
    assert_eq!(f0.processes.len(), 64);
    let f2 = frame(&dir, DAY_START + 2 * FRAME_MS).unwrap();
    assert_eq!(f2.processes[0].name, "after.exe");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn predictor_and_checkpoint_buffers_shrink_after_a_burst() {
    let mut pred = v5::ChunkPredictor::default();
    pred.set_proc(
        50_000,
        v5::ProcState {
            cpu_q: 100,
            mem_q: 200,
            io_q: 0,
            net_q: v5::NONE_U32,
            disk_read_q: 0,
            disk_write_q: 0,
            threads: 4,
            handles: 50,
            power_q: 10,
            gpu_q: 0,
            gpu_mem_q: 0,
            gpu_shares: None,
        },
    );
    pred.reset();
    assert!(pred.proc_slot_capacity() <= 256);

    let dir = temp_dir("size-buffers-shrink");
    let idx_path = day_path(&dir, DAY).with_extension("idx");
    let mut cp = v5::V5Checkpoints::open_incremental(idx_path, MAGIC).unwrap();
    let mut burst = Vec::new();
    for k in 0..80u32 {
        let mut payload = Vec::new();
        put_uvar(&mut payload, u64::from(k));
        payload.extend(std::iter::repeat_n((k & 0xff) as u8, 500));
        v5::write_v5_packet(&mut burst, v5::V5_PRESENCE, &payload);
    }
    cp.capture_slice(&burst, false).unwrap();
    assert!(cp.pending_capacity() >= 40_000);
    cp.commit().unwrap();
    assert!(cp.pending_capacity() <= 32 * 1024);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_table_across_days_folds_them_one_by_one_and_keeps_every_process() {
    let dir = temp_dir("size-table-across-days");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        processes: 0,
        ..Default::default()
    });
    for d in 0..5i64 {
        let day_ts = (DAY + d) * DAY_MS;
        for f in 0..=6i64 {
            let procs: Vec<ProcessRow> = (0..20u32)
                .map(|p| {
                    proc(
                        200 + p,
                        &format!("svc_{p:02}.exe"),
                        1.5 + (p as f32) * 0.2,
                        8 << 20,
                    )
                })
                .collect();
            rec.record(&snapshot(day_ts + f * FRAME_MS, 22.0, procs));
        }
    }
    drop(rec);

    let from = DAY * DAY_MS;
    let to = (DAY + 4) * DAY_MS + 30_000;
    let tbl = table(&dir, from, to, "cpu", 96);
    assert_eq!(tbl.processes.len(), 20);
    let cropped = table(&dir, from + 2_000, to - 2_000, "cpu", 97);
    assert_eq!(cropped.processes.len(), 20);
    let _ = fs::remove_dir_all(dir);
}
