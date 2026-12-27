//! A Process Watch file of the old format (`ARGWCH01`) answers like the same points written in
//! the current one (`ARGWCH02`), and opening it upgrades it in place.

use super::*;
use crate::history::watch::{
    FILE_NAME as WATCH_FILE_NAME, LEGACY_FILE_NAME as WATCH_LEGACY_FILE_NAME, ProgramIdentity,
    SeriesQuery as WatchSeriesQuery, WatchPoint, WatchRecorder, WatchState,
};
use crate::identity::ProcessBirthMs;

#[test]
fn legacy_watch_files_answer_like_current_ones_and_upgrade_on_open() {
    use crate::history::watch::chunks::CompactPoint;
    use crate::history::watch::store::{
        Entry as WatchEntry, Metadata as WatchMeta, Store as WatchStore,
        write_legacy_v1_file_for_test,
    };

    let v1_dir = temp_dir("equiv-watch-v1");
    let v2_dir = temp_dir("equiv-watch-v2");
    let meta = WatchMeta {
        name: "contoso-worker.exe".into(),
        program: Some(ProgramIdentity {
            native_path: "\\Device\\HarddiskVolume3\\Contoso\\contoso-worker.exe".into(),
            display_path: "C:\\Contoso\\contoso-worker.exe".into(),
        }),
    };

    let now = unix_ms();
    let base_ts = now - 8_000_000;
    let mut rng = SplitMix64(0x7761_7463_685f_6571);
    let mut v1_entries = Vec::with_capacity(620);
    let mut v2_store = WatchStore::create(&v2_dir.join(WATCH_FILE_NAME), meta.clone()).unwrap();

    for i in 0..620usize {
        let ts = base_ts + (i as i64) * 5_000 + ((rng.next() % 91) as i64 - 45);
        let (pid, created) = if i < 450 {
            (4242u32, base_ts - 50_000)
        } else {
            (5353u32, base_ts + 450 * 5_000)
        };
        let r = rng.next();
        let point = if i == 140 || i == 141 {
            WatchPoint::marker(ts, WatchState::Gap)
        } else if i == 449 {
            WatchPoint::marker(ts, WatchState::Exited)
        } else {
            let mem = (32_000 + (r % 500)) * 4096 + if i % 29 == 0 { 73 } else { 0 };
            WatchPoint {
                ts,
                memory: Some(mem),
                commit: Some(mem + 8_000 * 4096),
                working_set: Some(mem + 12_000 * 4096),
                cpu: Some(if r.is_multiple_of(4) {
                    0.0
                } else {
                    ((r >> 8) % 85_000) as f32 / 1_000.0
                }),
                npu: None,
                gpu: Some(if r.is_multiple_of(5) {
                    0.0
                } else {
                    ((r >> 24) % 55_000) as f32 / 1_000.0
                }),
                gpu_memory: (i % 3 != 0).then_some(64 * 1_048_576 + (r % 16) * 4096),
                disk_read: Some(if r.is_multiple_of(3) {
                    0
                } else {
                    ((r >> 16) % 2048) * 4096
                }),
                disk_write: Some(((r >> 28) % 512) * 4096),
                io_read: Some(if r.is_multiple_of(2) {
                    0
                } else {
                    (r >> 12) % 8_000_000
                }),
                io_write: Some((r >> 20) % 1_500_000),
                net_received: (i % 2 == 0).then_some((r >> 32) % 6_000_000),
                net_sent: (i % 2 == 0).then_some((r >> 40) % 900_000),
                threads: Some(18 + (i as u32 % 9)),
                handles: Some(480 + (i as u32 % 40)),
                state: WatchState::Recording,
            }
        };
        v2_store.push(pid, created, &point).unwrap();
        v1_entries.push(WatchEntry {
            seq: (i + 1) as u64,
            pid,
            created,
            point: CompactPoint::from_watch_point(&point),
        });
    }
    v2_store.flush().unwrap();
    drop(v2_store);
    write_legacy_v1_file_for_test(&v1_dir.join(WATCH_LEGACY_FILE_NAME), &meta, &v1_entries)
        .unwrap();

    let watch_keys: Vec<String> = [
        "memory",
        "commit",
        "workingSet",
        "cpu",
        "gpu",
        "gpuMemory",
        "diskRead",
        "diskWrite",
        "ioRead",
        "ioWrite",
        "netReceived",
        "netSent",
        "threads",
        "handles",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();

    let watch_unit = |k: &str| match k {
        "memory" | "commit" | "workingSet" | "gpuMemory" => "bytes",
        "cpu" | "gpu" => "percent",
        "threads" | "handles" => "count",
        _ => "bytesPerSecond",
    };

    for (pid, created) in [
        (4242u32, base_ts - 50_000),
        (5353u32, base_ts + 450 * 5_000),
    ] {
        for (bucket, origin) in [(1_000i64, 0i64), (5_000, 0), (15_000, 5_000), (60_000, 0)] {
            let q = WatchSeriesQuery {
                pid,
                create_time: ProcessBirthMs::from_raw(created),
                from: base_ts - 10_000,
                to: now,
                bucket,
                origin,
                keys: watch_keys.clone(),
            };
            let s1 = WatchRecorder::query_series(&v1_dir, &q).unwrap();
            let s2 = WatchRecorder::query_series(&v2_dir, &q).unwrap();
            assert_eq!(s2.ts, s1.ts, "watch ts pid={pid} bucket={bucket}");
            assert_eq!(s2.span, s1.span, "watch span pid={pid} bucket={bucket}");
            assert_eq!(
                s2.sample, s1.sample,
                "watch sample pid={pid} bucket={bucket}"
            );
            assert_eq!(
                s2.settled, s1.settled,
                "watch settled pid={pid} bucket={bucket}"
            );
            assert_eq!(
                serde_json::to_value(&s2.gaps).unwrap(),
                serde_json::to_value(&s1.gaps).unwrap(),
                "watch gaps pid={pid} bucket={bucket}"
            );
            for k in &watch_keys {
                let unit = watch_unit(k);
                let c1 = &s1.series[k];
                let c2 = &s2.series[k];
                for idx in 0..c1.mean.len() {
                    assert_val_equiv(
                        &format!("watch/pid={pid}/b={bucket}/{k}/mean[{idx}]"),
                        unit,
                        c1.mean[idx],
                        c2.mean[idx],
                    );
                }
                for idx in 0..c1.low.len() {
                    assert_val_equiv(
                        &format!("watch/pid={pid}/b={bucket}/{k}/low[{idx}]"),
                        unit,
                        c1.low[idx],
                        c2.low[idx],
                    );
                    assert_val_equiv(
                        &format!("watch/pid={pid}/b={bucket}/{k}/high[{idx}]"),
                        unit,
                        c1.high[idx],
                        c2.high[idx],
                    );
                }
            }
        }
    }

    // Verify `WatchRecorder::open(v1_dir)` atomically upgrades `v1 -> v2` and preserves `WatchView`.
    let rec_upgraded = WatchRecorder::open(v1_dir.clone()).unwrap();
    let rec_native = WatchRecorder::open(v2_dir.clone()).unwrap();
    assert!(!v1_dir.join(WATCH_LEGACY_FILE_NAME).exists());
    assert!(v1_dir.join(WATCH_FILE_NAME).exists());
    let view_upg = rec_upgraded.view().unwrap();
    let view_nat = rec_native.view().unwrap();
    assert_eq!(view_upg.runs, view_nat.runs);
    assert_eq!(view_upg.total_runs, view_nat.total_runs);
    assert_eq!(view_upg.total_points, view_nat.total_points);
    assert_eq!(view_upg.state, view_nat.state);
    assert_eq!(view_upg.points, view_nat.points);
    drop(rec_upgraded);
    drop(rec_native);
    fs::remove_dir_all(v1_dir).unwrap();
    fs::remove_dir_all(v2_dir).unwrap();
}
