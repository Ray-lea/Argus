//! The process table of a range: time-weighted totals per instance and
//! their trends, from the summaries where whole ones fit.
//!
//! `query` folds the days into the table, `prepared` and `parallel` fold
//! the days of longer ranges ahead in helper threads.
use super::*;

mod parallel;
mod prepared;
mod query;

pub(super) use query::{TableBinning, TableQuery};
#[cfg(test)]
pub(super) use {
    parallel::set_test_table_panic,
    query::{TrendKey, merge_observation, parse_valid_v5_rolls},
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

pub fn table_sorted(
    dir: &Path,
    from: i64,
    to: i64,
    trend_key: &str,
    trend_points: usize,
    sort: TableSort,
) -> HistoryTable {
    let _read = maintenance::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    published(dir, from, to, trend_key, trend_points, sort, None)
}

/// The instances of one process ID, however little they used and however many
/// there were: a table for each trend, all of the same published history. An
/// ID used again gives a row for each process.
pub fn tables_of_pid(
    dir: &Path,
    from: i64,
    to: i64,
    trend_keys: &[&str],
    trend_points: usize,
    pid: u32,
) -> Vec<HistoryTable> {
    // Held over every table: maintenance between two of them could drop an
    // instance from one trend and not from another.
    let _read = maintenance::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    trend_keys
        .iter()
        .map(|key| published(dir, from, to, key, trend_points, TableSort::Cpu, Some(pid)))
        .collect()
}

/// `table_sorted`, or one ID's table, for a caller that holds `PUBLICATION`.
fn published(
    dir: &Path,
    from: i64,
    to: i64,
    trend_key: &str,
    trend_points: usize,
    sort: TableSort,
    pid: Option<u32>,
) -> HistoryTable {
    if from >= to || trend_points > MAX_POINTS {
        return HistoryTable::default();
    }
    let mut q = TableQuery::new(from, to, trend_key, trend_points);
    q.only = pid;
    // Days are loaded one after another, or a few ahead for longer ranges,
    // so that a long range never holds every day's index at once.
    let (first_day, last_day) = (from.div_euclid(DAY_MS), (to - 1).div_euclid(DAY_MS));
    let entries = if first_day == last_day {
        day_entry(dir, first_day)
    } else {
        day_entries_in(dir, first_day, last_day)
    };
    if entries.len() >= 4 {
        if !parallel::fold_days(&mut q, &entries, trend_key) {
            return HistoryTable::default();
        }
    } else {
        for e in &entries {
            let Some(idx) = index_entry(e) else {
                continue;
            };
            q.day(&e.path, e.day, idx);
            if q.exhausted {
                return HistoryTable::default();
            }
        }
    }
    let adapters: Vec<Option<&str>> = q.adapters.iter().map(|id| Some(id.as_str())).collect();
    let bytes = |v: f64| (v / 1000.).round() as u64;
    let disk_bytes =
        |t: &Totals| u128::from(t.read.map_or(0, bytes)) + u128::from(t.write.map_or(0, bytes));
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
        }
        .then_with(|| b.cpu.total_cmp(&a.cpu))
        .then_with(|| b.io.total_cmp(&a.io))
        .then_with(|| b.mem.cmp(&a.mem))
        .then_with(|| ia.pid.cmp(&ib.pid))
        .then_with(|| ia.created.cmp(&ib.created))
        .then_with(|| ia.name.cmp(&ib.name))
    });
    let recorded = q.recorded;
    let processes = rows
        .into_iter()
        .take(if pid.is_some() { usize::MAX } else { 500 })
        .map(|(id, row)| {
            let t = row.totals;
            let (gpu_adapters, gpu_untold) = by_id(&t.gpu_shares, &adapters, 1. / recorded as f64);
            TableProcess {
                gpu_adapters,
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
                power: (t.power_ms > 0).then(|| t.power / t.power_ms as f64),
                threads: t.threads,
                handles: t.handles,
                first: t.first,
                last: t.last,
                seen: t.seen,
                trend: {
                    let mut points = vec![None; trend_points];
                    for (bin, v, n) in row.trend {
                        points[bin] = Some(v / n as f64);
                    }
                    points
                },
            }
        })
        .collect();
    HistoryTable {
        recorded,
        processes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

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
        let [one, cpu] = &tables_of_pid(&dir, from, to, &["mem", "cpu"], 5, 7)[..] else {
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
            tables_of_pid(&dir, from, to, &["mem"], 5, 8)[0]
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
        let told = tables_of_pid(&dir, base, to, &["mem"], 1, 7);
        assert_eq!(told[0].processes.len(), 502);
        fs::remove_dir_all(dir).unwrap();
    }
}
