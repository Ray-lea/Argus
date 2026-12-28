//! The process table of a range: time-weighted totals per instance and
//! their trends, from the summaries where whole ones fit.
//!
//! `query` folds the days into the table, `prepared` and `parallel` fold
//! the days of longer ranges ahead in helper threads.
use super::*;

mod parallel;
mod prepared;
mod query;

pub(super) use query::{TableBinning, TableQuery, TrendKey};
#[cfg(test)]
pub(super) use {
    parallel::set_test_table_panic,
    query::{merge_observation, parse_valid_v5_rolls},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TableSort {
    Cpu,
    CpuPeak,
    Memory,
    Disk,
    Network,
    Gpu,
    Npu,
}

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistoryTable {
    pub recorded: i64,
    pub processes: Vec<TableProcess>,
}
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TableProcess {
    pub name: String,
    pub pid: u32,
    pub create_time: Option<i64>,
    pub cpu: f64,
    pub cpu_max: f64,
    pub mem: u64,
    pub io: u64,
    pub net: Option<u64>,
    pub disk: Option<u64>,
    pub disk_read: Option<u64>,
    pub disk_write: Option<u64>,
    pub gpu: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npu: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub npu_adapters: Vec<GpuAdapterUse>,
    /// `gpu` on each adapter, over all recorded time like it (`FrameProcess::gpu_adapters`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gpu_adapters: Vec<GpuAdapterUse>,
    /// The part of `gpu` recorded without its adapter (`FrameProcess::gpu_untold`).
    pub gpu_untold: f64,
    pub gpu_mem: Option<u64>,
    pub power: Option<f64>,
    pub threads: Option<u32>,
    pub handles: Option<u32>,
    pub first: i64,
    pub last: i64,
    pub seen: i64,
    pub trend: Vec<Option<f64>>,
}

/// CPU and GPU are time-weighted over all recorded time. An omitted instance
/// contributes zero. Trends average only its observed intervals; absent bins are null.
pub fn table(dir: &Path, from: i64, to: i64, trend_key: &str, trend_points: usize) -> HistoryTable {
    table_sorted(dir, from, to, trend_key, trend_points, TableSort::Cpu)
}

/// `day_entries_in(dir, day, day)` without listing the folder: that takes
/// the newest day's file and tails from their own metadata anyway, as this
/// does for the one day asked for.
fn day_entry(dir: &Path, day: i64) -> Vec<DayEntry> {
    let path = day_path(dir, day);
    let Some(meta) = history_read(&path, metadata(&path)) else {
        return Vec::new();
    };
    let tails = stat_tails(&path);
    vec![DayEntry {
        day,
        len: meta.len(),
        modified: meta.modified().ok(),
        created: meta.created().ok(),
        tails,
        path,
    }]
}

const TABLE_LIMIT: usize = 500;

pub fn table_sorted(
    dir: &Path,
    from: i64,
    to: i64,
    trend_key: &str,
    trend_points: usize,
    sort: TableSort,
) -> HistoryTable {
    let keys = [TrendKey::of(trend_key)];
    let q = TableQuery::new(from, to, &keys, trend_points);
    read_tables(dir, q, sort, TABLE_LIMIT).swap_remove(0)
}

/// Recorded processes matching an executable name, ranked before the table
/// limit. Like `table_sorted` with no trend points when no name is given.
pub fn ranked_processes(
    dir: &Path,
    from: i64,
    to: i64,
    sort: TableSort,
    name: Option<&str>,
) -> HistoryTable {
    let mut q = TableQuery::new(from, to, &[TrendKey::Cpu], 0);
    q.name = name.filter(|s| !s.is_empty()).map(str::to_lowercase);
    read_tables(dir, q, sort, TABLE_LIMIT).swap_remove(0)
}

/// The instances of one process ID, however little they used and however many
/// there were: a table for each trend, with the same rows in the same order,
/// all from one reading of the history. An ID used again gives a row for each
/// process. The trends are in buckets of `bucket` ms, the last cut at `to`.
pub fn tables_of_pid(
    dir: &Path,
    from: i64,
    to: i64,
    trend_keys: &[&str],
    bucket: u64,
    pid: u32,
) -> Vec<HistoryTable> {
    let keys: Vec<_> = trend_keys.iter().map(|key| TrendKey::of(key)).collect();
    let bucket = bucket.max(1);
    let points = to.abs_diff(from).div_ceil(bucket);
    let mut q = TableQuery::new(from, to, &keys, points as usize);
    q.bins_end = from.saturating_add_unsigned(points.saturating_mul(bucket));
    q.only = Some(pid);
    read_tables(dir, q, TableSort::Cpu, usize::MAX)
}

/// The table of `q`, with at most `limit` rows, once for each of its trends.
fn read_tables(
    dir: &Path,
    mut q: TableQuery<'_>,
    sort: TableSort,
    limit: usize,
) -> Vec<HistoryTable> {
    let (from, to, trend_points) = (q.from, q.to, q.points);
    let trends = q.trend_keys.len();
    let mut tables = vec![HistoryTable::default(); trends];
    if from >= to || trend_points > MAX_POINTS {
        return tables;
    }
    let _read = publication::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    // Days are loaded one after another, or a few ahead for longer ranges,
    // so that a long range never holds every day's index at once.
    let (first_day, last_day) = (from.div_euclid(DAY_MS), (to - 1).div_euclid(DAY_MS));
    let entries = if first_day == last_day {
        day_entry(dir, first_day)
    } else {
        day_entries_in(dir, first_day, last_day)
    };
    if entries.len() >= 4 {
        if !parallel::fold_days(&mut q, &entries) {
            return tables;
        }
    } else {
        for e in &entries {
            let Some(idx) = index_entry(e) else {
                continue;
            };
            q.day(&e.path, e.day, idx);
            if q.exhausted {
                return tables;
            }
        }
    }
    let adapters: Vec<Option<&str>> = q.adapters.iter().map(|id| Some(id.as_str())).collect();
    let bytes = |v: f64| (v / 1000.).round() as u64;
    let disk_bytes =
        |t: &Totals| u128::from(t.read.map_or(0, bytes)) + u128::from(t.write.map_or(0, bytes));
    let npu_slot = q.npu_slot;
    let mut rows = q.rows;
    rows.sort_unstable_by(|(ia, a), (ib, b)| {
        let (a, b) = (&a.totals, &b.totals);
        match sort {
            TableSort::Cpu => std::cmp::Ordering::Equal,
            TableSort::CpuPeak => b.cpu_max.total_cmp(&a.cpu_max),
            TableSort::Memory => b.mem.cmp(&a.mem),
            TableSort::Disk => disk_bytes(b).cmp(&disk_bytes(a)),
            TableSort::Network => finite(b.net)
                .map_or(0, bytes)
                .cmp(&finite(a.net).map_or(0, bytes)),
            TableSort::Gpu => b.gpu.total_cmp(&a.gpu),
            TableSort::Npu => b
                .gpu_shares
                .value(npu_slot)
                .partial_cmp(&a.gpu_shares.value(npu_slot))
                .unwrap_or(std::cmp::Ordering::Equal),
        }
        .then_with(|| b.cpu.total_cmp(&a.cpu))
        .then_with(|| b.io.total_cmp(&a.io))
        .then_with(|| b.mem.cmp(&a.mem))
        .then_with(|| ia.pid.cmp(&ib.pid))
        .then_with(|| ia.created.cmp(&ib.created))
        .then_with(|| ia.name.cmp(&ib.name))
    });
    let recorded = q.recorded;
    for table in &mut tables {
        table.recorded = recorded;
    }
    for (id, row) in rows.into_iter().take(limit) {
        let t = row.totals;
        let (gpu_adapters, gpu_untold, npu, npu_adapters) =
            by_id(&t.gpu_shares, &adapters, 1. / recorded as f64);
        let process = TableProcess {
            gpu_adapters,
            npu,
            npu_adapters,
            gpu_untold,
            name: id.name.to_string(),
            pid: id.pid,
            create_time: (id.created > 0).then_some(id.created),
            cpu: t.cpu / recorded as f64,
            cpu_max: t.cpu_max,
            mem: t.mem,
            io: bytes(t.io),
            net: finite(t.net).map(bytes),
            disk: (t.disk_ms > 0).then(|| bytes(t.disk)),
            disk_read: t.read.map(bytes),
            disk_write: t.write.map(bytes),
            gpu: t.gpu / recorded as f64,
            gpu_mem: t.gpu_mem,
            power: (t.power_ms > 0).then_some(t.power / t.power_ms as f64),
            threads: t.threads,
            handles: t.handles,
            first: t.first,
            last: t.last,
            seen: t.seen,
            trend: Vec::new(),
        };
        for (k, table) in tables.iter_mut().enumerate() {
            let mut trend = vec![None; trend_points];
            for bin in row.trend.chunks(trends) {
                let (bin, v, n) = bin[k];
                trend[bin] = (n > 0).then_some(v / n as f64);
            }
            table.processes.push(TableProcess {
                trend,
                ..process.clone()
            });
        }
    }
    tables
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn unrelated_instances_do_not_exhaust_a_filtered_table() {
        let dir = temp_dir("name-high-churn");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.configure(Recording {
            processes: 0,
            ..Default::default()
        });
        // More than MAX_INSTANCES across four days, which also exercises
        // the parallel reader. Only one instance matches the query.
        for day in 0..4 {
            for frame in 0..41 {
                let offset = (day * 41 + frame) * 400;
                let mut rows: Vec<_> = (0..400)
                    .map(|p| proc((1000 + p + offset) as u32, "busy.exe", 0.1, 4096))
                    .collect();
                rows.push(proc(7, "quiet.exe", 0., 1024));
                rec.record(&snapshot(base + day * DAY_MS + frame * 5000, 1., rows));
            }
        }
        drop(rec);
        let quiet = ranked_processes(&dir, base, base + 4 * DAY_MS, TableSort::Cpu, Some("QUIET"));
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(quiet.processes.len(), 1);
        assert_eq!(quiet.processes[0].pid, 7);
    }

    #[test]
    fn npu_history_preserves_gpu_usage_without_per_gpu_channels() {
        let dir = temp_dir("npu-mixed");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.configure(Recording {
            groups: RecordGroups {
                gpus: false,
                ..Default::default()
            },
            processes: 0,
        });
        for i in 0..12 {
            let mut p = proc(12, "mixed.exe", 12., 8192);
            p.gpu = 18.;
            p.npu = Some(Arc::new(crate::gpu_process::NpuUsage {
                util: if i < 6 { 0. } else { 54. },
                ..Default::default()
            }));
            let mut s = snapshot(base + i * 5000, 1., vec![p]);
            s.hardware.npus.push(crate::hardware::NpuStats {
                id: "12".into(),
                name: "Contoso".into(),
                util: Some(54.),
            });
            rec.record(&s);
        }
        drop(rec);
        for (offset, load) in [(10_000, 0.), (40_000, 54.)] {
            let f = frame(&dir, base + offset).unwrap();
            assert_eq!(f.processes[0].npu, Some(load));
            assert_eq!(f.processes[0].gpu, 18.);
            assert_eq!(f.processes[0].gpu_untold, 18.);
            assert!(f.processes[0].gpu_adapters.is_empty());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn npu_process_and_device_history_survive_reopen_with_an_idle_gpu() {
        use crate::gpu_process::{GpuEngineUsage, NpuUsage};
        use crate::hardware::NpuStats;
        let dir = temp_dir("npu-table");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..24 {
            let mut p = proc(12, "worker.exe", 2., 8192);
            p.npu = Some(Arc::new(NpuUsage {
                util: 32.,
                engine: None,
                engines: vec![GpuEngineUsage {
                    id: "42:0:0".into(),
                    name: "Compute".into(),
                    util: 32.,
                }],
            }));
            let mut s = snapshot(
                base + i * 5000,
                1.,
                vec![p, proc(18, "other.exe", 15., 8192)],
            );
            s.hardware.npus = vec![
                NpuStats {
                    id: "42".into(),
                    name: "Contoso Neural".into(),
                    util: Some(38.),
                },
                NpuStats {
                    id: "43".into(),
                    name: "Contoso Neural".into(),
                    util: None,
                },
            ];
            rec.record(&s);
        }
        drop(rec);
        let f = frame(&dir, base + 10_000).unwrap();
        assert_eq!(f.system["npu"], Some(38.));
        assert_eq!(f.system.keys().filter(|k| k.starts_with("npu.")).count(), 2);
        let p = f.processes.iter().find(|p| p.pid == 12).unwrap();
        assert_eq!(p.npu, Some(32.));
        assert_eq!(p.npu_adapters.len(), 1);
        assert!(p.gpu_adapters.is_empty());
        assert_eq!(p.gpu, 0.);
        let t = table_sorted(&dir, base, base + 60_000, "npu", 3, TableSort::Npu);
        assert_eq!(t.processes[0].pid, 12);
        assert_eq!(t.processes[0].npu, Some(32.));
        assert_eq!(t.processes[0].trend, [Some(32.); 3]);
        assert_eq!(t.processes[1].npu, None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn table_clips_spans_and_agrees_with_saved_rollups() {
        let dir = temp_dir("table");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..360 {
            let mut p = proc(12, "worker.exe", 20., 8192);
            p.io_read = 80;
            p.disk_read = Some(60);
            p.disk_write = (i != 0).then_some(40);
            p.power = (i % 2 == 0).then_some(0.5);
            p.gpu = 8.;
            p.gpu_dedicated = Some(4096);
            p.net_sent = 10;
            p.threads = 3;
            p.handles = 17;
            let mut s = snapshot(
                base + i * 5000,
                1.,
                if i % 3 == 2 { vec![] } else { vec![p] },
            );
            if i == 0 {
                s.processes[0].gpu_dedicated = None;
            }
            rec.record(&s);
        }
        drop(rec);
        let t = table(&dir, base + 2500, base + 15_000, "cpu", 5);
        assert_eq!(t.recorded, 12500);
        let p = &t.processes[0];
        assert_eq!(p.seen, 7500);
        assert_eq!(p.cpu, 12.);
        assert_eq!(p.gpu, 4.8);
        assert_eq!(p.power, Some(0.5));
        assert_eq!(
            (p.io, p.disk_read, p.disk_write, p.disk, p.net),
            (600, Some(450), Some(200), Some(500), Some(75))
        );
        assert_eq!(p.gpu_mem, Some(4096));
        assert_eq!(p.trend, [Some(20.), Some(20.), Some(20.), None, None]);
        assert_eq!((p.threads, p.handles), (Some(3), Some(17)));
        let end = base + 1_800_000;
        let rolled = serde_json::to_value(table(&dir, base, end, "disk", 2)).unwrap();
        fs::remove_file(day_path(&dir, 20_737).with_extension("roll")).unwrap();
        assert_eq!(
            rolled,
            serde_json::to_value(table(&dir, base, end, "disk", 2)).unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn one_process_id_is_told_past_the_row_limit_and_over_many_days() {
        let dir = temp_dir("table-pid");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.configure(Recording {
            processes: 0,
            ..Default::default()
        });
        // Five days, so that the days are folded ahead by helper threads.
        for day in 0..5 {
            for i in 0..3 {
                let mut rows: Vec<_> = (1000..1510)
                    .map(|pid| proc(pid, "busy.exe", 0.1, 4096))
                    .collect();
                rows.push(proc(7, "quiet.exe", 0., 1024 * (day as u64 + 1)));
                rec.record(&snapshot(base + day * DAY_MS + i * 5000, 1., rows));
            }
        }
        drop(rec);
        let (from, to) = (base, base + 5 * DAY_MS);
        let all = table(&dir, from, to, "mem", 5);
        assert_eq!(all.processes.len(), 500);
        assert!(all.processes.iter().all(|p| p.pid != 7));
        let day = DAY_MS as u64;
        let [one, cpu] = &tables_of_pid(&dir, from, to, &["mem", "cpu"], day, 7)[..] else {
            panic!("a table for each trend");
        };
        assert_eq!(cpu.processes[0].trend, [Some(0.); 5]);
        assert_eq!(one.recorded, all.recorded);
        assert_eq!(one.processes.len(), 1);
        assert_eq!(one.processes[0].name, "quiet.exe");
        assert_eq!(
            one.processes[0].trend,
            [1024., 2048., 3072., 4096., 5120.].map(Some)
        );
        assert!(
            tables_of_pid(&dir, from, to, &["mem"], day, 8)[0]
                .processes
                .is_empty()
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn every_process_that_shared_an_id_is_told() {
        let dir = temp_dir("table-pid-reused");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.configure(Recording {
            processes: 0,
            ..Default::default()
        });
        for i in 0..502 {
            let mut p = proc(7, "again.exe", 0.1, 4096);
            p.create_time = crate::identity::ProcessBirthMs::from_raw(base + i * 5000);
            rec.record(&snapshot(base + i * 5000, 1., vec![p]));
        }
        drop(rec);
        let to = base + 502 * 5000;
        assert_eq!(table(&dir, base, to, "mem", 1).processes.len(), 500);
        let told = tables_of_pid(&dir, base, to, &["mem"], 502 * 5000, 7);
        assert_eq!(told[0].processes.len(), 502);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Each trend of `tables_of_pid` is, with the totals beside it, the row
    /// that the table of every process has for that trend.
    fn assert_as_in_the_tables(dir: &Path, from: i64, to: i64, points: usize) {
        let keys = ["cpu", "mem", "disk", "net", "gpu"];
        let bucket = to.abs_diff(from) / points as u64;
        let told = tables_of_pid(dir, from, to, &keys, bucket, 7);
        assert_eq!(told.len(), keys.len());
        for (key, told) in keys.iter().zip(told) {
            let mut all = table(dir, from, to, key, points);
            all.processes.retain(|p| p.pid == 7);
            assert_eq!(all.processes.len(), 1);
            assert_eq!(
                serde_json::to_value(told).unwrap(),
                serde_json::to_value(all).unwrap(),
                "{key} in {from}..{to}"
            );
        }
    }

    #[test]
    fn trends_read_together_are_those_of_the_table_of_each() {
        let dir = temp_dir("table-pid-trends");
        let first = 20_737;
        let base = first * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for day in 0..6 {
            // Long enough for a saved summary, and frames past the last one.
            for i in 0..80 {
                let v = (i + day) as u64;
                let mut p = proc(7, "worker.exe", (v % 9) as f32, 4096 * (v + 1));
                // Not measured in every frame, nor always both of them.
                p.disk_read = (i % 3 != 0).then_some(100 * v);
                p.disk_write = (i % 4 != 0).then_some(10 * v);
                p.net_received = 30 * v;
                p.gpu = (v % 5) as f32;
                let mut rows = vec![proc(8, "other.exe", 50., 1 << 20)];
                if i % 7 != 0 {
                    rows.push(p);
                }
                rec.record(&snapshot(base + day * DAY_MS + i * FRAME_MS, 1., rows));
            }
        }
        drop(rec);
        let check = || {
            // One day, days read one after another, and days folded ahead;
            // bins of whole minutes and bins that cut frames and minutes.
            for days in [1, 3, 6] {
                assert_as_in_the_tables(&dir, base, base + days * DAY_MS, 24);
                assert_as_in_the_tables(&dir, base, base + days * DAY_MS, 1440);
                let to = base + (days - 1) * DAY_MS + 301_500;
                assert_as_in_the_tables(&dir, base + 1500, to, 100);
            }
        };
        check();
        for day in first..first + 5 {
            minute::merge(&dir, day, 20).unwrap();
            assert!(minute::is_merged(&day_path(&dir, day)).unwrap());
        }
        check();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_process_s_totals_and_last_bucket_stop_at_the_end_of_the_range() {
        let dir = temp_dir("table-pid-end");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..6 {
            let p = proc(7, "grows.exe", 10. * i as f32, 1024 * (i as u64 + 1));
            rec.record(&snapshot(base + i * FRAME_MS, 1., vec![p]));
        }
        drop(rec);
        // The second bucket would go on to the sixth frame.
        let told = tables_of_pid(&dir, base, base + 20_000, &["cpu"], 15_000, 7);
        assert_eq!(told[0].recorded, 20_000);
        let p = &told[0].processes[0];
        assert_eq!((p.cpu, p.cpu_max, p.mem), (15., 30., 4096));
        assert_eq!(p.last, base + 15_000);
        assert_eq!(p.trend, [Some(10.), Some(30.)]);
        fs::remove_dir_all(dir).unwrap();
    }
}
