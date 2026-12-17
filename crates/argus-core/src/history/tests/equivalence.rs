//! Raw, merged and upgraded days answer every query like the legacy formats did: the same
//! points recorded as `v3` (`ARGH\x03`, merged to `ARGH\x04`) and as `v5` (merged to
//! `ARGH\x06`) give the same ranges, channels, series, tables, frames and events within the
//! documented bounds, also while recording, without the summary sidecar, after a `v3` day is
//! merged to `v6`, and across an upgrade in the middle of a day.

mod watch;
mod workload;

use super::*;
use workload::generate_deterministic_snapshots;

const EQ_DAY0: i64 = 20_735;

/// The bound of `unit_bound` plus the `f32` rounding (about `6e-8` of the value) of readings
/// stored by the legacy `v3` format.
fn legacy_tolerance(unit: &str, reference: f64) -> f64 {
    unit_bound(unit, reference) + reference.abs() * 1e-7
}

fn assert_val_equiv(ctx: &str, unit: &str, legacy: Option<f64>, actual: Option<f64>) {
    match (legacy, actual) {
        (None, None) => {}
        (Some(a), Some(b)) => {
            if a == 0.0 {
                assert_eq!(b, 0.0, "{ctx} ({unit}): zero must be exact, got {b}");
                return;
            }
            let tol = legacy_tolerance(unit, a);
            let err = (b - a).abs();
            assert!(
                err <= tol + 1e-9,
                "{ctx} ({unit}): legacy={a}, actual={b}, err={err} > tol={tol}"
            );
        }
        _ => panic!("{ctx} ({unit}): presence mismatch legacy={legacy:?} vs actual={actual:?}"),
    }
}

fn compare_all_history_queries(
    label: &str,
    legacy_dir: &Path,
    actual_dir: &Path,
    snaps: &[Snapshot],
) {
    // 1. `range()` must match identically.
    let r_leg = range(legacy_dir).expect("legacy range");
    let r_act = range(actual_dir).expect("actual range");
    assert_eq!(r_act, r_leg, "{label}: range mismatch");

    let t_min = snaps.first().unwrap().timestamp;
    let t_max = snaps.last().unwrap().timestamp;

    // 2. `channels()` across full span and sub-windows must match 100% identically.
    let ch_leg = channels(legacy_dir, t_min - 60_000, t_max + 60_000);
    let ch_act = channels(actual_dir, t_min - 60_000, t_max + 60_000);
    assert_eq!(ch_act, ch_leg, "{label}: full channel catalog mismatch");
    assert!(
        ch_act.len() >= 35,
        "expected rich multi-device channel catalog, got {}",
        ch_act.len()
    );

    let unit_by_key: HashMap<String, String> = ch_leg
        .iter()
        .map(|c| (c.key.clone(), c.unit.clone()))
        .collect();
    let all_keys: Vec<String> = ch_leg.iter().map(|c| c.key.clone()).collect();

    for (sub_from, sub_to) in [
        (EQ_DAY0 * DAY_MS + 600_000, EQ_DAY0 * DAY_MS + 660_000),
        (EQ_DAY0 * DAY_MS + 700_000, (EQ_DAY0 + 1) * DAY_MS + 400_000),
        ((EQ_DAY0 + 2) * DAY_MS, t_max),
    ] {
        assert_eq!(
            channels(actual_dir, sub_from, sub_to),
            channels(legacy_dir, sub_from, sub_to),
            "{label}: sub-range channels({sub_from}..{sub_to}) mismatch"
        );
    }

    // 3. `series()` across live 1s, raw 5s, 1-minute banded, and 15-minute summary-roll buckets.
    let series_cases = [
        ("live-1s", t_max - 90_000, t_max, 1_000i64, 0i64),
        (
            "day0-5s-with-gap",
            EQ_DAY0 * DAY_MS + 590_000,
            EQ_DAY0 * DAY_MS + 2_500_000,
            5_000,
            0,
        ),
        (
            "day0-60s-banded",
            EQ_DAY0 * DAY_MS + 540_000,
            EQ_DAY0 * DAY_MS + 2_500_000,
            60_000,
            15_000,
        ),
        ("multi-day-900s-roll", t_min, t_max, 900_000, 0),
    ];
    for (case_name, from, to, bucket, origin) in series_cases {
        for key_chunk in all_keys.chunks(16) {
            let s_leg = series(legacy_dir, from, to, bucket, origin, key_chunk);
            let s_act = series(actual_dir, from, to, bucket, origin, key_chunk);
            assert_eq!(s_act.bucket, s_leg.bucket, "{label}/{case_name}: bucket");
            assert_eq!(s_act.ts, s_leg.ts, "{label}/{case_name}: ts");
            assert_eq!(s_act.span, s_leg.span, "{label}/{case_name}: span");
            assert_eq!(s_act.frame, s_leg.frame, "{label}/{case_name}: frame");
            assert_eq!(s_act.peak, s_leg.peak, "{label}/{case_name}: peak");
            assert_eq!(s_act.sample, s_leg.sample, "{label}/{case_name}: sample");
            assert_eq!(s_act.settled, s_leg.settled, "{label}/{case_name}: settled");
            assert_eq!(
                s_act.merged_days, s_leg.merged_days,
                "{label}/{case_name}: merged_days"
            );
            assert_eq!(
                serde_json::to_value(&s_act.gaps).unwrap(),
                serde_json::to_value(&s_leg.gaps).unwrap(),
                "{label}/{case_name}: gaps"
            );
            for k in key_chunk {
                let unit = unit_by_key.get(k).map_or("", String::as_str);
                let c_leg = &s_leg.series[k];
                let c_act = &s_act.series[k];
                assert_eq!(c_act.mean.len(), c_leg.mean.len());
                assert_eq!(c_act.low.len(), c_leg.low.len());
                assert_eq!(c_act.high.len(), c_leg.high.len());
                for i in 0..c_leg.mean.len() {
                    assert_val_equiv(
                        &format!("{label}/{case_name}/{k}/mean[{i}]"),
                        unit,
                        c_leg.mean[i],
                        c_act.mean[i],
                    );
                }
                for i in 0..c_leg.low.len() {
                    assert_val_equiv(
                        &format!("{label}/{case_name}/{k}/low[{i}]"),
                        unit,
                        c_leg.low[i],
                        c_act.low[i],
                    );
                    assert_val_equiv(
                        &format!("{label}/{case_name}/{k}/high[{i}]"),
                        unit,
                        c_leg.high[i],
                        c_act.high[i],
                    );
                }
            }
        }
    }

    // 4. `table()` across full multi-day range (summary-accelerated) and unaligned cropped edges.
    let table_cases = [
        ("full-96b-cpu", t_min, t_max, "cpu", 96usize),
        ("full-64b-gpu", t_min, t_max, "gpu", 64),
        ("full-48b-disk", t_min, t_max, "disk", 48),
        ("full-48b-net", t_min, t_max, "net", 48),
        ("full-48b-mem", t_min, t_max, "mem", 48),
        (
            "cropped-97b",
            EQ_DAY0 * DAY_MS + 612_345,
            (EQ_DAY0 + 1) * DAY_MS + 387_654,
            "cpu",
            97,
        ),
    ];
    for (case_name, from, to, sort_by, bins) in table_cases {
        let t_leg = table(legacy_dir, from, to, sort_by, bins);
        let t_act = table(actual_dir, from, to, sort_by, bins);
        assert_eq!(
            t_act.recorded, t_leg.recorded,
            "{label}/{case_name}: recorded"
        );
        assert_eq!(
            t_act.processes.len(),
            t_leg.processes.len(),
            "{label}/{case_name}: process count"
        );
        let leg_by_id: HashMap<(u32, Option<i64>), &TableProcess> = t_leg
            .processes
            .iter()
            .map(|p| ((p.pid, p.create_time), p))
            .collect();
        for p_act in &t_act.processes {
            let p_leg = leg_by_id
                .get(&(p_act.pid, p_act.create_time))
                .unwrap_or_else(|| panic!("{label}/{case_name}: unexpected pid {}", p_act.pid));
            let ctx = format!("{label}/{case_name}/pid={}", p_act.pid);
            assert_eq!(p_act.name, p_leg.name, "{ctx}: name");
            assert_eq!(p_act.first, p_leg.first, "{ctx}: first");
            assert_eq!(p_act.last, p_leg.last, "{ctx}: last");
            assert_eq!(p_act.seen, p_leg.seen, "{ctx}: seen");
            assert_val_equiv(
                &format!("{ctx}/gpu_mem"),
                "bytes",
                p_leg.gpu_mem.map(|v| v as f64),
                p_act.gpu_mem.map(|v| v as f64),
            );
            assert_eq!(p_act.threads, p_leg.threads, "{ctx}: threads exact");
            assert_eq!(p_act.handles, p_leg.handles, "{ctx}: handles exact");
            assert_val_equiv(
                &format!("{ctx}/mem"),
                "bytes",
                Some(p_leg.mem as f64),
                Some(p_act.mem as f64),
            );
            assert_val_equiv(
                &format!("{ctx}/cpu"),
                "percent",
                Some(p_leg.cpu),
                Some(p_act.cpu),
            );
            assert_val_equiv(
                &format!("{ctx}/cpu_max"),
                "percent",
                Some(p_leg.cpu_max),
                Some(p_act.cpu_max),
            );
            assert_val_equiv(
                &format!("{ctx}/gpu"),
                "percent",
                Some(p_leg.gpu),
                Some(p_act.gpu),
            );
            assert_val_equiv(
                &format!("{ctx}/gpu_untold"),
                "percent",
                Some(p_leg.gpu_untold),
                Some(p_act.gpu_untold),
            );
            assert_eq!(
                p_act.gpu_adapters.len(),
                p_leg.gpu_adapters.len(),
                "{ctx}: gpu_adapters len"
            );
            for (ga, gl) in p_act.gpu_adapters.iter().zip(&p_leg.gpu_adapters) {
                assert_eq!(ga.adapter, gl.adapter, "{ctx}: adapter id");
                assert_val_equiv(
                    &format!("{ctx}/gpu_adapter/{}", ga.adapter),
                    "percent",
                    Some(gl.gpu),
                    Some(ga.gpu),
                );
            }
            // `TableProcess` rounds its byte rates (`io`, `net`, `disk`, `disk_read`,
            // `disk_write`) to whole bytes per second: allow that 1 B/s on top of each unit's
            // bound.
            let check_rate_u64 =
                |field: &str, unit: &str, rl: Option<u64>, ra: Option<u64>| match (rl, ra) {
                    (None, None) => {}
                    (Some(0), Some(b)) => assert!(
                        b <= 1,
                        "{ctx}/{field}: zero/sub-1 rate rounded to u64 must be <= 1, got {b}"
                    ),
                    (Some(a), Some(b)) => {
                        let tol = legacy_tolerance(unit, a as f64);
                        let err = (b as f64 - a as f64).abs();
                        assert!(
                            err <= tol + 1.0,
                            "{ctx}/{field}: legacy={a}, actual={b}, err={err} > tol={tol}"
                        );
                    }
                    _ => panic!("{ctx}/{field}: presence mismatch {rl:?} vs {ra:?}"),
                };
            check_rate_u64("io", "procRate", Some(p_leg.io), Some(p_act.io));
            check_rate_u64("net", "bytesPerSecond", p_leg.net, p_act.net);
            check_rate_u64("disk", "procRate", p_leg.disk, p_act.disk);
            check_rate_u64("disk_read", "procRate", p_leg.disk_read, p_act.disk_read);
            check_rate_u64("disk_write", "procRate", p_leg.disk_write, p_act.disk_write);
            assert_val_equiv(&format!("{ctx}/power"), "power", p_leg.power, p_act.power);
            assert_eq!(p_act.trend.len(), p_leg.trend.len(), "{ctx}: trend len");
            let trend_unit = match sort_by {
                "cpu" | "gpu" => "percent",
                "mem" => "bytes",
                "net" => "bytesPerSecond",
                _ => "procRate",
            };
            for (bi, (&va, &vl)) in p_act.trend.iter().zip(&p_leg.trend).enumerate() {
                assert_val_equiv(&format!("{ctx}/trend[{bi}]"), trend_unit, vl, va);
            }
        }
    }

    // 5. `frame()` single-frame lookups across raw, NaN, spike, gap, renamed-label, and multi-adapter points.
    let probe_timestamps = [
        EQ_DAY0 * DAY_MS + 600_000,
        EQ_DAY0 * DAY_MS + 600_000 + 12 * FRAME_MS, // A sensor reads NaN.
        EQ_DAY0 * DAY_MS + 600_000 + 40 * FRAME_MS, // A load spike.
        EQ_DAY0 * DAY_MS + 600_000 + 110 * FRAME_MS + 60_000, // Inside the 12-minute gap.
        EQ_DAY0 * DAY_MS + 600_000 + 110 * FRAME_MS + 720_000 + 30 * FRAME_MS, // After a USB attach and a GPU rename.
        (EQ_DAY0 + 1) * DAY_MS + 200_000,
    ];
    for probe_ts in probe_timestamps {
        let f_leg = frame(legacy_dir, probe_ts);
        let f_act = frame(actual_dir, probe_ts);
        assert_eq!(
            f_act.is_some(),
            f_leg.is_some(),
            "{label}/frame({probe_ts}) existence"
        );
        let (Some(fl), Some(fa)) = (f_leg, f_act) else {
            continue;
        };
        let ctx = format!("{label}/frame({probe_ts})");
        assert_eq!(fa.ts, fl.ts, "{ctx}: ts");
        assert_eq!(fa.span, fl.span, "{ctx}: span");
        assert_eq!(fa.program_count, fl.program_count, "{ctx}: program_count");
        assert_eq!(fa.programs, fl.programs, "{ctx}: programs");
        assert_eq!(fa.system.len(), fl.system.len(), "{ctx}: system map len");
        for (k, &vl) in &fl.system {
            let unit = unit_by_key.get(k).map_or("", String::as_str);
            assert_val_equiv(
                &format!("{ctx}/system[{k}]"),
                unit,
                vl,
                fa.system.get(k).copied().flatten(),
            );
        }
        assert_eq!(
            fa.processes.len(),
            fl.processes.len(),
            "{ctx}: processes len"
        );
        let fl_procs: HashMap<(u32, Option<i64>), &FrameProcess> = fl
            .processes
            .iter()
            .map(|p| ((p.pid, p.create_time), p))
            .collect();
        for pa in &fa.processes {
            let pl = fl_procs[&(pa.pid, pa.create_time)];
            assert_eq!(pa.name, pl.name);
            assert_val_equiv(
                &format!("{ctx}/proc/{}/mem", pa.pid),
                "bytes",
                Some(pl.mem as f64),
                Some(pa.mem as f64),
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/gpu_mem", pa.pid),
                "bytes",
                pl.gpu_mem.map(|v| v as f64),
                pa.gpu_mem.map(|v| v as f64),
            );
            assert_eq!(pa.threads, pl.threads);
            assert_eq!(pa.handles, pl.handles);
            assert_val_equiv(
                &format!("{ctx}/proc/{}/cpu", pa.pid),
                "percent",
                Some(f64::from(pl.cpu)),
                Some(f64::from(pa.cpu)),
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/gpu", pa.pid),
                "percent",
                Some(f64::from(pl.gpu)),
                Some(f64::from(pa.gpu)),
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/gpu_untold", pa.pid),
                "percent",
                Some(f64::from(pl.gpu_untold)),
                Some(f64::from(pa.gpu_untold)),
            );
            assert_eq!(pa.gpu_adapters.len(), pl.gpu_adapters.len());
            for (ga, gl) in pa.gpu_adapters.iter().zip(&pl.gpu_adapters) {
                assert_eq!(ga.adapter, gl.adapter);
                assert_val_equiv(
                    &format!("{ctx}/proc/{}/adapter/{}", pa.pid, ga.adapter),
                    "percent",
                    Some(gl.gpu),
                    Some(ga.gpu),
                );
            }
            assert_val_equiv(
                &format!("{ctx}/proc/{}/io", pa.pid),
                "procRate",
                Some(pl.io),
                Some(pa.io),
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/net", pa.pid),
                "bytesPerSecond",
                Some(pl.net),
                Some(pa.net),
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/dr", pa.pid),
                "procRate",
                pl.disk_read,
                pa.disk_read,
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/dw", pa.pid),
                "procRate",
                pl.disk_write,
                pa.disk_write,
            );
            assert_val_equiv(
                &format!("{ctx}/proc/{}/pwr", pa.pid),
                "power",
                pl.power,
                pa.power,
            );
        }
    }

    // 6. `events()` structural and numeric equivalence.
    let e_leg = super::super::events(legacy_dir, t_min, t_max).expect("legacy events");
    let e_act = super::super::events(actual_dir, t_min, t_max).expect("actual events");
    assert_eq!(
        e_act.events.len(),
        e_leg.events.len(),
        "{label}: events count"
    );
    assert!(
        !e_act.events.is_empty(),
        "{label}: expected high-load and gap events"
    );
    for (ea, el) in e_act.events.iter().zip(&e_leg.events) {
        let ja = serde_json::to_value(ea).unwrap();
        let jl = serde_json::to_value(el).unwrap();
        assert_eq!(ja["kind"], jl["kind"], "{label}: event kind");
        assert_eq!(ja["from"], jl["from"], "{label}: event from");
        assert_eq!(ja["to"], jl["to"], "{label}: event to");
        assert_eq!(ja["reason"], jl["reason"], "{label}: event reason");
        if let (Some(pa), Some(pl)) = (ja["peak"].as_f64(), jl["peak"].as_f64()) {
            let unit = match ja["kind"].as_str().unwrap_or("") {
                "temp" => "celsius",
                "net" | "disk" => "bytesPerSecond",
                _ => "percent",
            };
            assert_val_equiv(
                &format!("{label}/event/{}/peak", ja["kind"]),
                unit,
                Some(pl),
                Some(pa),
            );
            let pa_at = ja["peakAt"].as_i64().expect("actual peakAt");
            let pl_at = jl["peakAt"].as_i64().expect("legacy peakAt");
            let ev_from = jl["from"].as_i64().unwrap();
            let ev_to = jl["to"].as_i64().unwrap();
            assert!(
                (ev_from..ev_to).contains(&pa_at),
                "{label}: actual peakAt {pa_at} outside [{ev_from}, {ev_to}) (legacy {pl_at})"
            );
        }
        assert_eq!(ja["truncated"], jl["truncated"], "{label}: event truncated");
    }

    // 7. `usage()` structural invariants and substantial compression ratio.
    let u_leg = usage(legacy_dir);
    let u_act = usage(actual_dir);
    assert_eq!(u_act.days, u_leg.days, "{label}: usage days");
    assert_eq!(u_act.first, u_leg.first, "{label}: usage first");
    assert!(u_act.breakdown.system > 0 && u_act.breakdown.processes > 0);
    assert_eq!(
        u_act.bytes,
        u_act.breakdown.system + u_act.breakdown.processes + u_act.breakdown.watch
    );
    assert!(
        u_act.bytes < u_leg.bytes / 2,
        "{label}: expected dramatic size reduction (actual {} vs legacy {})",
        u_act.bytes,
        u_leg.bytes
    );
}

#[test]
fn raw_merged_and_upgraded_days_answer_like_the_legacy_formats() {
    let snaps = generate_deterministic_snapshots();
    let legacy_dir = temp_dir("equiv-legacy");
    let actual_dir = temp_dir("equiv-actual");

    // Days that begin with `V3_MAGIC` (`ARGH\x03`) are continued in the legacy format, so
    // `HistoryRecorder` writes `legacy_dir` as 0.8.0 did, sidecars included.
    for day in [EQ_DAY0, EQ_DAY0 + 1, EQ_DAY0 + 2] {
        fs::write(day_path(&legacy_dir, day), V3_MAGIC).unwrap();
    }

    let mut rec_leg = HistoryRecorder::new(legacy_dir.clone());
    let mut rec_act = HistoryRecorder::new(actual_dir.clone());
    for s in &snaps {
        rec_leg.record(s);
        rec_act.record(s);
    }

    // Phase 1: the recorders are still open, so the last 10 minutes come from the 1-second
    // live samples.
    compare_all_history_queries("phase1-active-live", &legacy_dir, &actual_dir, &snaps);

    // Phase 2: Recorders flushed and closed (commits `.idx` and `.roll` sidecars).
    drop(rec_leg);
    drop(rec_act);
    forget(&legacy_dir);
    forget(&actual_dir);
    compare_all_history_queries("phase2-closed-raw", &legacy_dir, &actual_dir, &snaps);

    // Phase 2b: Verify raw `.proc` table fallback when `.roll` sidecar is removed.
    let roll_backup = fs::read(day_path(&actual_dir, EQ_DAY0).with_extension("roll")).unwrap();
    fs::remove_file(day_path(&actual_dir, EQ_DAY0).with_extension("roll")).unwrap();
    forget(&actual_dir);
    compare_all_history_queries("phase2b-no-roll-fallback", &legacy_dir, &actual_dir, &snaps);
    fs::write(
        day_path(&actual_dir, EQ_DAY0).with_extension("roll"),
        roll_backup,
    )
    .unwrap();

    // `cross_dir` gets the raw `ARGH\x03` days 0 and 1 and the open `ARGH\x05` day 2, so the
    // merge from `ARGH\x03` to `ARGH\x06` is compared as well.
    let cross_dir = temp_dir("equiv-cross-v3-to-v6");
    for entry in fs::read_dir(&legacy_dir).unwrap() {
        let entry = entry.unwrap();
        if let Some(d) = owned_day(&entry.file_name())
            && d < EQ_DAY0 + 2
        {
            fs::copy(entry.path(), cross_dir.join(entry.file_name())).unwrap();
        }
    }
    for entry in fs::read_dir(&actual_dir).unwrap() {
        let entry = entry.unwrap();
        if owned_day(&entry.file_name()) == Some(EQ_DAY0 + 2) {
            fs::copy(entry.path(), cross_dir.join(entry.file_name())).unwrap();
        }
    }

    // Phase 3: Minute-merge `EQ_DAY0` and `EQ_DAY0 + 1` (`ARGH\x04` in legacy vs `ARGH\x06` in actual & cross).
    for day in [EQ_DAY0, EQ_DAY0 + 1] {
        minute::merge_legacy_v4(&legacy_dir, day, 20).unwrap();
        minute::merge(&actual_dir, day, 20).unwrap();
        minute::merge(&cross_dir, day, 20).unwrap();
    }
    forget(&legacy_dir);
    forget(&actual_dir);
    forget(&cross_dir);
    compare_all_history_queries(
        "phase3-minute-merged-v5-to-v6",
        &legacy_dir,
        &actual_dir,
        &snaps,
    );
    compare_all_history_queries(
        "phase3b-minute-merged-v3-to-v6",
        &legacy_dir,
        &cross_dir,
        &snaps,
    );

    // Phase 4: Mid-day upgrade on today's open `ARGH\x03` file followed by next-day rollover to `ARGH\x05`.
    let mid_dir = temp_dir("equiv-midday-upgrade");
    fs::write(day_path(&mid_dir, EQ_DAY0), V3_MAGIC).unwrap();
    let split_at = 120usize;
    {
        let mut r1 = HistoryRecorder::new(mid_dir.clone());
        for s in &snaps[..split_at] {
            r1.record(s);
        }
    }
    {
        let mut r2 = HistoryRecorder::new(mid_dir.clone());
        for s in &snaps[split_at..] {
            r2.record(s);
        }
    }
    let day0_magic = &fs::read(day_path(&mid_dir, EQ_DAY0)).unwrap()[..5];
    let day1_magic = &fs::read(day_path(&mid_dir, EQ_DAY0 + 1)).unwrap()[..5];
    assert_eq!(
        day0_magic, V3_MAGIC,
        "mid-day upgrade continues today's open v3 file seamlessly"
    );
    assert_eq!(
        day1_magic, MAGIC,
        "next UTC day automatically rolls over to v5"
    );
    forget(&mid_dir);

    fs::remove_dir_all(legacy_dir).unwrap();
    fs::remove_dir_all(actual_dir).unwrap();
    fs::remove_dir_all(cross_dir).unwrap();
    fs::remove_dir_all(mid_dir).unwrap();
}
