//! Measures live recording and optionally replays real snapshots into 30 full UTC days.
//! cargo +stable-x86_64-pc-windows-msvc run -p argus-core --example history --release -- 60 [--month | --merge-day]
//! `--trace <file>` records a captured trace instead and measures its writes, merge, reopen
//! and queries (options: `--all-procs`, `--breakdown`, `--size-only`, `--merge-day`,
//! `--cadence <s>`, `--frame-gap-ms <ms>`, `--diag`; `--stage-dump <file>` needs
//! `--features seal-breakdown`).
#[path = "history/files.rs"]
mod files;
#[path = "history/sim.rs"]
mod sim;

use argus_core::{
    Collector, MetaStore, Snapshot,
    history::{self, FRAME_MS, HistoryRecorder, RecordGroups, Recording},
};
use files::{copy_dir, print_dir_breakdown, read_trace_file, tear};
use sim::{bench_battery, enrich_desktop_sim};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const DAY: i64 = 86_400_000;
/// The curves the query timings read.
const KEYS: [&str; 8] = [
    "cpu",
    "cpuPeak",
    "memUsed",
    "diskRead",
    "diskWrite",
    "netReceive",
    "netSend",
    "gpu",
];

struct CountingAlloc;
static HEAP_BYTES: AtomicIsize = AtomicIsize::new(0);
static PEAK_HEAP_BYTES: AtomicIsize = AtomicIsize::new(0);
/// The highest heap seen during each worker phase (`history::worker_phase`).
#[cfg(feature = "seal-breakdown")]
static PHASE_PEAK: [AtomicIsize; 16] = [const { AtomicIsize::new(0) }; 16];
/// The most the heap grew within one stay in each worker phase, from where it was when the
/// phase began (as far as allocations show it).
#[cfg(feature = "seal-breakdown")]
static PHASE_RISE: [AtomicIsize; 16] = [const { AtomicIsize::new(0) }; 16];
#[cfg(feature = "seal-breakdown")]
static PHASE_SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(feature = "seal-breakdown")]
static PHASE_ENTRY: AtomicIsize = AtomicIsize::new(0);

#[inline]
fn record_heap_add(delta: isize) {
    let prev = HEAP_BYTES.fetch_add(delta, Ordering::Relaxed);
    let cur = prev + delta;
    if delta > 0 {
        #[cfg(feature = "seal-breakdown")]
        {
            let ph = (history::worker_phase() as usize).min(15);
            PHASE_PEAK[ph].fetch_max(cur, Ordering::Relaxed);
            if PHASE_SEEN.swap(ph as u64, Ordering::Relaxed) != ph as u64 {
                PHASE_ENTRY.store(prev, Ordering::Relaxed);
            }
            PHASE_RISE[ph].fetch_max(cur - PHASE_ENTRY.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        PEAK_HEAP_BYTES.fetch_max(cur, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record_heap_add(layout.size() as isize);
        }
        ptr
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            record_heap_add(layout.size() as isize);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        HEAP_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            record_heap_add(new_size as isize - layout.size() as isize);
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn heap_bytes() -> usize {
    HEAP_BYTES.load(Ordering::Relaxed).max(0) as usize
}

fn reset_peak_heap() -> usize {
    let cur = HEAP_BYTES.load(Ordering::Relaxed).max(0);
    PEAK_HEAP_BYTES.store(cur, Ordering::Relaxed);
    #[cfg(feature = "seal-breakdown")]
    {
        for p in &PHASE_PEAK {
            p.store(cur, Ordering::Relaxed);
        }
        for p in &PHASE_RISE {
            p.store(0, Ordering::Relaxed);
        }
        PHASE_ENTRY.store(cur, Ordering::Relaxed);
    }
    cur as usize
}

fn peak_heap_bytes() -> usize {
    PEAK_HEAP_BYTES.load(Ordering::Relaxed).max(0) as usize
}

fn process_write_bytes() -> u64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut counters = IO_COUNTERS::default();
    if unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) }.is_ok() {
        counters.WriteTransferCount
    } else {
        0
    }
}

fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

/// The value after option `name`, if it parses.
fn option<T: std::str::FromStr>(name: &str) -> Option<T> {
    let pos = std::env::args().position(|a| a == name)?;
    std::env::args().nth(pos + 1)?.parse().ok()
}

fn recording(all_procs: bool) -> Recording {
    Recording {
        groups: RecordGroups::default(),
        processes: if all_procs { 0 } else { 20 },
    }
}

/// The sampler stages that ended since `start` (`history::stage_marks`), as
/// `slot:µs` in the order they ran, each the time since the previous one.
/// Slots 15 and 16 are the worker's last seal start and end: `W` marks a seal
/// running when the call began, `w` one that began during the call.
#[cfg(feature = "seal-breakdown")]
fn stage_summary((start, before): (u64, [u64; 32])) -> String {
    let (_, marks) = history::stage_marks();
    let mut out = String::new();
    if before[15] > before[16] {
        out.push_str(" W");
    } else if marks[15] >= start {
        out.push_str(" w");
    }
    let mut ended: Vec<(usize, u64)> = marks
        .iter()
        .enumerate()
        .filter(|&(i, &t)| t >= start && i < 15)
        .map(|(i, &t)| (i, t))
        .collect();
    ended.sort_by_key(|&(_, t)| t);
    let mut prev = start;
    for (slot, t) in ended {
        out.push_str(&format!(" {slot}:{}", (t - prev) / 1000));
        prev = t;
    }
    out
}

#[cfg(feature = "seal-breakdown")]
fn print_phase_heaps(label: &str, by_phase: &[AtomicIsize; 16]) {
    let text: Vec<String> = by_phase
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{i}:{}", p.load(Ordering::Relaxed)))
        .collect();
    println!("breakdown [{label}]: {}", text.join(" "));
}

/// Median, p95 and largest of `values` (sorted here), in µs.
fn print_costs(label: &str, mut values: Vec<f64>) {
    values.sort_by(f64::total_cmp);
    if let Some(&max) = values.last() {
        println!(
            "{label}: n={}, median {:.1} us, p95 {:.1} us, max {max:.1} us",
            values.len(),
            values[values.len() / 2],
            values[(values.len() - 1) * 95 / 100],
        );
    }
}

/// Reopen latency on five copies of `dir` each, intact and torn: a recorder opens the copy
/// and records `probe`.
fn bench_reopen(
    root: &Path,
    dir: &Path,
    name: &str,
    probe: &Snapshot,
    recording: Recording,
) -> io::Result<()> {
    for (tag, torn) in [("intact", false), ("torn", true)] {
        let mut reopen_ms = Vec::new();
        let mut reopen_writes = 0u64;
        for rep in 0..5 {
            let copy = root.join(format!("{name}-{tag}-{rep}"));
            copy_dir(dir, &copy)?;
            if torn {
                tear(&copy)?;
            }
            let wb = process_write_bytes();
            let t0 = Instant::now();
            let mut rec = HistoryRecorder::new(copy.clone());
            rec.configure(recording);
            rec.record(probe);
            drop(rec);
            reopen_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            if rep == 0 {
                reopen_writes = process_write_bytes().saturating_sub(wb);
            }
            fs::remove_dir_all(&copy)?;
        }
        reopen_ms.sort_by(f64::total_cmp);
        println!(
            "reopen {tag}: median {:.3} ms, max {:.3} ms, write_bytes={reopen_writes}",
            reopen_ms[2], reopen_ms[4]
        );
    }
    Ok(())
}

/// Merges `copy` into minutes, as maintenance does past the raw retention.
fn merge(copy: &Path, recording: Recording) -> io::Result<()> {
    let options = history::HistoryOptions {
        limit: history::HistoryLimit {
            days: None,
            bytes: None,
        },
        recording,
        ..Default::default()
    };
    history::maintain(copy, options, i64::MIN)
}

/// Merging runs below normal priority in the app.
fn lower_priority() -> io::Result<()> {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) }
        .map_err(io::Error::other)
}

fn usage(dir: &Path, recording: Recording) -> history::HistoryUsage {
    let options = history::HistoryOptions {
        recording,
        ..Default::default()
    };
    history::usage_with(dir, options)
}

/// Times the queries of the History page over the 30 days before `end`: curves over three
/// spans, every channel, the process table (from `table_from`), one process's trends over
/// the same range (as AI access asks for them) and the channel catalog.
/// Returns the channel keys, which the trace counts in its resident heap.
fn bench_queries(
    dir: &Path,
    table_from: i64,
    end: i64,
    keys: &[String],
    channels_in: (i64, i64),
) -> Vec<String> {
    for (label, width, bucket) in [
        ("1h", 3_600_000, 10_000),
        ("7d", 7 * DAY, 900_000),
        ("30d", 30 * DAY, 3_600_000),
    ] {
        print!("series {label} 8 keys: ");
        let points = measure(|| history::series(dir, end - width, end - 1, bucket, 0, keys));
        println!("{} points", points.ts.len());
    }
    let all: Vec<_> = history::channels(dir, channels_in.0, channels_in.1)
        .into_iter()
        .map(|c| c.key)
        .collect();
    print!("series 30d, all {} channels: ", all.len());
    measure(|| history::series(dir, end - 30 * DAY, end - 1, 3_600_000, 0, &all));
    print!("table 30d, 96 bins: ");
    let t = measure(|| history::table(dir, table_from, end, "disk", 96));
    println!("{} instances, {} ms", t.processes.len(), t.recorded);
    let pid = t.processes.first().map_or(0, |p| p.pid);
    drop(t);
    print!("one process 30d, 5 trends, 200 bins: ");
    let trends = ["cpu", "mem", "disk", "net", "gpu"];
    let bin = (end - table_from).unsigned_abs().div_ceil(200);
    measure(|| history::tables_of_pid(dir, table_from, end, &trends, bin, pid));
    print!("table 30d, cropped boundaries, 97 bins: ");
    measure(|| history::table(dir, table_from + 1234, end - 2345, "cpu", 97));
    print!("channel catalog 30d: ");
    measure(|| history::channels(dir, end - 30 * DAY, end - 1));
    all
}

/// With `--diag`: how often each system channel and process reading changes from frame to
/// frame, which is what the encodings exploit.
fn print_change_stats(dir: &Path, (from, to): (i64, i64)) {
    use std::collections::{BTreeMap, HashMap, HashSet};
    let frames: Vec<_> = (from..=to)
        .step_by(FRAME_MS as usize)
        .filter_map(|ts| history::frame(dir, ts))
        .collect();
    let mut sys_changes: BTreeMap<String, usize> = BTreeMap::new();
    for w in frames.windows(2) {
        for (k, v1) in &w[1].system {
            let same = match (w[0].system.get(k), v1) {
                (Some(Some(a)), Some(b)) => a.to_bits() == b.to_bits(),
                (Some(None), None) | (None, None) => true,
                _ => false,
            };
            if !same {
                *sys_changes.entry(k.clone()).or_default() += 1;
            }
        }
    }
    let mut ch_vec: Vec<_> = sys_changes.into_iter().collect();
    ch_vec.sort_by_key(|a| std::cmp::Reverse(a.1));
    println!(
        "diag sys changes across {} frames: {:?}",
        frames.len(),
        ch_vec
    );

    let mut prev_set: HashSet<(u32, Option<i64>)> = HashSet::new();
    let mut last_proc: HashMap<(u32, Option<i64>), history::FrameProcess> = HashMap::new();
    let (mut total_rows, mut roster_added, mut first_seen, mut prog_changes) = (0, 0, 0, 0);
    let mut f_counts = [0usize; 11]; // cpu, mem, dr, dw, io, net, th, ha, pw, gpu, gmem
    for (fi, f) in frames.iter().enumerate() {
        if fi > 0 && f.programs != frames[fi - 1].programs {
            prog_changes += 1;
        }
        let cur_set: HashSet<_> = f.processes.iter().map(|p| (p.pid, p.create_time)).collect();
        if fi > 0 {
            roster_added += cur_set.difference(&prev_set).count();
        }
        prev_set = cur_set;
        for p in &f.processes {
            total_rows += 1;
            let key = (p.pid, p.create_time);
            if let Some(old) = last_proc.get(&key) {
                let changed = [
                    p.cpu.to_bits() != old.cpu.to_bits(),
                    p.mem != old.mem,
                    p.disk_read != old.disk_read,
                    p.disk_write != old.disk_write,
                    p.io.to_bits() != old.io.to_bits(),
                    p.net.to_bits() != old.net.to_bits(),
                    p.threads != old.threads,
                    p.handles != old.handles,
                    p.power != old.power,
                    p.gpu.to_bits() != old.gpu.to_bits(),
                    p.gpu_mem != old.gpu_mem,
                ];
                for (n, c) in f_counts.iter_mut().zip(changed) {
                    *n += usize::from(c);
                }
            } else {
                first_seen += 1;
            }
            last_proc.insert(key, p.clone());
        }
    }
    println!(
        "diag proc: total_rows={total_rows} distinct={} first_seen={first_seen} roster_added={roster_added} prog_changes={prog_changes} changed[cpu,mem,dr,dw,io,net,th,ha,pw,gpu,gmem]={f_counts:?}",
        last_proc.len()
    );
}

fn run_trace(root: &Path, trace_path: &str, all_procs: bool, merge_only: bool) -> io::Result<()> {
    let mut snaps = read_trace_file(trace_path)?;
    if snaps.is_empty() {
        return Err(io::Error::other("empty trace file"));
    }
    snaps.sort_by_key(|s| s.timestamp);
    if let Some(csec) = option::<i64>("--cadence").filter(|&v| v > 1) {
        let step_ms = csec * 1000;
        let mut next_keep = i64::MIN;
        snaps.retain(|s| {
            let keep = s.timestamp >= next_keep;
            if keep {
                next_keep = s.timestamp + step_ms;
            }
            keep
        });
    }
    let orig_first = snaps.first().unwrap().timestamp;
    let orig_last = snaps.last().unwrap().timestamp;
    let base_day = orig_first.div_euclid(DAY) * DAY - 30 * DAY;
    // Shift into [base_day + 1h ..) so up to 23h stays within one past UTC day.
    let shift = (base_day + 3_600_000) - orig_first;
    for s in &mut snaps {
        s.timestamp += shift;
    }
    let first_ts = snaps.first().unwrap().timestamp;
    let last_ts = snaps.last().unwrap().timestamp;
    let mean_procs =
        snaps.iter().map(|s| s.processes.len()).sum::<usize>() as f64 / snaps.len() as f64;
    println!(
        "trace loaded: {} snapshots, span {:.1} s, mean {:.1} processes (orig {}..{})",
        snaps.len(),
        (orig_last - orig_first) as f64 / 1e3,
        mean_procs,
        orig_first,
        orig_last
    );

    let recording = recording(all_procs);
    let breakdown_flag = flag("--breakdown");
    let size_only_flag = flag("--size-only");
    let frame_gap_ms = option::<u64>("--frame-gap-ms").filter(|&v| v > 0);
    let dir = history::prepare_directory(&root.join("trace-day"), None)?;

    // Instrumented builds only, allocated up front so the peak below leaves them out
    // (except the stage texts themselves, a few dozen KiB).
    #[cfg(feature = "seal-breakdown")]
    let mut stage_texts: Vec<String> = Vec::with_capacity(snaps.len() / 4);
    #[cfg(feature = "seal-breakdown")]
    let mut frame_heaps: Vec<(usize, usize)> = Vec::with_capacity(snaps.len() / 4);
    #[cfg(feature = "seal-breakdown")]
    history::reset_seal_breakdown();
    let heap_before_rec = reset_peak_heap();
    let write_before = process_write_bytes();
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(recording);

    let mut times = Vec::with_capacity(snaps.len());
    let mut samples = Vec::new();
    let mut writes = Vec::new();
    let mut write_spikes: Vec<(f64, usize, i64)> = Vec::new();
    let mut open_day_us = None;
    let mut last = 0i64;
    let mut frame_idx = 0usize;
    let mut baseline = None;
    let mut heap_after_warm = None;
    let mut heap_at_10m = None;
    let mut hwm_info: (usize, usize, usize) = (0, 0, 0);

    for (idx, s) in snaps.iter().enumerate() {
        #[cfg(feature = "seal-breakdown")]
        let stage_start = history::stage_marks();
        let t = Instant::now();
        rec.record(s);
        let cost = t.elapsed().as_secs_f64() * 1e6;
        if idx == 0 {
            open_day_us = Some(cost);
        }
        let frame_commit = last != 0 && last / FRAME_MS != s.timestamp / FRAME_MS;
        if frame_commit {
            frame_idx += 1;
            writes.push(cost);
            write_spikes.push((cost, frame_idx, s.timestamp - first_ts));
            #[cfg(feature = "seal-breakdown")]
            {
                stage_texts.push(stage_summary(stage_start));
                frame_heaps.push((frame_idx, heap_bytes().saturating_sub(heap_before_rec)));
            }
            heap_after_warm.get_or_insert_with(heap_bytes);
        } else if last != 0 {
            samples.push(cost);
        }
        if breakdown_flag {
            let cur_pk = peak_heap_bytes().saturating_sub(heap_before_rec);
            if cur_pk > hwm_info.0 {
                hwm_info = (cur_pk, idx, frame_idx);
            }
        }
        times.push(cost);
        last = s.timestamp;
        if frame_commit && let Some(gap_ms) = frame_gap_ms {
            std::thread::sleep(Duration::from_millis(gap_ms));
        }
        if idx == 605 || (idx + 1 == snaps.len() && heap_at_10m.is_none()) {
            heap_at_10m = Some((
                heap_bytes().saturating_sub(heap_after_warm.unwrap_or(heap_before_rec)),
                heap_bytes().saturating_sub(heap_before_rec),
                history::recent_memory(&dir).unwrap_or_default(),
            ));
        }
        if s.timestamp - first_ts >= 15_000 && baseline.is_none() {
            baseline = history::range(&dir).map(|(_, t)| (t, history::usage(&dir).bytes));
        }
    }
    let peak_before_drop = peak_heap_bytes().saturating_sub(heap_before_rec);
    drop(rec);
    let peak_recorder_heap = peak_heap_bytes().saturating_sub(heap_before_rec);
    let raw_write_bytes = process_write_bytes().saturating_sub(write_before);

    times.sort_by(f64::total_cmp);
    println!(
        "record: {} samples; mean {:.1} us, median {:.1} us, p95 {:.1} us, max {:.1} us",
        times.len(),
        times.iter().sum::<f64>() / times.len() as f64,
        times[times.len() / 2],
        times[(times.len() - 1) * 95 / 100],
        times.last().unwrap()
    );
    let first_frame_us = writes.first().copied();
    print_costs("in-memory sample", samples);
    print_costs("frame boundary", writes);
    if let Some(s0) = open_day_us {
        println!("open day (s#0): {s0:.1} us");
    }
    if let Some(f1) = first_frame_us {
        println!("first frame boundary (f#1): {f1:.1} us");
    }
    if let (Some(s0), Some(f1)) = (open_day_us, first_frame_us) {
        println!("open + first frame (s#0 + f#1): {:.1} us", s0 + f1);
    }
    if breakdown_flag && !write_spikes.is_empty() {
        write_spikes.sort_by(|a, b| b.0.total_cmp(&a.0));
        print!("top frame boundary spikes:");
        for (us, fidx, rel_ms) in write_spikes.iter().take(10) {
            print!(" f#{fidx}@{:.0}s={us:.0}us", *rel_ms as f64 / 1e3);
        }
        println!();
        #[cfg(feature = "seal-breakdown")]
        {
            for (us, fidx, _) in write_spikes.iter().take(10) {
                println!("  stages f#{fidx} ({us:.0}us): {}", stage_texts[fidx - 1]);
            }
            // Every frame, slowest first: index, offset (ms), cost (µs), heap after it, stages.
            if let Some(path) = option::<PathBuf>("--stage-dump") {
                let mut text = String::new();
                for (us, fidx, rel_ms) in &write_spikes {
                    let heap = frame_heaps.get(fidx - 1).map_or(0, |h| h.1);
                    let stages = &stage_texts[fidx - 1];
                    text.push_str(&format!("{fidx}\t{rel_ms}\t{us:.0}\t{heap}\t{stages}\n"));
                }
                let _ = fs::write(path, text);
            }
            let near = |f: usize| {
                [hwm_info.2, 180, 360, 540]
                    .iter()
                    .any(|&c| f + 3 >= c && f <= c + 2)
            };
            let line: Vec<String> = frame_heaps
                .iter()
                .filter(|(f, _)| near(*f))
                .map(|(f, h)| format!("f#{f}={h}"))
                .collect();
            println!("  heap after frames: {}", line.join(" "));
        }
    }
    if let Some((live_only, total_rec, meta)) = heap_at_10m {
        println!(
            "recent 10m memory: live_samples_heap={live_only} bytes, recorder_total_heap={total_rec} bytes, peak_recorder_heap={peak_recorder_heap} bytes, meta={meta}"
        );
    }
    if breakdown_flag {
        println!(
            "breakdown [peak-heap]: hwm_during_loop={}B (snap#{}, f#{}), before_drop={}B, after_drop={}B",
            hwm_info.0, hwm_info.1, hwm_info.2, peak_before_drop, peak_recorder_heap
        );
        // Seal stage timings need `--features seal-breakdown`; they are not public API.
        #[cfg(feature = "seal-breakdown")]
        {
            println!("breakdown [seal-stages]: {}", history::seal_breakdown());
            print_phase_heaps("phase-peak", &PHASE_PEAK);
            print_phase_heaps("phase-rise", &PHASE_RISE);
        }
    }

    let u = usage(&dir, recording);
    let r = history::range(&dir).ok_or_else(|| io::Error::other("no recorded trace frames"))?;
    let n_frames = (r.1.div_euclid(FRAME_MS) - r.0.div_euclid(FRAME_MS) + 1).max(1);
    let span_ms = (r.1 - r.0 + FRAME_MS).max(FRAME_MS);
    let per_day = |bytes: u64| bytes as f64 * DAY as f64 / span_ms as f64;
    print_dir_breakdown(&dir, "trace-raw");
    if flag("--diag") {
        print_change_stats(&dir, r);
    }
    println!(
        "trace raw: {n_frames} frames ({:.1} min), total={} bytes ({:.1} B/frame), extrap_day={:.0} bytes ({:.3} MB/day), system={}, processes={}, raw_write={} bytes (extrap {:.0}/day), estimate={}/day",
        span_ms as f64 / 60_000.0,
        u.bytes,
        u.bytes as f64 / n_frames as f64,
        per_day(u.bytes),
        per_day(u.bytes) / 1e6,
        u.breakdown.system,
        u.breakdown.processes,
        raw_write_bytes,
        per_day(raw_write_bytes),
        u.estimate.bytes_per_day
    );
    if let Some((a, bytes_a)) = baseline
        && r.1 > a
    {
        let steady_day = (u.bytes.saturating_sub(bytes_a)) as f64 * DAY as f64 / (r.1 - a) as f64;
        println!(
            "trace steady frame growth: {:.0} bytes/day ({:.3} decimal MB/day)",
            steady_day,
            steady_day / 1e6
        );
    }

    if !size_only_flag {
        let mut probe = snaps.last().unwrap().clone();
        probe.timestamp = last_ts + FRAME_MS;
        bench_reopen(root, &dir, "trace-reopen", &probe, recording)?;
    }

    // Minute merge on 3 copies of the trace day.
    let mut merge_times = Vec::new();
    let mut merged_bytes = 0u64;
    let mut last_merge_writes = 0u64;
    lower_priority()?;
    for trial in 1..=3 {
        let copy = root.join(format!("trace-merge-{trial}"));
        copy_dir(&dir, &copy)?;
        let wb = process_write_bytes();
        let t0 = Instant::now();
        merge(&copy, recording)?;
        merge_times.push(t0.elapsed().as_secs_f64() * 1000.0);
        last_merge_writes = process_write_bytes().saturating_sub(wb);
        merged_bytes = history::usage(&copy).bytes;
        if breakdown_flag && trial == 1 {
            print_dir_breakdown(&copy, "trace-merged");
        }
        if trial == 3 && !merge_only && !size_only_flag {
            let (m_end, keys) = (last_ts + 1, KEYS.map(str::to_owned));
            history::sweep_index_cache();
            print!("merged series 1h 8 keys: ");
            let mp =
                measure(|| history::series(&copy, m_end - 3_600_000, m_end - 1, 10_000, 0, &keys));
            println!("{} points", mp.ts.len());
        }
        fs::remove_dir_all(&copy)?;
    }
    merge_times.sort_by(f64::total_cmp);
    println!(
        "trace merge: {} -> {} bytes ({:.2}%), extrap_merged_day={:.0} bytes, median {:.3} ms (max {:.3} ms), merge_write={} bytes, lifecycle_write={} bytes",
        u.bytes,
        merged_bytes,
        100.0 * merged_bytes as f64 / u.bytes.max(1) as f64,
        per_day(merged_bytes),
        merge_times[1],
        merge_times[2],
        last_merge_writes,
        raw_write_bytes + last_merge_writes
    );
    if merge_only || size_only_flag {
        return Ok(());
    }

    drop(snaps);
    history::sweep_index_cache();
    let heap_before_queries = heap_bytes();
    let keys = KEYS.map(str::to_owned);
    let all = bench_queries(&dir, first_ts, last_ts + 1, &keys, (first_ts, last_ts));
    let resident_cache_bytes = heap_bytes().saturating_sub(heap_before_queries);
    println!("trace resident_cache_heap={resident_cache_bytes} bytes");
    drop((keys, all));
    Ok(())
}

fn measure<T>(run: impl Fn() -> T) -> T {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..7 {
        let start = Instant::now();
        last = Some(run());
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    let cold = times[0];
    times.sort_by(f64::total_cmp);
    println!(
        "first {cold:.3} ms, median {:.3} ms, max {:.3} ms",
        times[3], times[6]
    );
    last.unwrap()
}

fn replay(
    root: &Path,
    mut snapshots: Vec<Snapshot>,
    merge_day: bool,
    all_procs: bool,
    nonperiodic: bool,
) -> io::Result<()> {
    use argus_core::hardware::{CpuFanReading, CpuSensors};
    let recording = recording(all_procs);
    let Some(first) = snapshots.first() else {
        return Err(io::Error::other("no replay samples"));
    };
    let day_count = if merge_day { 1 } else { 30 };
    let base = first.timestamp.div_euclid(DAY) * DAY - 30 * DAY;
    // Make optional readings measurable on desktops without batteries or service sensors.
    // Disjoint leaders exercise all six resource rankings.
    for s in &mut snapshots {
        if s.hardware.cpu_sensors.is_none() {
            s.hardware.cpu_sensors = Some(CpuSensors {
                core_voltage: Some(1.1),
                board_fans: vec![CpuFanReading {
                    channel: 1,
                    rpm: 1250.,
                }],
                ..Default::default()
            });
        }
        if s.hardware.batteries.is_empty() {
            s.hardware.batteries.push(bench_battery(-5000, 12000, 36.));
        }
        if !all_procs {
            s.processes.truncate(40);
        }
        for (j, p) in s.processes.iter_mut().enumerate() {
            p.counters_pending = false;
            p.stale = false;
            p.sample_reused = false;
            if j < 40 {
                p.cpu = if j < 6 { 2. + j as f32 } else { 0. };
                p.private_ws = if (6..12).contains(&j) {
                    1 << 30
                } else {
                    1 << 20
                };
                p.io_read = if (12..15).contains(&j) { 1 << 24 } else { 0 };
                p.io_write = 0;
                p.io_other = 0;
                p.gpu = if (15..18).contains(&j) { 10. } else { 0. };
                p.net_sent = if (18..21).contains(&j) { 1 << 20 } else { 0 };
                p.net_received = 0;
                p.disk_read = Some(if (21..24).contains(&j) { 8 << 20 } else { 0 });
                p.disk_write = Some(1024);
                p.gpu_dedicated = Some(1 << 20);
                p.power = Some(p.cpu / 100.);
            }
        }
    }
    let dir = root.join("month");
    history::prepare_directory(&dir, None)?;
    let write_before_replay = process_write_bytes();
    std::thread::scope(|scope| -> io::Result<()> {
        let mut jobs = Vec::new();
        for lane in 0..4.min(day_count) {
            let dir = &dir;
            let mut samples = snapshots.clone();
            jobs.push(scope.spawn(move || -> io::Result<()> {
                for day in (lane..day_count).step_by(4) {
                    let work = dir.join(format!("day-{day}"));
                    history::prepare_directory(&work, None)?;
                    let mut rec = HistoryRecorder::new(work.clone());
                    rec.configure(recording);
                    for i in 0..DAY / FRAME_MS {
                        let n = samples.len();
                        let s = &mut samples[i as usize % n];
                        if nonperiodic {
                            enrich_desktop_sim(s, (day * (DAY / FRAME_MS) + i) as u64 + 10_000);
                            if !all_procs {
                                s.processes.truncate(40);
                            }
                        }
                        s.timestamp = base + day * DAY + i * FRAME_MS;
                        s.system.uptime_ms = (s.timestamp - base + DAY) as u64;
                        rec.record(s);
                    }
                    drop(rec);
                    for file in fs::read_dir(&work)? {
                        let file = file?;
                        if file.file_name() != ".argus-history" {
                            fs::rename(file.path(), dir.join(file.file_name()))?;
                        }
                    }
                    fs::remove_dir_all(work)?;
                }
                Ok(())
            }));
        }
        for job in jobs {
            job.join()
                .map_err(|_| io::Error::other("replay worker stopped"))??;
        }
        Ok(())
    })?;
    let raw_write_bytes = process_write_bytes().saturating_sub(write_before_replay);
    if merge_day {
        let raw = history::usage(&dir).bytes;
        let mut probe = snapshots[0].clone();
        probe.timestamp = base + DAY - FRAME_MS;
        probe.system.uptime_ms = (probe.timestamp - base + DAY) as u64;
        bench_reopen(root, &dir, "reopen", &probe, recording)?;
        let breakdown_flag = flag("--breakdown");
        if breakdown_flag {
            print_dir_breakdown(&dir, "raw-v5");
        }
        lower_priority()?;
        let mut last_merge_writes = 0u64;
        for trial in 1..=3 {
            let copy = root.join(format!("merge-{trial}"));
            copy_dir(&dir, &copy)?;
            let wb = process_write_bytes();
            let start = Instant::now();
            merge(&copy, recording)?;
            let elapsed = start.elapsed();
            last_merge_writes = process_write_bytes().saturating_sub(wb);
            let merged = history::usage(&copy).bytes;
            let points = history::series(&copy, base, base + DAY - 1, 5000, 0, &["cpu".into()]);
            if points.span.len() != 1440 || points.span.iter().any(|&s| s != 60000) {
                return Err(io::Error::other("incomplete minute replay"));
            }
            println!(
                "merge: 17280 frames -> {} minutes, {} -> {} bytes, {:.3}% retained, {:.3} ms/day",
                points.span.len(),
                raw,
                merged,
                100. * merged as f64 / raw as f64,
                elapsed.as_secs_f64() * 1000.
            );
            if breakdown_flag && trial == 1 {
                print_dir_breakdown(&copy, "merged-v6");
            }
        }
        println!(
            "daily write volume: raw_write={} bytes, merge_write={} bytes, lifecycle_total={} bytes",
            raw_write_bytes,
            last_merge_writes,
            raw_write_bytes + last_merge_writes
        );
        return Ok(());
    }
    drop(snapshots);
    history::sweep_index_cache();
    let heap_before_queries = heap_bytes();
    {
        let keys = KEYS.map(str::to_owned);
        bench_queries(&dir, base, base + 30 * DAY, &keys, (base, base + FRAME_MS));
    }
    let resident_cache_bytes = heap_bytes().saturating_sub(heap_before_queries);
    let u = usage(&dir, recording);
    println!(
        "full replay: {} days, {:.3} decimal MB/day, system={}, processes={}",
        u.days,
        u.bytes as f64 / 30e6,
        u.breakdown.system,
        u.breakdown.processes
    );
    println!(
        "replay stats: bytes_per_day={}, write_per_day={}, resident_cache_heap={} bytes, estimate_per_day={}",
        u.bytes / 30,
        raw_write_bytes / 30,
        resident_cache_bytes,
        u.estimate.bytes_per_day
    );
    Ok(())
}

/// A new folder under the temporary directory, named `{name}-{pid}-{time}`.
fn temp_root(name: &str) -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let root = std::env::temp_dir().join(format!("{name}-{}-{stamp}", std::process::id()));
    fs::create_dir(&root)?;
    Ok(root)
}

fn main() -> io::Result<()> {
    let all_procs = flag("--all-procs");
    let merge_day = flag("--merge-day");
    if flag("--trace") {
        let trace_path = option::<String>("--trace")
            .ok_or_else(|| io::Error::other("missing <file> after --trace"))?;
        let root = temp_root("argus-history-trace")?;
        let res = run_trace(&root, &trace_path, all_procs, merge_day);
        let _ = fs::remove_dir_all(&root);
        return res;
    }
    let secs = std::env::args()
        .nth(1)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(60)
        .max(1);
    let root = temp_root("argus-history")?;
    let dir = history::prepare_directory(&root.join("live"), None)?;
    let desktop_sim = flag("--desktop-sim");
    let recording = recording(all_procs);
    let mut collector = Collector::new(MetaStore::new());
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(recording);
    let mut times = Vec::new();
    let mut snaps = Vec::new();
    let mut last = 0;
    let mut baseline = None;
    let mut writes = Vec::new();
    let mut samples = Vec::new();
    let mut collection = Vec::new();
    let mut step = 0u64;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_secs(1));
        let sampling = Instant::now();
        let mut s = collector.sample();
        collection.push(sampling.elapsed().as_secs_f64() * 1e3);
        if desktop_sim {
            step += 1;
            enrich_desktop_sim(&mut s, step);
        }
        let t = Instant::now();
        rec.record(&s);
        let cost = t.elapsed().as_secs_f64() * 1e6;
        if last != 0 {
            if last / FRAME_MS != s.timestamp / FRAME_MS {
                writes.push(cost);
            } else {
                samples.push(cost);
            }
        }
        times.push(cost);
        last = s.timestamp;
        if start.elapsed().as_secs() >= 15 && baseline.is_none() {
            if flag("--breakdown") {
                print_dir_breakdown(&dir, "live-15s");
            }
            baseline = history::range(&dir).map(|(_, t)| (t, history::usage(&dir).bytes));
        }
        if snaps.len() < 12 && times.len() > 1 {
            snaps.push(s);
        }
    }
    if times.is_empty() {
        return Err(io::Error::other("no snapshots collected"));
    }
    times.sort_by(f64::total_cmp);
    println!(
        "record: {} samples; mean {:.1} us, median {:.1} us, max {:.1} us",
        times.len(),
        times.iter().sum::<f64>() / times.len() as f64,
        times[times.len() / 2],
        times.last().unwrap()
    );
    let first_frame_us = writes.first().copied();
    print_costs("in-memory sample", samples);
    print_costs("frame boundary", writes);
    if let Some(f1) = first_frame_us {
        println!("first frame boundary (f#1): {f1:.1} us");
    }
    collection.sort_by(f64::total_cmp);
    println!(
        "collector median {:.2} ms; recorder p95 {:.1} us",
        collection[collection.len() / 2],
        times[(times.len() - 1) * 95 / 100]
    );
    if let (Some((a, bytes)), Some((_, b))) = (baseline, history::range(&dir))
        && b > a
    {
        if flag("--breakdown") {
            print_dir_breakdown(&dir, "live-end");
        }
        println!(
            "live steady frame growth {:.3} decimal MB/day",
            (history::usage(&dir).bytes - bytes) as f64 * DAY as f64 / (b - a) as f64 / 1e6
        );
    }
    print!("incremental live (5 seconds): ");
    let keys = KEYS.map(str::to_owned);
    measure(|| history::series(&dir, last - 5000, last, 1000, 0, &keys));
    drop(rec);
    // The heap of the 10-minute recent sample buffer (600 one-second samples).
    if let Some(first_snap) = snaps.first() {
        let recent_dir = history::prepare_directory(&root.join("recent-mem"), None)?;
        let mut probe_snaps = snaps.clone();
        let base_ts = first_snap.timestamp.div_euclid(DAY) * DAY + 3_600_000;
        let heap_before_rec = heap_bytes();
        let mut rmem = HistoryRecorder::new(recent_dir.clone());
        rmem.configure(recording);
        let mut record = |i: i64| {
            let n = probe_snaps.len();
            let s = &mut probe_snaps[i as usize % n];
            s.timestamp = base_ts + i * 1000;
            s.system.uptime_ms = (3_600_000 + i * 1000) as u64;
            rmem.record(s);
        };
        // One frame (5 s) first, so that file buffers and dictionaries are allocated.
        (0..=5).for_each(&mut record);
        let heap_after_warm = heap_bytes();
        (6..=605).for_each(&mut record);
        let live_only_heap = heap_bytes().saturating_sub(heap_after_warm);
        let total_rec_heap = heap_bytes().saturating_sub(heap_before_rec);
        let recent_info = history::recent_memory(&recent_dir).unwrap_or_default();
        println!(
            "recent 10m memory: live_samples_heap={live_only_heap} bytes, recorder_total_heap={total_rec_heap} bytes, meta={recent_info}"
        );
        drop(rmem);
        fs::remove_dir_all(recent_dir)?;
    }
    let u = usage(&dir, recording);
    let r = history::range(&dir).ok_or_else(|| io::Error::other("no recorded frames"))?;
    let n = r.1.div_euclid(FRAME_MS) - r.0.div_euclid(FRAME_MS) + 1;
    println!(
        "live: {n} frames, {} bytes including dictionaries, pending frame and summaries (estimate {}/day)",
        u.bytes, u.estimate.bytes_per_day
    );
    if merge_day || flag("--month") {
        replay(&root, snaps, merge_day, all_procs, flag("--nonperiodic"))?;
    }
    fs::remove_dir_all(root)
}
