//! Days written by 0.8.0 (`v3` and `v4`, fixture `tests/fixtures/history-0.8`) read back as
//! 0.8.0 answered (`expected.json`), also without their sidecars, and merge into minutes
//! within the documented bounds of what 0.8.0's own merge answered (`expected-v4.json`).

use super::*;

/// The answers of every query the fixture checks, as `expected.json` stores them.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenFixture08 {
    range: Option<(i64, i64)>,
    channels: BTreeMap<String, Vec<HistoryChannel>>,
    series: BTreeMap<String, HistorySeries>,
    tables: BTreeMap<String, HistoryTable>,
    frames: BTreeMap<String, Option<HistoryFrame>>,
    events: BTreeMap<String, Option<HistoryEvents>>,
    usage: HistoryUsage,
}

const DAY_V4: i64 = 20_726; // 2026-09-30 (v4)
const DAY_V3: i64 = 20_727; // 2026-10-01 (v3)
const DAY_V3_TORN: i64 = 20_728; // 2026-10-02 (v3 + torn tail)

fn collect_golden_08_queries(dir: &Path) -> GoldenFixture08 {
    let d0 = DAY_V4 * DAY_MS;
    let d1 = DAY_V3 * DAY_MS;
    let d2 = DAY_V3_TORN * DAY_MS;

    let mut ch_map = BTreeMap::new();
    let full_ch = channels(dir, i64::MIN, i64::MAX);
    let usb_active_key = full_ch
        .iter()
        .find(|c| c.label == "Contoso USB SSD" && c.key.ends_with(".active"))
        .map(|c| c.key.clone())
        .unwrap();
    let gpu1_util_key = full_ch
        .iter()
        .find(|c| c.label == "Contoso Discrete" && c.key.ends_with(".util"))
        .map(|c| c.key.clone())
        .unwrap();
    ch_map.insert("full".into(), full_ch);
    ch_map.insert(
        "sub_post_rename_no_usb".into(),
        channels(dir, d1 + 1_745_000, d1 + 1_805_000),
    );

    let rep_keys: Vec<String> = vec![
        "cpu".into(),
        "cpuTemp".into(),
        "fan.0".into(),
        "memUsed".into(),
        "memTotal".into(),
        "diskRead".into(),
        usb_active_key,
        gpu1_util_key,
    ];

    let mut ser_map = BTreeMap::new();
    ser_map.insert(
        "5s_day1_detail".into(),
        series(
            dir,
            d1 + 1_615_000,
            d1 + 1_670_000,
            5_000,
            d1 + 1_615_000,
            &rep_keys,
        ),
    );
    ser_map.insert(
        "60s_origin_midnight_v4_to_v3".into(),
        series(
            dir,
            d0 + 23 * 3_600_000 + 58 * 60_000,
            d1 + 2 * 60_000,
            60_000,
            17_000,
            &rep_keys,
        ),
    );
    ser_map.insert(
        "60s_day1_utc".into(),
        series(dir, d1 + 1_560_000, d1 + 1_920_000, 60_000, 0, &rep_keys),
    );
    ser_map.insert(
        "60s_midnight_day2_utc".into(),
        series(
            dir,
            d1 + DAY_MS - 60_000,
            d2 + 120_000,
            60_000,
            0,
            &rep_keys,
        ),
    );
    ser_map.insert(
        "900s_day1_rolls_and_gaps".into(),
        series(dir, d1, d1 + 4_500_000, 900_000, d1, &rep_keys),
    );
    ser_map.insert(
        "900s_midnight_v3_to_v3_torn".into(),
        series(
            dir,
            d1 + 23 * 3_600_000 + 45 * 60_000,
            d2 + 15 * 60_000,
            900_000,
            d1,
            &rep_keys,
        ),
    );
    ser_map.insert(
        "3600s_across_midnight_and_gaps".into(),
        series(
            dir,
            d0 + 22 * 3_600_000,
            d1 + 2 * 3_600_000,
            3_600_000,
            d0,
            &rep_keys,
        ),
    );

    let mut tbl_map = BTreeMap::new();
    for (name, sort, trend_key, points) in [
        ("all_sort_cpu", TableSort::Cpu, "cpu", 4usize),
        ("all_sort_cpu_peak", TableSort::CpuPeak, "cpu", 3),
        ("all_sort_memory", TableSort::Memory, "mem", 3),
        ("all_sort_disk", TableSort::Disk, "disk", 3),
        ("all_sort_network", TableSort::Network, "net", 3),
        ("all_sort_gpu", TableSort::Gpu, "gpu", 3),
    ] {
        tbl_map.insert(
            name.into(),
            table_sorted(dir, d0, d2 + 600_000, trend_key, points, sort),
        );
    }
    tbl_map.insert(
        "day1_cropped_edges_io".into(),
        table_sorted(dir, d1 + 1_627_000, d1 + 1_808_000, "io", 5, TableSort::Gpu),
    );
    tbl_map.insert(
        "day0_v4_table".into(),
        table_sorted(dir, d0, d0 + 3_600_000, "net", 4, TableSort::Network),
    );

    let mut frm_map = BTreeMap::new();
    for (label, ts) in [
        ("v4_day0_hit", d0 + 180_000 + 55_000),
        ("v4_day0_gap_plus_55s_hit", d0 + 240_000 + 55_000),
        ("v4_day0_inside_sleep_gap_miss", d0 + 3_600_000),
        ("v3_day1_nan_frame", d1 + 1_635_000),
        ("v3_day1_gap_minus_58s_edge_hit", d1 + 2_700_000 - 58_000),
        ("v3_day1_deep_gap_miss", d1 + 600_000),
        ("v3_day2_before_torn_tail", d2 + 75_000),
        (
            "v3_day2_beyond_torn_tail_plus_65s_miss",
            d2 + 80_000 + 65_000,
        ),
    ] {
        frm_map.insert(label.into(), frame(dir, ts));
    }

    let mut ev_map = BTreeMap::new();
    ev_map.insert("all_3_days".into(), events(dir, d0, d2 + 600_000));

    GoldenFixture08 {
        range: range(dir),
        channels: ch_map,
        series: ser_map,
        tables: tbl_map,
        frames: frm_map,
        events: ev_map,
        usage: usage(dir),
    }
}

#[test]
fn appending_to_a_v3_day_preserves_idle_and_missing_accelerator_readings() {
    use crate::gpu_process::NpuUsage;
    use crate::hardware::NpuStats;
    let dir = temp_dir("upgrade-0-8-npu");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history-0.8");
    // Day one already reaches midnight. Resume the second v3 day after its torn tail.
    let hist = day_path(&dir, DAY_V3_TORN);
    for ext in ["hist", "proc", "roll", "idx", "measure"] {
        let dest = hist.with_extension(ext);
        fs::copy(fixtures.join(dest.file_name().unwrap()), &dest).unwrap();
    }
    let base = DAY_V3_TORN * DAY_MS + 180_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..24 {
        let mut idle_gpu = proc(2101, "neural.exe", 10., 8192);
        let mut idle_npu = proc(2102, "graphics.exe", 8., 8192);
        idle_npu.gpu = 18.;
        for (p, util) in [(&mut idle_gpu, 32.), (&mut idle_npu, 0.)] {
            p.npu = Some(Arc::new(NpuUsage {
                util,
                ..Default::default()
            }));
        }
        let mut s = snapshot(
            base + i * 5000,
            1.,
            vec![idle_gpu, idle_npu, proc(2103, "other.exe", 5., 8192)],
        );
        s.hardware.npus.push(NpuStats {
            id: "42".into(),
            name: "Contoso Neural".into(),
            util: Some(32.),
            ..Default::default()
        });
        rec.record(&s);
    }
    drop(rec);
    let check = || {
        let f = frame(&dir, base + 10_000).unwrap();
        for (pid, gpu, npu) in [
            (2101, 0., Some(32.)),
            (2102, 18., Some(0.)),
            (2103, 0., None),
        ] {
            let p = f.processes.iter().find(|p| p.pid == pid).unwrap();
            assert_eq!(p.gpu, gpu);
            assert_eq!(p.npu, npu);
        }
    };
    check();
    minute::merge(&dir, DAY_V3_TORN, 20).unwrap();
    check();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn days_written_by_0_8_read_back_exactly_and_merge_within_bounds() {
    let fixture_src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/history-0.8");
    assert!(fixture_src.is_dir(), "missing fixture dir {fixture_src:?}");

    let mut total_fixture_bytes = 0u64;
    for e in fs::read_dir(&fixture_src).unwrap().flatten() {
        total_fixture_bytes += e.metadata().unwrap().len();
    }
    assert!(
        total_fixture_bytes <= 220_000,
        "committed 0.8.0 fixture (including expected-v4.json) must stay around <= 200 KB, got {total_fixture_bytes} B"
    );

    let expected_bytes = fs::read(fixture_src.join("expected.json")).unwrap();
    let expected_val: serde_json::Value = serde_json::from_slice(&expected_bytes).unwrap();
    let expected: GoldenFixture08 = serde_json::from_slice(&expected_bytes).unwrap();
    assert!(
        expected.frames["v4_day0_hit"].is_some(),
        "v4_day0_hit must cover a non-null v4 single-frame lookup"
    );

    let expected_v4_bytes = fs::read(fixture_src.join("expected-v4.json")).unwrap();
    let expected_v4: GoldenFixture08 = serde_json::from_slice(&expected_v4_bytes).unwrap();

    // 1. Copies of the fixture files (the committed files are never changed) answer every query
    // byte for byte as 0.8.0 did.
    let copy_fixture = |tag: &str| -> PathBuf {
        let dst = temp_dir(tag);
        // Without the `.argus-history` marker `temp_dir` writes, the folder's byte counts match
        // the fixture's.
        let _ = fs::remove_file(dst.join(".argus-history"));
        for e in fs::read_dir(&fixture_src).unwrap().flatten() {
            let name = e.file_name();
            if name.to_string_lossy().ends_with(".json") {
                continue;
            }
            fs::copy(e.path(), dst.join(name)).unwrap();
        }
        dst
    };

    let exact_dir = copy_fixture("upgrade-0-8-exact");
    assert_eq!(
        &fs::read(exact_dir.join("2026-09-30.hist")).unwrap()[..5],
        V4_MAGIC
    );
    assert_eq!(
        &fs::read(exact_dir.join("2026-10-01.hist")).unwrap()[..5],
        V3_MAGIC
    );
    assert_eq!(
        &fs::read(exact_dir.join("2026-10-02.hist")).unwrap()[..5],
        V3_MAGIC
    );

    let actual = collect_golden_08_queries(&exact_dir);
    let actual_bytes = serde_json::to_vec(&actual).unwrap();
    let actual_val: serde_json::Value = serde_json::from_slice(&actual_bytes).unwrap();
    assert_eq!(actual_val, expected_val, "0.8.0 JSON value mismatch");
    assert_eq!(
        actual_bytes, expected_bytes,
        "reading v3/v4 fixture must produce byte-for-byte identical JSON to 0.8.0"
    );

    // Without the `.idx` and `.roll` sidecars, every section (`range`, `channels`, `series`, `tables`, `frames`, `events`, and non-file-size
    // `usage` fields) matches `0.8.0`'s JSON identically; `usage.bytes` decreases by the exact
    // byte count of the removed `.idx` and `.roll` sidecars.
    let fallback_dir = copy_fixture("upgrade-0-8-no-sidecars");
    let mut removed_idx_bytes = 0u64;
    let mut removed_roll_bytes = 0u64;
    for stem in ["2026-10-01", "2026-10-02"] {
        let idx_p = fallback_dir.join(format!("{stem}.idx"));
        let roll_p = fallback_dir.join(format!("{stem}.roll"));
        removed_idx_bytes += fs::metadata(&idx_p).unwrap().len();
        removed_roll_bytes += fs::metadata(&roll_p).unwrap().len();
        fs::remove_file(idx_p).unwrap();
        fs::remove_file(roll_p).unwrap();
    }
    let fb = collect_golden_08_queries(&fallback_dir);
    assert_eq!(
        fb.usage.bytes + removed_idx_bytes + removed_roll_bytes,
        expected.usage.bytes
    );
    assert_eq!(
        fb.usage.breakdown.system + removed_idx_bytes,
        expected.usage.breakdown.system
    );
    assert_eq!(
        fb.usage.breakdown.processes + removed_roll_bytes,
        expected.usage.breakdown.processes
    );
    assert_eq!(fb.usage.days, expected.usage.days);
    assert_eq!(fb.usage.first, expected.usage.first);
    assert_eq!(fb.usage.limit, expected.usage.limit);
    assert_eq!(fb.usage.estimate, expected.usage.estimate);
    let mut fb_val: serde_json::Value =
        serde_json::from_slice(&serde_json::to_vec(&fb).unwrap()).unwrap();
    let mut exp_no_usage = expected_val.clone();
    fb_val.as_object_mut().unwrap().remove("usage");
    exp_no_usage.as_object_mut().unwrap().remove("usage");
    assert_eq!(
        fb_val, exp_no_usage,
        "sidecar-less fallback must produce identical full JSON to 0.8.0"
    );

    // 2. Both `v3` days (`2026-10-01`, and `2026-10-02` with a torn last frame) merge into
    // `ARGH\x06` (`v6`) and are compared field by field with `expected-v4.json`, which 0.8.0's
    // own `maintain_at` wrote.
    let merged_dir = copy_fixture("upgrade-0-8-merge");
    prepare_directory(&merged_dir, None).unwrap();
    minute::merge(&merged_dir, DAY_V3, 20).expect("merging intact v3 Day 1 to v6 must succeed");
    assert!(
        minute::merge(&merged_dir, DAY_V3_TORN, 20).is_err(),
        "unrepaired torn v3 day must not be overwritten before open_day truncates torn tail"
    );
    drop(open_day(&merged_dir, DAY_V3_TORN).expect("open_day must repair torn v3 Day 2 tail"));
    minute::merge(&merged_dir, DAY_V3_TORN, 20)
        .expect("merging repaired v3 Day 2 to v6 must succeed");
    forget(&merged_dir);

    assert_eq!(
        &fs::read(merged_dir.join("2026-09-30.hist")).unwrap()[..5],
        V4_MAGIC
    );
    assert_eq!(
        &fs::read(merged_dir.join("2026-10-01.hist")).unwrap()[..5],
        MINUTE_MAGIC
    );
    assert_eq!(
        &fs::read(merged_dir.join("2026-10-02.hist")).unwrap()[..5],
        MINUTE_MAGIC
    );
    for stem in ["2026-10-01", "2026-10-02"] {
        for ext in ["proc", "idx", "roll"] {
            assert!(!merged_dir.join(format!("{stem}.{ext}")).exists());
        }
    }

    let merged = collect_golden_08_queries(&merged_dir);
    let unit_by_key: BTreeMap<String, String> = expected_v4.channels["full"]
        .iter()
        .map(|c| (c.key.clone(), c.unit.clone()))
        .collect();

    // Range & Channels: exact equality against `0.8.0`'s `expected-v4.json`.
    assert_eq!(merged.range, expected_v4.range, "v6 range vs expected-v4");
    assert_eq!(
        merged.channels, expected_v4.channels,
        "v6 channels vs expected-v4"
    );

    // Usage: exact non-file-size metadata against `expected-v4.json`.
    assert_eq!(merged.usage.days, expected_v4.usage.days);
    assert_eq!(merged.usage.first, expected_v4.usage.first);
    assert_eq!(merged.usage.limit, expected_v4.usage.limit);
    assert_eq!(
        merged.usage.breakdown.watch,
        expected_v4.usage.breakdown.watch
    );
    assert!(merged.usage.bytes > 0 && merged.usage.bytes < expected_v4.usage.bytes);

    // Series: every query (5 s, 60 s with an origin, 60 s UTC on day 1 and day 2, 900 s,
    // 3600 s) with exactly the same `bucket`, `ts` and `gaps`, and `mean`/`low`/`high` within
    // the unit bounds.
    assert_eq!(
        merged.series.keys().collect::<Vec<_>>(),
        expected_v4.series.keys().collect::<Vec<_>>()
    );
    for (s_name, es) in &expected_v4.series {
        let ms = &merged.series[s_name];
        assert_eq!(ms.bucket, es.bucket, "{s_name} bucket");
        assert_eq!(ms.ts, es.ts, "{s_name} ts length and timestamps");
        assert_eq!(ms.gaps, es.gaps, "{s_name} gaps");
        assert_eq!(
            ms.series.keys().collect::<Vec<_>>(),
            es.series.keys().collect::<Vec<_>>(),
            "{s_name} channel keys"
        );
        for (key, ecol) in &es.series {
            let mcol = &ms.series[key];
            let exact = key == "memTotal";
            let unit = unit_by_key[key].as_str();
            for (arr_name, ma, ea) in [
                ("mean", &mcol.mean, &ecol.mean),
                ("low", &mcol.low, &ecol.low),
                ("high", &mcol.high, &ecol.high),
            ] {
                assert_eq!(ma.len(), ea.len(), "{s_name} {key} {arr_name} len");
                for (idx, (mv, ev)) in ma.iter().zip(ea.iter()).enumerate() {
                    assert_eq!(
                        mv.is_some(),
                        ev.is_some(),
                        "{s_name} {key} {arr_name}[{idx}] presence"
                    );
                    if let (Some(m), Some(e)) = (mv, ev) {
                        let tol = if exact { 0.0 } else { unit_bound(unit, *e) };
                        assert!(
                            (m - e).abs() <= tol,
                            "{s_name} {key} {arr_name}[{idx}] got {m} vs {e} (tol {tol})"
                        );
                    }
                }
            }
        }
    }

    // Tables: all 8 (the 6 sort keys, `day1_cropped_edges_io` and `day0_v4_table`) field by
    // field: the same row order, integers (`recorded`, `pid`, `create_time`, `first`, `last`,
    // `seen`, `threads`, `handles`) and `Option` presence; the shares of both GPUs in
    // `gpuAdapters`, `gpuMem`, `power`, the byte rates (without the 1 B/s slack the equivalence
    // tests allow) and `trend` within the unit bounds.
    assert_eq!(
        merged.tables.keys().collect::<Vec<_>>(),
        expected_v4.tables.keys().collect::<Vec<_>>()
    );
    let trend_key_of = |t_name: &str| -> &'static str {
        match t_name {
            "all_sort_memory" => "mem",
            "all_sort_disk" => "disk",
            "all_sort_network" | "day0_v4_table" => "net",
            "all_sort_gpu" => "gpu",
            "day1_cropped_edges_io" => "io",
            _ => "cpu",
        }
    };
    for (t_name, et) in &expected_v4.tables {
        let mt = &merged.tables[t_name];
        assert_eq!(mt.recorded, et.recorded, "{t_name} recorded");
        assert_eq!(mt.processes.len(), et.processes.len(), "{t_name} len");
        let trend_unit = match trend_key_of(t_name) {
            "cpu" | "gpu" => "percent",
            "mem" => "bytes",
            _ => "bytesPerSecond",
        };
        for (row_idx, (mp, ep)) in mt.processes.iter().zip(et.processes.iter()).enumerate() {
            let ctx = format!("{t_name}[{row_idx}] {}", ep.name);
            assert_eq!(mp.name, ep.name, "{ctx} row order / name");
            assert_eq!(mp.pid, ep.pid, "{ctx} row order / pid");
            assert_eq!(mp.create_time, ep.create_time, "{ctx} create_time");
            assert_eq!(mp.first, ep.first, "{ctx} first");
            assert_eq!(mp.last, ep.last, "{ctx} last");
            assert_eq!(mp.seen, ep.seen, "{ctx} seen");
            assert_eq!(mp.threads, ep.threads, "{ctx} threads");
            assert_eq!(mp.handles, ep.handles, "{ctx} handles");

            assert!(
                (mp.cpu - ep.cpu).abs() <= unit_bound("percent", ep.cpu),
                "{ctx} cpu {} vs {}",
                mp.cpu,
                ep.cpu
            );
            assert!(
                (mp.cpu_max - ep.cpu_max).abs() <= unit_bound("percent", ep.cpu_max),
                "{ctx} cpu_max {} vs {}",
                mp.cpu_max,
                ep.cpu_max
            );
            assert!(
                (mp.mem as f64 - ep.mem as f64).abs() <= unit_bound("bytes", ep.mem as f64),
                "{ctx} mem {} vs {}",
                mp.mem,
                ep.mem
            );
            assert!(
                (mp.gpu - ep.gpu).abs() <= unit_bound("percent", ep.gpu),
                "{ctx} gpu {} vs {}",
                mp.gpu,
                ep.gpu
            );
            assert!(
                (mp.gpu_untold - ep.gpu_untold).abs() <= unit_bound("percent", ep.gpu_untold),
                "{ctx} gpu_untold {} vs {}",
                mp.gpu_untold,
                ep.gpu_untold
            );

            assert_eq!(
                mp.gpu_adapters.len(),
                ep.gpu_adapters.len(),
                "{ctx} gpuAdapters len"
            );
            for (ma, ea) in mp.gpu_adapters.iter().zip(ep.gpu_adapters.iter()) {
                assert_eq!(ma.adapter, ea.adapter, "{ctx} gpuAdapter id");
                assert!(
                    (ma.gpu - ea.gpu).abs() <= unit_bound("percent", ea.gpu),
                    "{ctx} gpuAdapter[{}] {} vs {}",
                    ea.adapter,
                    ma.gpu,
                    ea.gpu
                );
            }

            assert_eq!(
                mp.gpu_mem.is_some(),
                ep.gpu_mem.is_some(),
                "{ctx} gpuMem presence"
            );
            if let (Some(mm), Some(em)) = (mp.gpu_mem, ep.gpu_mem) {
                assert!(
                    (mm as f64 - em as f64).abs() <= unit_bound("bytes", em as f64),
                    "{ctx} gpuMem {mm} vs {em}"
                );
            }

            assert_eq!(
                mp.power.is_some(),
                ep.power.is_some(),
                "{ctx} power presence"
            );
            if let (Some(mw), Some(ew)) = (mp.power, ep.power) {
                assert!(
                    (mw - ew).abs() <= unit_bound("watts", ew),
                    "{ctx} power {mw} vs {ew}"
                );
            }

            let secs = (ep.seen as f64 / 1000.0).max(1.0);
            assert!(
                (mp.io as f64 - ep.io as f64).abs() / secs
                    <= unit_bound("bytesPerSecond", ep.io as f64 / secs),
                "{ctx} io {} vs {}",
                mp.io,
                ep.io
            );
            for (f_label, mv_opt, ev_opt) in [
                ("net", mp.net, ep.net),
                ("disk", mp.disk, ep.disk),
                ("diskRead", mp.disk_read, ep.disk_read),
                ("diskWrite", mp.disk_write, ep.disk_write),
            ] {
                assert_eq!(
                    mv_opt.is_some(),
                    ev_opt.is_some(),
                    "{ctx} {f_label} presence"
                );
                if let (Some(mv), Some(ev)) = (mv_opt, ev_opt) {
                    let tol = unit_bound("bytesPerSecond", ev as f64 / secs);
                    assert!(
                        (mv as f64 - ev as f64).abs() / secs <= tol,
                        "{ctx} {f_label} {mv} vs {ev} (secs={secs}, tol={tol})"
                    );
                }
            }

            assert_eq!(mp.trend.len(), ep.trend.len(), "{ctx} trend len");
            for (ti, (mt_v, et_v)) in mp.trend.iter().zip(ep.trend.iter()).enumerate() {
                assert_eq!(mt_v.is_some(), et_v.is_some(), "{ctx} trend[{ti}] presence");
                if let (Some(m), Some(e)) = (mt_v, et_v) {
                    let tol = unit_bound(trend_unit, *e);
                    assert!(
                        (m - e).abs() <= tol,
                        "{ctx} trend[{ti}] got {m} vs {e} (tol {tol})"
                    );
                }
            }
        }
    }

    // Events: the same `truncated`, count, `Gap`s and `from`/`to`/`peakAt`; `peak` and `top`
    // (`name`, `mean`, `share`) within the unit bounds.
    let mev = merged.events["all_3_days"].as_ref().unwrap();
    let eev = expected_v4.events["all_3_days"].as_ref().unwrap();
    assert_eq!(mev.truncated, eev.truncated);
    assert_eq!(mev.events.len(), eev.events.len());
    for (me, ee) in mev.events.iter().zip(eev.events.iter()) {
        match (me, ee) {
            (HistoryEvent::Gap { gap: mg, .. }, HistoryEvent::Gap { gap: eg, .. }) => {
                assert_eq!(mg, eg);
            }
            (
                HistoryEvent::Resource {
                    kind: mk,
                    from: mf,
                    to: mt,
                    peak: mp,
                    peak_at: mpa,
                    top: mtop,
                },
                HistoryEvent::Resource {
                    kind: ek,
                    from: ef,
                    to: et,
                    peak: ep,
                    peak_at: epa,
                    top: etop,
                },
            ) => {
                assert_eq!(mk, ek);
                assert_eq!(mf, ef);
                assert_eq!(mt, et);
                assert_eq!(mpa, epa);
                let u = match ek {
                    ResourceKind::Temp => "celsius",
                    ResourceKind::Net | ResourceKind::Disk => "bytesPerSecond",
                    _ => "percent",
                };
                assert!(
                    (mp - ep).abs() <= unit_bound(u, *ep),
                    "event {ek:?} peak {mp} vs {ep}"
                );
                assert_eq!(mtop.is_some(), etop.is_some());
                if let (Some(mt_v), Some(et_v)) = (mtop, etop) {
                    assert_eq!(mt_v.name, et_v.name);
                    assert!(
                        (mt_v.mean - et_v.mean).abs() <= unit_bound(u, et_v.mean),
                        "event {ek:?} top.mean {} vs {}",
                        mt_v.mean,
                        et_v.mean
                    );
                    assert!(
                        (mt_v.share - et_v.share).abs() <= 2e-3,
                        "event {ek:?} top.share {} vs {}",
                        mt_v.share,
                        et_v.share
                    );
                }
            }
            _ => panic!("event variant mismatch: {me:?} vs {ee:?}"),
        }
    }

    // Frames: all 8 probes field by field (among them `v4_day0_hit` on the `v4` day 0 and the
    // `v6` minutes of days 1 and 2).
    assert_eq!(
        merged.frames.keys().collect::<Vec<_>>(),
        expected_v4.frames.keys().collect::<Vec<_>>()
    );
    for (label, ef_opt) in &expected_v4.frames {
        let mf_opt = &merged.frames[label];
        assert_eq!(mf_opt.is_some(), ef_opt.is_some(), "frame probe {label}");
        if let (Some(mf), Some(ef)) = (mf_opt, ef_opt) {
            assert_eq!(mf.ts, ef.ts, "frame {label} ts");
            assert_eq!(mf.span, ef.span, "frame {label} span");
            assert_eq!(mf.programs, ef.programs, "frame {label} programs");
            assert_eq!(
                mf.program_count, ef.program_count,
                "frame {label} programCount"
            );
            assert_eq!(
                mf.system.keys().collect::<Vec<_>>(),
                ef.system.keys().collect::<Vec<_>>(),
                "frame {label} system keys"
            );
            for (k, ev_opt) in &ef.system {
                let mv_opt = &mf.system[k];
                assert_eq!(
                    mv_opt.is_some(),
                    ev_opt.is_some(),
                    "frame {label} system[{k}] presence"
                );
                if let (Some(m), Some(e)) = (mv_opt, ev_opt) {
                    let tol = if k == "memTotal" {
                        0.0
                    } else {
                        unit_bound(unit_by_key[k].as_str(), *e)
                    };
                    assert!(
                        (m - e).abs() <= tol,
                        "frame {label} system[{k}] got {m} vs {e} (tol {tol})"
                    );
                }
            }
            assert_eq!(
                mf.processes.len(),
                ef.processes.len(),
                "frame {label} processes len"
            );
            for (pi, (mp, ep)) in mf.processes.iter().zip(ef.processes.iter()).enumerate() {
                let pctx = format!("frame {label} proc[{pi}] {}", ep.name);
                assert_eq!(mp.name, ep.name, "{pctx} name / order");
                assert_eq!(mp.pid, ep.pid, "{pctx} pid / order");
                assert_eq!(mp.create_time, ep.create_time, "{pctx} create_time");
                assert_eq!(mp.threads, ep.threads, "{pctx} threads");
                assert_eq!(mp.handles, ep.handles, "{pctx} handles");
                assert!(
                    (mp.cpu as f64 - ep.cpu as f64).abs() <= unit_bound("percent", ep.cpu as f64),
                    "{pctx} cpu {} vs {}",
                    mp.cpu,
                    ep.cpu
                );
                assert!(
                    (mp.gpu as f64 - ep.gpu as f64).abs() <= unit_bound("percent", ep.gpu as f64),
                    "{pctx} gpu {} vs {}",
                    mp.gpu,
                    ep.gpu
                );
                assert!(
                    (mp.gpu_untold as f64 - ep.gpu_untold as f64).abs()
                        <= unit_bound("percent", ep.gpu_untold as f64),
                    "{pctx} gpu_untold {} vs {}",
                    mp.gpu_untold,
                    ep.gpu_untold
                );
                assert_eq!(mp.gpu_adapters.len(), ep.gpu_adapters.len());
                for (ma, ea) in mp.gpu_adapters.iter().zip(ep.gpu_adapters.iter()) {
                    assert_eq!(ma.adapter, ea.adapter, "{pctx} adapter id");
                    assert!(
                        (ma.gpu - ea.gpu).abs() <= unit_bound("percent", ea.gpu),
                        "{pctx} adapter[{}] {} vs {}",
                        ea.adapter,
                        ma.gpu,
                        ea.gpu
                    );
                }
                assert!(
                    (mp.mem as f64 - ep.mem as f64).abs() <= unit_bound("bytes", ep.mem as f64),
                    "{pctx} mem {} vs {}",
                    mp.mem,
                    ep.mem
                );
                assert_eq!(mp.gpu_mem.is_some(), ep.gpu_mem.is_some());
                if let (Some(mm), Some(em)) = (mp.gpu_mem, ep.gpu_mem) {
                    assert!(
                        (mm as f64 - em as f64).abs() <= unit_bound("bytes", em as f64),
                        "{pctx} gpuMem {mm} vs {em}"
                    );
                }
                assert_eq!(mp.power.is_some(), ep.power.is_some());
                if let (Some(mw), Some(ew)) = (mp.power, ep.power) {
                    assert!(
                        (mw - ew).abs() <= unit_bound("watts", ew),
                        "{pctx} power {mw} vs {ew}"
                    );
                }
                assert!(
                    (mp.io - ep.io).abs() <= unit_bound("bytesPerSecond", ep.io),
                    "{pctx} io {} vs {}",
                    mp.io,
                    ep.io
                );
                assert!(
                    (mp.net - ep.net).abs() <= unit_bound("bytesPerSecond", ep.net),
                    "{pctx} net {} vs {}",
                    mp.net,
                    ep.net
                );
                for (d_label, mv_opt, ev_opt) in [
                    ("diskRead", mp.disk_read, ep.disk_read),
                    ("diskWrite", mp.disk_write, ep.disk_write),
                ] {
                    assert_eq!(
                        mv_opt.is_some(),
                        ev_opt.is_some(),
                        "{pctx} {d_label} presence"
                    );
                    if let (Some(mv), Some(ev)) = (mv_opt, ev_opt) {
                        assert!(
                            (mv - ev).abs() <= unit_bound("bytesPerSecond", ev),
                            "{pctx} {d_label} {mv} vs {ev}"
                        );
                    }
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&exact_dir);
    let _ = fs::remove_dir_all(&fallback_dir);
    let _ = fs::remove_dir_all(&merged_dir);
}
