//! Stored readings keep their documented bounds (`unit_bound`) in raw frames and after the
//! minute merge: readings near an event threshold stay on their side, values far outside the
//! usual range keep their size and sign, a memory total off the storage grid stays exact, and
//! many idle values sum without bias.

use super::*;
use crate::hardware::{CpuFanReading, CpuPower, CpuSensors};
use crate::history::quant::{
    FrameUnitKind, UnitKind, canonicalize, canonicalize_frame, nudge_frame_mem_used_for_thresholds,
    nudge_mem_used_for_thresholds,
};

const DAY: i64 = 20_750;
/// 01:00:00 of `DAY`.
const BASE: i64 = DAY * DAY_MS + 3_600_000;

#[test]
fn readings_near_event_thresholds_stay_on_their_side() {
    for thresh in [75.0, 85.0, 90.0] {
        for eps in [0.0001, 0.004, 0.04, 0.062] {
            let below = thresh - eps;
            assert!(canonicalize(UnitKind::Percent, below) < thresh);
            assert!(canonicalize_frame(FrameUnitKind::Percent, below) < thresh);
            assert!(canonicalize(UnitKind::Celsius, below) < thresh);
            assert!(canonicalize_frame(FrameUnitKind::Celsius, below) < thresh);

            let at_or_above = thresh + eps;
            assert!(canonicalize(UnitKind::Percent, at_or_above) >= thresh);
            assert!(canonicalize_frame(FrameUnitKind::Percent, at_or_above) >= thresh);
            assert!(canonicalize(UnitKind::Celsius, at_or_above) >= thresh);
            assert!(canonicalize_frame(FrameUnitKind::Celsius, at_or_above) >= thresh);
        }
        assert!(canonicalize(UnitKind::Percent, thresh) >= thresh);
        assert!(canonicalize_frame(FrameUnitKind::Percent, thresh) >= thresh);
        assert!(canonicalize(UnitKind::Celsius, thresh) >= thresh);
        assert!(canonicalize_frame(FrameUnitKind::Celsius, thresh) >= thresh);

        let total = (16u64 << 30) as f64;
        let q_total = canonicalize(UnitKind::Bytes, total);
        let qf_total = canonicalize_frame(FrameUnitKind::Bytes, total);
        let raw_below = total * (thresh / 100.0) - 4096.0;
        let raw_above = total * (thresh / 100.0) + 4096.0;
        assert!(
            nudge_mem_used_for_thresholds(raw_below, total, q_total) / q_total * 100.0 < thresh
        );
        assert!(
            nudge_mem_used_for_thresholds(raw_above, total, q_total) / q_total * 100.0 >= thresh
        );
        assert!(
            nudge_frame_mem_used_for_thresholds(raw_below, total, qf_total) / qf_total * 100.0
                < thresh
        );
        assert!(
            nudge_frame_mem_used_for_thresholds(raw_above, total, qf_total) / qf_total * 100.0
                >= thresh
        );
    }

    for mb in [15.0, 80.0] {
        let t = mb * 1_048_576.0;
        assert!(canonicalize(UnitKind::BytesPerSecond, t - 1.0) < t);
        assert!(canonicalize(UnitKind::BytesPerSecond, t) >= t);
        assert!(canonicalize_frame(FrameUnitKind::NetBytesPerSecond, t - 1.0) < t);
        assert!(canonicalize_frame(FrameUnitKind::NetBytesPerSecond, t) >= t);
    }
}

#[test]
fn percentages_below_the_smallest_step_stay_below_it() {
    for v in [0.002, 0.0001] {
        let qf = canonicalize_frame(FrameUnitKind::Percent, v);
        let qu = canonicalize(UnitKind::Percent, v);
        let bound = (0.01f64).max(v * 1e-4);
        assert!((qf - v).abs() <= bound && qf < 0.005);
        assert!((qu - v).abs() <= bound && qu < 0.005);
    }
}

#[test]
fn a_memory_total_off_the_grid_stays_exact_and_keeps_its_threshold_side() {
    let raw_total: u64 = 11_813_253_120; // Not a multiple of 4 MiB.
    let below_85_used: u64 = 10_041_261_056; // 84.9999687 %, below 85 %.
    let above_85_used: u64 = 10_041_266_000; // 85.0000106 %, at or above 85 %.

    for (tag, used, expect_event) in [
        ("bounds-mem-below", below_85_used, false),
        ("bounds-mem-above", above_85_used, true),
    ] {
        let dir = temp_dir(tag);
        let mut rec = HistoryRecorder::new(dir.clone());
        // A memory event takes 5 consecutive UTC minutes at or above 85 %: record 7 full
        // minutes from the start of a minute.
        let start = DAY * DAY_MS + 7_200_000;
        for sec in 0..425i64 {
            let mut s = snapshot(
                start + sec * 1000,
                10.0,
                vec![proc(1, "ContosoMem.exe", 2.0, 4 << 30)],
            );
            s.system.mem_total = raw_total;
            s.system.mem_used = used;
            rec.record(&s);
        }
        drop(rec);
        forget(&dir);

        let f = frame(&dir, start + 10_000).unwrap();
        assert_eq!(
            f.system["memTotal"].unwrap() as u64,
            raw_total,
            "memTotal must be stored bit-exact"
        );
        let ev_v5 = events(&dir, start, start + 10 * MINUTE_MS).unwrap();
        let has_mem_v5 = ev_v5.events.iter().any(|e| {
            matches!(
                e,
                HistoryEvent::Resource {
                    kind: ResourceKind::Mem,
                    ..
                }
            )
        });
        assert_eq!(
            has_mem_v5, expect_event,
            "v5 memory event mismatch for used={used}: {:?}",
            ev_v5.events
        );

        minute::merge(&dir, DAY, 20).unwrap();
        forget(&dir);
        let fm = frame(&dir, start + 60_000).unwrap();
        assert_eq!(fm.system["memTotal"].unwrap() as u64, raw_total);
        let ev_v6 = events(&dir, start, start + 10 * MINUTE_MS).unwrap();
        let has_mem_v6 = ev_v6.events.iter().any(|e| {
            matches!(
                e,
                HistoryEvent::Resource {
                    kind: ResourceKind::Mem,
                    ..
                }
            )
        });
        assert_eq!(
            has_mem_v6, expect_event,
            "v6 memory event mismatch for used={used}: {:?}",
            ev_v6.events
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn merged_minutes_keep_sensor_spikes_at_the_float_limit() {
    let dir = temp_dir("bounds-sensor-spike");

    let mut rec = HistoryRecorder::new(dir.clone());
    // 3 minutes (36 frames). In minute 1, frame 13 reads 3.4e38 °C and frame 14 3.4e38 V.
    for f in 0..36i64 {
        let temp = if f == 13 { f32::MAX } else { 38.0 };
        for sec in 0..5i64 {
            let mut s = snap_with_procs(
                BASE + (f * 5 + sec) * 1000,
                25.0 + (f % 5) as f32,
                vec![rich_proc(55, "Contoso.exe", 8.0, 24 << 20, 500, 4096)],
            );
            s.hardware.cpu_sensors = Some(CpuSensors {
                package_celsius: Some(temp),
                core_voltage: Some(if f == 14 { f32::MAX } else { 1.15 }),
                ..Default::default()
            });
            rec.record(&s);
        }
    }
    drop(rec);

    minute::merge(&dir, DAY, 20).expect("merge_day_v6 with f32::MAX spike must succeed");
    forget(&dir);

    let s = series(
        &dir,
        BASE,
        BASE + 3 * MINUTE_MS,
        MINUTE_MS,
        BASE,
        &["cpu".into(), "cpuTemp".into(), "cpuVoltage".into()],
    );
    assert_eq!(
        s.series["cpu"].mean.iter().filter(|v| v.is_some()).count(),
        3,
        "entire v6 block must decode cleanly instead of dropping 15 minutes"
    );
    assert!(s.series["cpuTemp"].high[1].unwrap() > 1e38);
    assert!((s.series["cpuTemp"].low[1].unwrap() - 38.0).abs() < 0.2);
    assert!(s.series["cpuVoltage"].high[1].unwrap() > 1e38);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn extreme_percentages_negative_overflows_and_subnormal_sums_keep_size_and_sign() {
    // 1. Percentages >= 2^62 (including `f32::MAX`) cap cleanly instead of decoding to `0.0`.
    for &huge in &[(1u64 << 62) as f64, f32::MAX as f64, 1e300] {
        let q5 = quant::quantize_pct(huge);
        let d5 = quant::dequantize_pct(q5);
        assert!(
            d5 >= ((1u64 << 62) as f64) * 0.9999,
            "quantize_pct({huge:e}) decoded to {d5:e}"
        );
        let q6 = quant::quantize_v6_pct(huge);
        let d6 = quant::dequantize_v6_pct(q6);
        assert!(
            d6 >= ((1u64 << 61) as f64),
            "quantize_v6_pct({huge:e}) decoded to {d6:e}"
        );
    }

    // 2. Subnormal `put_roll_sum` values are not lifted to `2^-1022` (`~2.225e-308`).
    for &sub in &[5e-324, 1e-315, 1e-310, f64::MIN_POSITIVE * 0.25] {
        let c = quant::canonicalize_roll_sum(sub);
        assert!(
            c < f64::MIN_POSITIVE,
            "subnormal roll sum {sub:e} was lifted to normal {c:e}"
        );
    }

    // 3. Negative extreme sensor values (`-f32::MAX`, `-1e308`) overflowing `Band.sum` preserve
    // negative sign (`copysign`) so `v5` and `v6` band means stay inside `[low, high]`.
    let dir = temp_dir("bounds-negative-extremes");
    let base = DAY * DAY_MS + 7_200_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..24i64 {
        let mut p1 = proc(55, "Contoso.exe", f32::MAX, u64::MAX);
        p1.power = Some(f32::MAX);
        let mut s = snapshot(base + f * FRAME_MS, 25.0, vec![p1]);
        s.hardware.power = CpuPower {
            package: Some(-f32::MAX),
            ..Default::default()
        };
        s.hardware.cpu_sensors = Some(CpuSensors {
            package_celsius: Some(if f % 2 == 0 { -f32::MAX } else { -40.0 }),
            core_voltage: Some(-f32::MAX),
            board_fans: vec![CpuFanReading {
                channel: 0,
                rpm: f32::MAX,
            }],
            ..Default::default()
        });
        rec.record(&s);
    }
    drop(rec);
    minute::merge(&dir, DAY, 20).expect("merge with negative extreme sensor sums");
    forget(&dir);
    let keys = vec!["cpuTemp".to_string(), "cpuPower".to_string()];
    let ser = series(&dir, base, base + 2 * MINUTE_MS, MINUTE_MS, base, &keys);
    for key in &keys {
        let ch = &ser.series[key];
        for i in 0..ch.mean.len() {
            if let (Some(m), Some(lo), Some(hi)) = (ch.mean[i], ch.low[i], ch.high[i]) {
                assert!(
                    m >= lo && m <= hi && m < 0.0,
                    "{key}[{i}] negative overflow corrupted sign: lo={lo:e} mean={m:e} hi={hi:e}"
                );
            }
        }
    }
    let tbl = table_sorted(&dir, base, base + 2 * MINUTE_MS, "cpu", 2, TableSort::Cpu);
    assert!(
        tbl.processes[0].cpu > 1e15,
        "f32::MAX process CPU must remain capped high, got {}",
        tbl.processes[0].cpu
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn small_process_rates_and_idle_values_keep_their_bounds_through_the_merge() {
    let dir = temp_dir("bounds-small-rates");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        processes: 0,
        groups: RecordGroups::default(),
        ..Default::default()
    });

    // 2 full minutes (`120s`):
    // - PID 10 has `net = 513 B/s` (in `(128, 1250] B/s`, where rounding at both stages once
    //   drifted by about 2 B/s),
    // - 100 idle processes have `cpu = 0.00004%` and `power = 0.00003 W`.
    for f in 0..24i64 {
        for sec in 0..5i64 {
            let mut procs = Vec::with_capacity(101);
            let mut net_p = proc(10, "NetStream.exe", 1.5, 20 << 20);
            net_p.net_received = 513;
            net_p.io_read = 777;
            procs.push(net_p);
            for k in 0..100u32 {
                let mut idle = proc(1000 + k, "IdleWorker.exe", 0.00004, 4 << 20);
                idle.power = Some(0.00003);
                procs.push(idle);
            }
            rec.record(&snap_with_procs(BASE + (f * 5 + sec) * 1000, 5.0, procs));
        }
    }
    drop(rec);
    forget(&dir);

    let f_v5 = frame(&dir, BASE + 5_000).unwrap();
    let idle_cpu_sum_v5: f64 = f_v5
        .processes
        .iter()
        .filter(|p| p.name == "IdleWorker.exe")
        .map(|p| f64::from(p.cpu))
        .sum();
    assert!(
        (idle_cpu_sum_v5 - 0.004).abs() < 0.0001,
        "100 idle processes at 0.00004% must sum to ~0.004%, got {idle_cpu_sum_v5}"
    );
    let net_v5 = f_v5.processes.iter().find(|p| p.pid == 10).unwrap().net;
    assert!((net_v5 - 513.0).abs() <= 1.25);

    minute::merge(&dir, DAY, 20).unwrap();
    forget(&dir);
    let f_v6 = frame(&dir, BASE + 30_000).unwrap();
    let net_v6 = f_v6.processes.iter().find(|p| p.pid == 10).unwrap().net;
    assert!(
        (net_v6 - 513.0).abs() <= 1.25,
        "v6 merged process net rate must obey <= 1.25 B/s bound, got {net_v6}"
    );
    assert_eq!(
        net_v6.to_bits(),
        net_v5.to_bits(),
        "v5 -> v6 constant 5s-frame rate must have zero second-stage rounding"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// 1,000 idle instances of distinct sizes (`v < step / 10`) sum without systematic bias
/// (`|sum_q - true_sum| <= max(step / 20, true_sum * 2%)`) in every channel unit, and in the
/// process readings of raw `v5` frames and merged `v6` minutes.
#[test]
fn a_thousand_idle_instances_sum_without_bias_in_every_unit() {
    // 1. All 11 channel units (`FrameUnitKind` and `UnitKind`) with 1,000 idle values of
    // distinct sizes, spread evenly below step/10, below step/200, and logarithmically below
    // step/10.
    let unit_steps: &[(&str, f64)] = &[
        ("percent", 0.01),
        ("celsius", 0.1),
        ("watts", 0.01),
        ("milliwatts", 10.0),
        ("volts", 0.0001),
        ("megahertz", 1.0),
        ("rpm", 0.1),
        ("count", 0.1),
        ("milliseconds", 0.01),
        ("bytes", 0.1),
        ("bytesPerSecond", 0.0125),
    ];
    for &(unit, step_tenth) in unit_steps {
        let fk = quant::FrameUnitKind::of_channel(unit, "ch");
        let uk = quant::UnitKind::of(unit);
        for mode in 0..3 {
            let mut true_sum = 0.0;
            let mut frame_sum = 0.0;
            let mut unit_sum = 0.0;
            for i in 1..=1000usize {
                let frac = (i as f64) / 1001.0;
                let v = match mode {
                    0 => step_tenth * frac,
                    1 => step_tenth * 0.03 * frac,
                    _ => step_tenth * (1e-6_f64).powf(1.0 - frac),
                };
                assert!(v > 0.0 && v < step_tenth);
                let qf = quant::canonicalize_frame(fk, v);
                let qu = quant::canonicalize(uk, v);
                let single_bound = step_tenth.max(v * 1e-4);
                assert!(
                    (qf - v).abs() <= single_bound + 1e-12,
                    "frame {unit} mode={mode} v={v} -> {qf}"
                );
                assert!(
                    (qu - v).abs() <= single_bound + 1e-12,
                    "unit {unit} mode={mode} v={v} -> {qu}"
                );
                true_sum += v;
                frame_sum += qf;
                unit_sum += qu;
            }
            let sum_bound = (step_tenth * 0.5).max(true_sum * 0.02);
            assert!(
                (frame_sum - true_sum).abs() <= sum_bound + 1e-12,
                "frame {unit} mode={mode}: sum={frame_sum} vs {true_sum} (bound={sum_bound})"
            );
            assert!(
                (unit_sum - true_sum).abs() <= sum_bound + 1e-12,
                "unit {unit} mode={mode}: sum={unit_sum} vs {true_sum} (bound={sum_bound})"
            );
        }
    }

    // 2. Through `HistoryRecorder` (raw `v5` and merged `v6`): 1,000 idle instances of
    // `"IdleFleet.exe"` of distinct sizes, with `cpu` below 0.01 %, `gpu` below 0.01 %, `power`
    // below 0.01 W and `mem` of 1 to 1,000 B.
    let dir = temp_dir("bounds-idle-fleet");
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        processes: 0,
        groups: RecordGroups::default(),
        ..Default::default()
    });

    let mut true_cpu_sum = 0.0_f64;
    let mut true_gpu_sum = 0.0_f64;
    let mut true_pwr_sum = 0.0_f64;
    let mut true_mem_sum = 0u64;
    let mut fleet = Vec::with_capacity(1000);
    for k in 1..=1000u32 {
        let frac = (k as f64) / 1001.0;
        let cpu = (0.0095 * frac * frac) as f32; // distinct sizes in `(0, 0.0095%)`
        let gpu = (0.0080 * frac) as f32; // distinct sizes in `(0, 0.0080%)`
        let pwr = (0.0090 * (1.0 - 0.99 * (-3.0 * frac).exp())) as f32;
        let mem = u64::from(k); // `1..=1000 B` (`< 1 KB`, step/10 = 0.1 B)
        true_cpu_sum += f64::from(cpu);
        true_gpu_sum += f64::from(gpu);
        true_pwr_sum += f64::from(pwr);
        true_mem_sum += mem;
        let mut p = proc(2000 + k, "IdleFleet.exe", cpu, mem);
        p.gpu = gpu;
        p.power = Some(pwr);
        fleet.push(p);
    }

    // Record 2 full minutes (`24` 5-second frames + 1 boundary tick to flush frame 23).
    for f in 0..24i64 {
        for sec in 0..5i64 {
            rec.record(&snap_with_procs(
                BASE + (f * 5 + sec) * 1000,
                12.0,
                fleet.clone(),
            ));
        }
    }
    rec.record(&snap_with_procs(BASE + 120_000, 12.0, fleet));
    drop(rec);
    forget(&dir);

    let check_frame = |f: &HistoryFrame, stage: &str| {
        let rows: Vec<&FrameProcess> = f
            .processes
            .iter()
            .filter(|p| p.name == "IdleFleet.exe")
            .collect();
        assert_eq!(rows.len(), 1000, "{stage}: expected 1000 instances");
        let got_cpu: f64 = rows.iter().map(|p| f64::from(p.cpu)).sum();
        let got_gpu: f64 = rows.iter().map(|p| f64::from(p.gpu)).sum();
        let got_pwr: f64 = rows.iter().filter_map(|p| p.power).sum();
        let got_mem: u64 = rows.iter().map(|p| p.mem).sum();

        let cpu_bound = (0.005_f64).max(true_cpu_sum * 0.02);
        let gpu_bound = (0.005_f64).max(true_gpu_sum * 0.02);
        let pwr_bound = (0.005_f64).max(true_pwr_sum * 0.02);
        assert!(
            (got_cpu - true_cpu_sum).abs() <= cpu_bound,
            "{stage} cpu sum {got_cpu} vs {true_cpu_sum} (bound {cpu_bound})"
        );
        assert!(
            (got_gpu - true_gpu_sum).abs() <= gpu_bound,
            "{stage} gpu sum {got_gpu} vs {true_gpu_sum} (bound {gpu_bound})"
        );
        assert!(
            (got_pwr - true_pwr_sum).abs() <= pwr_bound,
            "{stage} power sum {got_pwr} vs {true_pwr_sum} (bound {pwr_bound})"
        );
        assert_eq!(got_mem, true_mem_sum, "{stage} mem < 1 KiB must be exact");
    };

    let f_v5 = frame(&dir, BASE + 15_000).expect("v5 frame");
    check_frame(&f_v5, "v5-raw");

    minute::merge(&dir, DAY, 0).expect("merge_day_v6 with 1000 idle instances");
    forget(&dir);
    let f_v6 = frame(&dir, BASE + 30_000).expect("v6 merged frame");
    check_frame(&f_v6, "v6-merged");

    let _ = fs::remove_dir_all(&dir);
}
