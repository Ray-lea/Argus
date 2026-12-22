//! The index of a day's chunks: the `.idx` checkpoints load to what a full scan of `.hist`
//! finds, a system summary between two frames keeps them in one chunk, and the scan stops at a
//! keyframe older than the one before or at a chunk claiming more frames than a chunk holds.

use super::*;
use crate::hardware::{DiskInfo, DiskStats};
use crate::history::lz::CausalLzEncoder;
use crate::history::quant::put_uvar;
use std::sync::Arc;

const DAY: i64 = 20_760;
/// Midnight at the start of `DAY`.
const DAY_START: i64 = DAY * DAY_MS;

/// Loads the `.idx` checkpoints of `path` and checks they give what a full scan of `.hist` does.
fn assert_checkpoint_matches_full_scan(path: &Path, day: i64) {
    let bytes = fs::read(path).unwrap();
    let idx_file_len = fs::metadata(path.with_extension("idx"))
        .expect(".idx checkpoint file must exist after clean close")
        .len();
    assert!(
        idx_file_len > 5,
        ".idx must hold committed checkpoint block(s)"
    );

    let mut full = Index {
        day,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    full.scan_v5(&bytes[5..], u64::MAX, None);
    assert_eq!(full.valid, bytes.len(), "full scan must cover entire .hist");

    let mut cp = Index {
        day,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    let loaded_idx_bytes = cp.load_v5_checkpoints(path, bytes.len() as u64);
    assert_eq!(
        loaded_idx_bytes as u64, idx_file_len,
        "load_v5_checkpoints must consume the entire .idx checkpoint file"
    );
    assert_eq!(
        cp.valid,
        bytes.len(),
        "committed .idx checkpoint must cover 100% of .hist without falling back to scan_v5"
    );

    assert_eq!(cp.frame_len(), full.frame_len());
    assert_eq!(cp.proc_end, full.proc_end);
    assert_eq!(cp.process_bytes, full.process_bytes);
    assert_eq!(cp.boot, full.boot);
    assert_eq!(
        cp.first.map(|s| (s.ts, s.span, s.boot, s.awake, s.stop)),
        full.first.map(|s| (s.ts, s.span, s.boot, s.awake, s.stop))
    );
    assert_eq!(
        cp.last.map(|s| (s.ts, s.span, s.boot, s.awake, s.stop)),
        full.last.map(|s| (s.ts, s.span, s.boot, s.awake, s.stop))
    );
    assert_eq!(cp.gaps, full.gaps);
    assert_eq!(cp.programs, full.programs);
    assert_eq!(cp.ids, full.ids);
    assert_eq!(cp.catalog.rows, full.catalog.rows);
    assert_eq!(cp.labels, full.labels);
    assert_eq!(cp.masks, full.masks);
    assert_eq!(cp.summaries.len(), full.summaries.len());
    assert_eq!(cp.v5_chunks.len(), full.v5_chunks.len());
    for (ca, cb) in cp.v5_chunks.iter().zip(full.v5_chunks.iter()) {
        assert_eq!(
            (
                ca.hist_offset,
                ca.hist_end,
                ca.proc_offset,
                ca.proc_end,
                ca.first_frame,
                ca.first_ms,
                ca.count,
                &ca.custom_ms,
                ca.attestation,
            ),
            (
                cb.hist_offset,
                cb.hist_end,
                cb.proc_offset,
                cb.proc_end,
                cb.first_frame,
                cb.first_ms,
                cb.count,
                &cb.custom_ms,
                cb.attestation,
            )
        );
    }
}

#[test]
fn checkpoints_load_like_a_full_scan_of_sealed_degraded_and_sparse_days() {
    let base = DAY * DAY_MS + 3_300_000; // 00:55 -> crosses the 01:00 quarter-hour boundary.
    let churn_snap = |ts: i64, f: i64| -> Snapshot {
        let mut procs = Vec::with_capacity(8);
        for k in 0..4u32 {
            let mut p = proc(
                100 + k,
                &format!("ContosoCore{k}.exe"),
                1.5 + k as f32,
                (12 + u64::from(k)) << 20,
            );
            p.create_time = crate::identity::ProcessBirthMs::from_raw(1_000 + i64::from(k));
            procs.push(p);
        }
        for k in 0..3i64 {
            let pid = 20_000 + (f * 3 + k) as u32;
            let mut p = proc(
                pid,
                &format!("ContosoChurn{}.exe", (f / 7) * 3 + k),
                2.5 + k as f32,
                6 << 20,
            );
            p.create_time = crate::identity::ProcessBirthMs::from_raw(9_000 + f * 3 + k);
            procs.push(p);
        }
        let mut s = snapshot(ts, 12.0 + (f % 11) as f32, procs);
        if (30..75).contains(&f) {
            s.hardware.disks.push(DiskStats {
                info: Arc::new(DiskInfo {
                    index: 1,
                    model: "Contoso Portable SSD".into(),
                    history_id: "CONTOSO_PORTABLE_1".into(),
                    size: 128 << 30,
                    ..Default::default()
                }),
                active: Some(6.0 + (f % 4) as f32),
                ..Default::default()
            });
        }
        s
    };

    // 1. The sealed layout and the degraded frame-by-frame layout, across two sessions with
    // programs and instances appearing inside a chunk, a USB disk's channels coming and going,
    // and the quarter-hour `SYS_ROLL`.
    let dir_normal = temp_dir("index-checkpoints-sealed");
    let dir_degraded = temp_dir("index-checkpoints-degraded");
    let path_normal = day_path(&dir_normal, DAY);
    let path_degraded = day_path(&dir_degraded, DAY);
    fs::create_dir_all(path_degraded.with_extension("tail")).unwrap();

    for d in [&dir_normal, &dir_degraded] {
        let mut rec = HistoryRecorder::new(d.clone());
        for f in 0..95i64 {
            for sec in 0..5i64 {
                rec.record(&churn_snap(base + f * FRAME_MS + sec * 1_000, f));
            }
        }
        rec.stop(false);
        drop(rec);

        let mut rec2 = HistoryRecorder::new(d.clone());
        for f in 105..245i64 {
            for sec in 0..5i64 {
                rec2.record(&churn_snap(base + f * FRAME_MS + sec * 1_000, f));
            }
        }
        rec2.stop(false);
        drop(rec2);
    }

    assert_checkpoint_matches_full_scan(&path_normal, DAY);
    assert_checkpoint_matches_full_scan(&path_degraded, DAY);

    let dump_queries = |d: &Path| -> serde_json::Value {
        forget(d);
        let from = base;
        let to = base + 250 * FRAME_MS;
        let keys: Vec<String> = channels(d, from, to).into_iter().map(|c| c.key).collect();
        serde_json::json!({
            "range": range(d),
            "channels": channels(d, from, to),
            "table_full": table(d, from, to, "cpu", 6),
            "table_crop": table(d, from + 29 * FRAME_MS, from + 173 * FRAME_MS, "mem", 5),
            "series_5s": series(d, from, to, FRAME_MS, from, &keys),
            "series_60s": series(d, from, to, MINUTE_MS, from, &keys),
            "events": events(d, from, to),
            "f0": frame(d, from + 2_000),
            "f60": frame(d, from + 60 * FRAME_MS + 2_000),
            "f100_gap": frame(d, from + 100 * FRAME_MS),
            "f180": frame(d, from + 180 * FRAME_MS + 2_000),
        })
    };
    assert_eq!(
        dump_queries(&dir_normal),
        dump_queries(&dir_degraded),
        "degraded layout must read identically to normal sealed layout"
    );
    fs::remove_dir_all(path_degraded.with_extension("tail")).unwrap();
    minute::merge(&dir_normal, DAY, 20).unwrap();
    minute::merge(&dir_degraded, DAY, 20).unwrap();
    assert_eq!(
        dump_queries(&dir_normal),
        dump_queries(&dir_degraded),
        "merged v6 outputs of normal and degraded layouts must match identically"
    );

    // 2. Cadences of 10 s and 30 s off the 5 s grid, with a sleep gap inside the chunk: every
    // hole and partial span inside a chunk loads from the `.idx` checkpoints unchanged.
    for cadence in [10_000i64, 30_000] {
        let dir_cad = temp_dir(&format!("index-checkpoints-cadence-{cadence}"));
        let path_cad = day_path(&dir_cad, DAY);
        let mut rec = HistoryRecorder::new(dir_cad.clone());
        let start = DAY * DAY_MS + 7_200_000 + 1_234;
        for k in 0..160i64 {
            let extra_gap = if k >= 80 { 45_000 } else { 0 };
            rec.record(&churn_snap(start + k * cadence + extra_gap, k % 5));
        }
        rec.stop(false);
        drop(rec);

        assert_checkpoint_matches_full_scan(&path_cad, DAY);
        let _ = fs::remove_dir_all(&dir_cad);
    }

    let _ = fs::remove_dir_all(&dir_normal);
    let _ = fs::remove_dir_all(&dir_degraded);
}

#[test]
fn a_system_summary_between_frames_keeps_them_in_one_chunk() {
    let dir = temp_dir("index-summary-in-chunk");
    let path = day_path(&dir, DAY);
    let mut hist = MAGIC.to_vec();

    let mut sys_lz = CausalLzEncoder::default();
    let mut payload = Vec::new();
    let tag0 = v5::build_v5_hist_frame_payload(
        true,
        DAY_START,
        1_000,
        FRAME_MS,
        0,
        0,
        0,
        &mut sys_lz,
        &[],
        &mut payload,
    );
    v5::write_v5_packet(&mut hist, tag0, &payload);

    let mut sys_roll = SystemRoll::default();
    sys_roll.add(DAY_START, &[], 0.0);
    sys_roll.finish_v5(&Catalog::default(), &mut hist);

    payload.clear();
    let tag1 = v5::build_v5_hist_frame_payload(
        false,
        DAY_START + FRAME_MS,
        1_000 + FRAME_MS,
        FRAME_MS,
        DAY_START,
        1_000,
        0,
        &mut sys_lz,
        &[],
        &mut payload,
    );
    v5::write_v5_packet(&mut hist, tag1, &payload);
    fs::write(&path, &hist).unwrap();

    let mut cp = v5::V5Checkpoints::open_incremental(path.with_extension("idx"), &hist).unwrap();
    cp.commit().unwrap();
    drop(cp);

    let mut idx = Index {
        day: DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    idx.load_v5_checkpoints(&path, hist.len() as u64);
    assert_eq!(idx.v5_chunks.len(), 1);
    assert_eq!(idx.v5_chunks[0].count, 2);
    assert_eq!(idx.v5_frame_count, 2);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_keyframe_older_than_the_one_before_ends_the_scan() {
    let dir = temp_dir("index-out-of-order");
    let path = day_path(&dir, DAY);
    let mut hist = MAGIC.to_vec();
    let mut sys_lz = CausalLzEncoder::default();
    let mut payload = Vec::new();

    let t0 = v5::build_v5_hist_frame_payload(
        true,
        DAY_START + 20_000,
        20_000,
        FRAME_MS,
        0,
        0,
        0,
        &mut sys_lz,
        &[],
        &mut payload,
    );
    v5::write_v5_packet(&mut hist, t0, &payload);
    let good_len = hist.len();

    sys_lz.reset();
    payload.clear();
    let t1 = v5::build_v5_hist_frame_payload(
        true,
        DAY_START + 5_000,
        5_000,
        FRAME_MS,
        0,
        0,
        0,
        &mut sys_lz,
        &[],
        &mut payload,
    );
    v5::write_v5_packet(&mut hist, t1, &payload);
    fs::write(&path, &hist).unwrap();

    let idx = index(&path).unwrap();
    assert_eq!(idx.v5_chunks.len(), 1);
    assert_eq!(idx.v5_frame_count, 1);
    assert_eq!(idx.valid, good_len);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_chunk_claiming_too_many_frames_is_rejected() {
    let dir = temp_dir("index-bad-count");
    let path = day_path(&dir, DAY);
    let mut hist = MAGIC.to_vec();
    let mut bogus_sealed = Vec::new();
    put_uvar(&mut bogus_sealed, 50_000);
    put_uvar(&mut bogus_sealed, DAY_START as u64);
    put_uvar(&mut bogus_sealed, 1_000);
    put_uvar(&mut bogus_sealed, FRAME_MS as u64);
    bogus_sealed.push(1);
    put_uvar(&mut bogus_sealed, 0);
    v5::write_v5_packet(&mut hist, v5::V5_SEALED_CHUNK, &bogus_sealed);
    fs::write(&path, &hist).unwrap();

    let idx = index(&path).unwrap();
    assert!(idx.v5_chunks.is_empty());
    assert!(idx.frames.is_empty());
    assert!(frame(&dir, DAY_START).is_none());
    let _ = fs::remove_dir_all(dir);
}
