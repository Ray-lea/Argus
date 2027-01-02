//! Fixtures shared by the history tests, and the tests that exercise
//! several parts together.
mod adapters;
mod background_writes;
mod chunk_index;
mod codecs;
mod damage;
mod equivalence;
mod events;
mod frame_summaries;
mod frames_kept_past_failures;
mod fuzz;
mod index_cache;
mod merged_precision;
mod minute_merge;
mod reader_robustness;
mod reader_shortcuts;
mod recorded_frames;
mod recording_off;
// Moving records takes the folder's lease, which only Windows has.
#[cfg(windows)]
mod retention;
mod size_limits;
mod storage;
mod streamed_compression;
#[cfg(windows)]
mod system_disk;
mod tail_replay;
mod tail_resilience;
mod upgrade_from_0_8;
mod value_bounds;
use super::*;
use crate::hardware::Hardware;
use crate::process::ProcessRow;
use crate::system::SystemStats;
use std::time::Duration;

pub(super) fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("argus-history-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    prepare_directory(&dir, None).unwrap();
    dir
}

pub(super) fn proc(pid: u32, name: &str, cpu: f32, mem: u64) -> ProcessRow {
    ProcessRow {
        pid,
        create_time: crate::identity::ProcessBirthMs::from_raw(1),
        name: name.into(),
        cpu,
        private_ws: mem,
        working_set: mem,
        commit: mem,
        gpu_dedicated: Some(0),
        gpu_shared: Some(0),
        threads: 1,
        handles: 1,
        session_id: 1,
        base_priority: 8,
        ..ProcessRow::default()
    }
}

pub(super) fn snapshot(ts: i64, cpu: f32, procs: Vec<ProcessRow>) -> Snapshot {
    Snapshot {
        seq: 0,
        timestamp: ts,
        system: SystemStats {
            cpu,
            mem_used: 8 << 30,
            mem_total: 16 << 30,
            ..Default::default()
        },
        hardware: Hardware::default(),
        processes: procs,
        sessions: Vec::new(),
        leaks: Vec::new(),
        process_network: false,
        local_network: Default::default(),
        windows: Vec::new(),
    }
}

pub(super) fn battery(percent: f32, rate: Option<i32>) -> crate::hardware::BatteryStats {
    crate::hardware::BatteryStats {
        info: std::sync::Arc::new(crate::hardware::BatteryInfo {
            id: "0".to_string(),
            name: String::new(),
            manufacturer: String::new(),
            serial: String::new(),
            chemistry: String::new(),
            designed_capacity: None,
            full_capacity: None,
            cycle_count: None,
            manufactured: None,
        }),
        percent,
        capacity: None,
        rate,
        voltage: None,
        state: if rate.is_some_and(|r| r < 0) {
            "discharging"
        } else {
            "charging"
        },
        plugged_in: false,
        critical: false,
        remaining: None,
        temperature: None,
    }
}

/// A sample whose processes report network use as well.
pub(super) fn snap_with_procs(ts: i64, cpu: f32, procs: Vec<ProcessRow>) -> Snapshot {
    let mut s = snapshot(ts, cpu, procs);
    s.process_network = true;
    s
}

/// A process with network, I/O, disk and power readings.
fn rich_proc(pid: u32, name: &str, cpu: f32, mem: u64, net: u64, io: u64) -> ProcessRow {
    let mut p = proc(pid, name, cpu, mem);
    p.net_received = net;
    p.net_sent = 0;
    p.io_read = io;
    p.io_write = 0;
    p.disk_read = Some(io);
    p.disk_write = Some(0);
    p.power = Some(cpu * 0.02);
    p
}

/// Day of the tests that record in segments ([`seg`]).
const SEG_DAY: i64 = 20_812;
/// 01:01:00 of `SEG_DAY`: the first segments stay inside one quarter hour.
const SEG_BASE: i64 = SEG_DAY * DAY_MS + 3_600_000 + 60_000;
/// Safety net for gates: only reached when the sampler wrongly waits for a held worker.
const WATCHDOG: Duration = Duration::from_secs(60);
/// Bound for waiting on detached workers; they finish at once when nothing holds them.
pub(super) const DETACHED_WAIT: Duration = Duration::from_secs(60);
/// Close budget of tests whose close gives up on a held worker (any budget does).
const GIVE_UP: Duration = Duration::from_millis(50);

/// One `Contoso.exe` process; the CPU reading changes from frame to frame.
fn sample(ts: i64, pid: u32) -> Snapshot {
    snapshot(
        ts,
        10.0 + (ts / FRAME_MS % 7) as f32,
        vec![proc(pid, "Contoso.exe", 1.5, 48 << 20)],
    )
}

/// Records the samples `make` builds, `n` of them 5 s apart from `start`. The last one stays
/// the open frame.
fn record_each(rec: &mut HistoryRecorder, start: i64, n: i64, make: impl Fn(i64) -> Snapshot) {
    for f in 0..n {
        rec.record(&make(start + f * FRAME_MS));
    }
}

/// Records `n` [`sample`]s 5 s apart from `start`. The last one stays the open frame.
fn segment(rec: &mut HistoryRecorder, start: i64, n: i64, pid: u32) {
    record_each(rec, start, n, |ts| sample(ts, pid));
}

/// Start of segment `k`: 12 frames (60 s) and a 120 s gap each, so every segment seals.
fn seg(k: i64) -> i64 {
    SEG_BASE + k * 180_000
}

/// Frames the files of `dir` hold from `from` up to the frame at `to`, read afresh.
fn frames(dir: &Path, from: i64, to: i64) -> usize {
    forget(dir);
    series(dir, from, to, FRAME_MS, from, &["cpu".into()])
        .ts
        .len()
}

/// The `.tail` files first and `.hist` before `.proc`: a copy in this order, taken while the
/// writer runs, holds every frame committed before it.
const WITH_TAILS: [&str; 4] = ["tail", "tail1", "hist", "proc"];
/// The sealed frames alone.
const SEALED_ONLY: [&str; 2] = ["hist", "proc"];

/// Copies the files with extensions `exts` of the segment day from `src` into a fresh `dst`,
/// in that order.
fn copy_day(src: &Path, dst: &Path, exts: &[&str]) {
    let _ = fs::remove_dir_all(dst);
    prepare_directory(dst, None).unwrap();
    let hist = day_path(src, SEG_DAY);
    for ext in exts {
        if let Ok(bytes) = fs::read(hist.with_extension(ext)) {
            fs::write(day_path(dst, SEG_DAY).with_extension(ext), bytes).unwrap();
        }
    }
}

/// Frames in `.hist` alone (sealed), leaving the `.tail` files out.
fn sealed_frames(dir: &Path, tag: &str, from: i64, to: i64) -> usize {
    let copy = temp_dir(tag);
    copy_day(dir, &copy, &SEALED_ONLY);
    let n = frames(&copy, from, to);
    let _ = fs::remove_dir_all(&copy);
    n
}

/// Frames a crash at this moment would keep: a copy with its tails, reopened (replayed).
fn crash_frames(dir: &Path, tag: &str, from: i64, to: i64) -> usize {
    let copy = temp_dir(tag);
    copy_day(dir, &copy, &WITH_TAILS);
    drop(open_day(&copy, SEG_DAY).expect("reopen the crash copy"));
    let n = frames(&copy, from, to);
    let _ = fs::remove_dir_all(&copy);
    n
}

/// The stop marker kind on the segment day's last frame (0: none).
fn last_stop(dir: &Path) -> u8 {
    forget(dir);
    index(&day_path(dir, SEG_DAY))
        .and_then(|idx| idx.last)
        .map_or(0, |s| s.stop)
}

/// Copies every day file of `from` into `to`, as a crash at this moment leaves them.
fn copy_day_files(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name.to_str().is_some_and(|s| s.starts_with("2026-")) {
            let _ = fs::copy(entry.path(), to.join(&name));
        }
    }
}

/// A `.tail` the replay rejects (an instance batch out of order) holding one new frame at `ts`.
fn unreplayable_tail(ts: i64) -> Vec<u8> {
    let mut tail = v5::V5_TAIL_MAGIC.to_vec();
    v5::write_v5_program_batches(&mut tail, 999, &["GapId.exe"]);
    let mut frame = vec![1u8, 253];
    quant::put_svar(&mut frame, ts);
    quant::put_svar(&mut frame, ts);
    quant::put_uvar(&mut frame, 5000);
    frame.extend_from_slice(&[0, 0]);
    v5::write_v5_packet(&mut tail, v5::V5_TAIL_FRAME, &frame);
    tail
}

/// The documented error bound of a stored reading of `unit` near `v` (`promised_bound` in the
/// `quant.rs` tests): a tenth of the smallest step the interface shows, or `1e-4` of the value
/// where that is larger. Units the interface does not round get the relative part only.
fn unit_bound(unit: &str, v: f64) -> f64 {
    let a = v.abs();
    let tenth_step: f64 = match unit {
        // `memory_with` / `size_with`: 1 B below 1 KB, 1 KB below 1 MB, 0.1 MB below 1 GiB,
        // 0.01 GB below 10 GiB, then 0.1 GB.
        "bytes" => {
            if a >= 10.0 * 1_073_741_824.0 {
                10_000_000.0
            } else if a >= 1_073_741_824.0 {
                1_000_000.0
            } else if a >= 1_000_000.0 {
                10_000.0
            } else if a >= 1_000.0 {
                100.0
            } else {
                0.1
            }
        }
        // `rate_shown_with` and `bit_rate`: 1 B/s up to 16 B/s, then 12.5 B/s (0.1 kbps) below
        // 1.25 KB/s, 125 B/s below 125 KB/s, 1 KB/s below 1 MB/s, then 0.1 Mbps.
        "bytesPerSecond" => {
            if a <= 16.0 {
                0.1
            } else if a < 1_250.0 {
                1.25
            } else if a < 125_000.0 {
                12.5
            } else if a < 1_000_000.0 {
                100.0
            } else {
                1_250.0
            }
        }
        // `theme::cpu`: 0.1 % below 10 %, whole percents above.
        "percent" => {
            if a >= 10.0 {
                0.1
            } else {
                0.01
            }
        }
        // Whole degrees.
        "celsius" => 0.1,
        // 0.1 W up to 10 W, whole watts above.
        "watts" => {
            if a > 10.0 {
                0.1
            } else {
                0.01
            }
        }
        // Battery rates shown in 0.1 W.
        "milliwatts" => 10.0,
        "volts" => 0.0001,
        // Disk response in 0.1 ms.
        "milliseconds" => 0.01,
        // Clocks in 0.01 GHz.
        "megahertz" => 1.0,
        // Whole RPM and whole counts.
        "rpm" | "count" => 0.1,
        // Process power estimates: the smallest bucket is 0.1 W wide.
        "power" => 0.01,
        // Process byte rates (`ByteUnit::rate_with`): 1 B/s up to 16 B/s, whole KB/s below
        // 1 MB/s, then 0.1 MB/s.
        "procRate" => {
            if a <= 16.0 {
                0.1
            } else if a < 1_000_000.0 {
                100.0
            } else {
                10_000.0
            }
        }
        _ => 0.0,
    };
    tenth_step.max(a * 1e-4)
}

/// xorshift64: a small deterministic generator. The seed must not be zero.
struct XorShift(u64);

impl XorShift {
    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// SplitMix64: a deterministic generator that takes any seed.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}
