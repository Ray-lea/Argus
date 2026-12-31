//! Merging a raw day into minutes: process blocks split by their encoded size, the merged
//! file is checked before it replaces the day, and a merge that fails leaves the raw day as it
//! was.

use super::*;
use crate::gpu_process::{GpuEngineUsage, NpuUsage};
use crate::hardware::{GpuInfo, GpuStats, NpuStats};
use std::sync::Arc;

const DAY: i64 = 20_760;

#[test]
fn merged_process_blocks_split_by_size_and_are_checked_before_replacing_the_day() {
    let dir = temp_dir("merge-block-split");
    let base = DAY * DAY_MS + 10_800_000;
    let gpus: Vec<Arc<GpuInfo>> = ["101", "202", "303", "404"]
        .iter()
        .map(|id| {
            Arc::new(GpuInfo {
                id: (*id).into(),
                name: format!("Contoso GPU {id}"),
                ..Default::default()
            })
        })
        .collect();

    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        groups: RecordGroups {
            process_disk: true,
            process_network: true,
            process_gpu: true,
            counts: true,
            gpus: true,
            ..Default::default()
        },
        processes: 0,
    });

    // 5 minutes of 60 frames with 450 changing processes on several GPUs (about 180 KB of
    // `proc_raw`, 80 B and more per row), to check both:
    // 1) splitting by size (`BlockWriter` with a small cap) and the full merge;
    // 2) `verify_merged_v6_file` rejecting a damaged block, which leaves the raw day intact.
    let n = 450u32;
    let mut rng = XorShift(0x5555_aaaa_1234_9876);
    for f in 0..60i64 {
        let ts = base + f * FRAME_MS;
        let minute = f / 12;
        let slot = f % 12;
        let mut procs = Vec::with_capacity(n as usize);
        for i in 0..n {
            if i % 2 == 1 && !(2..=9).contains(&slot) {
                continue;
            }
            let r = rng.next_u64();
            let r2 = rng.next_u64();
            let mut p = proc(1000 + i, &format!("Contoso{i}.exe"), 0.0, 0);
            p.create_time =
                crate::identity::ProcessBirthMs::from_raw(1_700_000_000_000 + i64::from(i));
            p.cpu = 0.37 * ((r % 9973) as f32) / 10.0 + minute as f32 * 1.3;
            p.private_ws = (1u64 << 30) + (r % 1_000_003) * 4096;
            p.working_set = p.private_ws;
            p.commit = p.private_ws;
            p.gpu_dedicated = Some((r >> 7) % (1u64 << 33));
            p.gpu_shared = Some((r >> 9) % (1u64 << 31));
            p.disk_read = (!r2.is_multiple_of(3)).then_some((r >> 11) % 900_000_007);
            p.disk_write = (!(r2 >> 2).is_multiple_of(3)).then_some((r >> 13) % 700_000_009);
            p.io_read = (r >> 15) % 990_000_017;
            p.io_write = (r >> 17) % 330_000_019;
            p.net_received = (r >> 19) % 77_000_031;
            p.net_sent = (r >> 21) % 55_000_037;
            p.power =
                (!(r2 >> 4).is_multiple_of(3)).then_some(((r >> 23) % 100_000) as f32 / 997.0);
            p.threads = 1 + ((r >> 25) % 3000) as u32;
            p.handles = 1 + ((r >> 27) % 90_000) as u32;
            p.gpu_engines = ["101", "202", "303", "404"]
                .iter()
                .enumerate()
                .map(|(k, id)| GpuEngineUsage {
                    id: format!("{id}:0:0").into(),
                    name: "3D".into(),
                    util: 0.13 * ((r >> (5 * k)) % 701) as f32,
                })
                .collect();
            p.gpu = p.gpu_engines.iter().map(|e| e.util).fold(0.0, f32::max);
            procs.push(p);
        }
        let mut s = snapshot(ts, 25.0, procs);
        s.process_network = slot % 4 != 1;
        s.hardware.gpus = gpus
            .iter()
            .map(|g| GpuStats {
                info: g.clone(),
                util: 50.0,
                ..Default::default()
            })
            .collect();
        rec.record(&s);
    }
    drop(rec);
    forget(&dir);

    let pre_table = table_sorted(&dir, base, base + 5 * MINUTE_MS, "cpu", 3, TableSort::Cpu);
    assert_eq!(pre_table.processes.len(), n as usize);

    // `TEST_V6_PROC_RAW_CAP` stands in for the merge's raw size cap: 48 KiB, less than 2 of these
    // minutes, so the 5-minute batch splits down to `V6_BLOCK` packets of one minute.
    minute_v6::TEST_V6_PROC_RAW_CAP.with(|c| c.set(Some(48 * 1024)));
    let merge_res = minute::merge(&dir, DAY, 0);
    minute_v6::TEST_V6_PROC_RAW_CAP.with(|c| c.set(None));
    merge_res.expect("merge with byte-cap splitting must succeed and pass trial decode");

    forget(&dir);
    let path = day_path(&dir, DAY);
    let idx = index::index(&path).expect("merged v6 index");
    assert!(
        idx.v6_blocks.len() >= 4,
        "5 rich minutes exceeding byte cap must split into multiple V6_BLOCKs, got {}",
        idx.v6_blocks.len()
    );
    let post_table = table_sorted(&dir, base, base + 5 * MINUTE_MS, "cpu", 3, TableSort::Cpu);
    assert_eq!(
        post_table.processes.len(),
        pre_table.processes.len(),
        "merged v6 table must never silently drop process rows"
    );

    // With a cap too small for any row (4 B), the merge fails and leaves `.hist` and `.proc` as
    // they were; and `verify_merged_v6_file` rejects a `.merge-tmp` whose `proc_blob` does not
    // decode.
    let dir2 = temp_dir("merge-block-split-fails");
    let mut rec2 = HistoryRecorder::new(dir2.clone());
    for f in 0..12i64 {
        rec2.record(&snapshot(
            base + f * FRAME_MS,
            18.0,
            vec![proc(2001, "Survivor.exe", 4.0, 32 << 20)],
        ));
    }
    drop(rec2);
    let orig_hist = fs::read(day_path(&dir2, DAY)).unwrap();
    let orig_proc = fs::read(day_path(&dir2, DAY).with_extension("proc")).unwrap();
    minute_v6::TEST_V6_PROC_RAW_CAP.with(|c| c.set(Some(4)));
    let fail_res = minute::merge(&dir2, DAY, 0);
    minute_v6::TEST_V6_PROC_RAW_CAP.with(|c| c.set(None));
    assert!(fail_res.is_err());
    assert_eq!(fs::read(day_path(&dir2, DAY)).unwrap(), orig_hist);
    assert_eq!(
        fs::read(day_path(&dir2, DAY).with_extension("proc")).unwrap(),
        orig_proc
    );

    // Corrupting 1 byte inside `proc_blob` of `path` must make `verify_merged_v6_file` return `Err`.
    let mut bad_v6 = fs::read(&path).unwrap();
    let p_off = idx.v6_blocks[0].proc_offset() as usize;
    bad_v6[p_off] ^= 0xff;
    let bad_tmp = path.with_extension("bad-verify-tmp");
    fs::write(&bad_tmp, &bad_v6).unwrap();
    assert!(minute_v6::verify_merged_v6_file(&bad_tmp, DAY, 5, 5).is_err());

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&dir2);
}

#[test]
fn a_day_ended_before_it_sealed_process_rows_merges_from_its_tail() {
    // Five frames that only reached `.tail`: the writer creates `.proc` with the first
    // process rows it seals, so a day that ended before then has none.
    let src = temp_dir("merge-without-proc-src");
    let mut rec = HistoryRecorder::new(src.clone());
    segment(&mut rec, seg(0), 6, 600);
    assert!(!day_path(&src, SEG_DAY).with_extension("proc").exists());
    let dir = temp_dir("merge-without-proc");
    copy_day(&src, &dir, &WITH_TAILS);
    drop(rec);
    let _ = fs::remove_dir_all(&src);

    let path = day_path(&dir, SEG_DAY);
    assert!(path.with_extension("tail").exists());
    minute::merge(&dir, SEG_DAY, 20).expect("a day without .proc merges");
    assert!(minute::is_merged(&path).unwrap());
    assert!(!path.with_extension("tail").exists());
    forget(&dir);
    let merged = frame(&dir, SEG_BASE).expect("the tail's frames are kept");
    assert!(
        merged.processes.iter().any(|p| p.name == "Contoso.exe"),
        "{:?}",
        merged.processes
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn merging_keeps_the_processes_that_lead_only_by_gpu_or_npu() {
    for cap in [20, 40] {
        let dir = temp_dir(&format!("merge-gpu-npu-leaders-{cap}"));
        let base = DAY * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.configure(Recording {
            processes: cap,
            ..Default::default()
        });
        for i in 0..12i64 {
            // Busier programs that take turns: the minute holds more than `cap` of them.
            let mut procs: Vec<_> = (0..15)
                .map(|n| {
                    let pid = 100 + (i as u32 % 4) * 15 + n;
                    proc(pid, &format!("Contoso{pid}.exe"), 10. + n as f32, 1 << 30)
                })
                .collect();
            let mut effects = proc(12, "effects.exe", 0.3, 8192);
            effects.npu = Some(Arc::new(NpuUsage {
                util: 60.,
                ..Default::default()
            }));
            let mut render = proc(13, "render.exe", 0.3, 8192);
            render.gpu = 50.;
            procs.extend([effects, render]);
            let mut s = snapshot(base + i * FRAME_MS, 30., procs);
            s.hardware.npus.push(NpuStats {
                id: "12".into(),
                name: "Contoso NPU".into(),
                util: Some(60.),
                ..Default::default()
            });
            rec.record(&s);
        }
        drop(rec);
        let leaders = || {
            let f = frame(&dir, base + 10_000).unwrap();
            [12, 13].map(|pid| {
                let p = f.processes.iter().find(|p| p.pid == pid)?;
                Some((p.gpu, p.npu))
            })
        };

        let recorded = leaders();
        assert_eq!(recorded[0], Some((0., Some(60.))), "limit {cap}");
        assert_eq!(recorded[1].map(|p| p.0), Some(50.), "limit {cap}");
        minute::merge(&dir, DAY, cap).unwrap();
        assert_eq!(leaders(), recorded, "limit {cap}");
        fs::remove_dir_all(dir).unwrap();
    }
}
