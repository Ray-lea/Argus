//! Full-load and multi-instance process observation benchmark (`WatchRecorder`),
//! isolated into its own test target so `#[global_allocator]` does not affect
//! the `argus-core` unit test binary.
//!
//! Run with:
//! `cargo test -p argus-core --features watch-bench --test watch_bench --release -- --ignored --nocapture`
//! (`WATCH_BENCH_TICK_GAP_MS` sets a pause between ticks, as between real samples).

#![cfg(windows)]

use argus_core::{
    NtBirthTicks, ProcessBirthMs, ProcessRow, Snapshot, history,
    watch::{
        PROGRAM_CAPACITY, PROGRAM_RETENTION_MS, SAMPLE_MS, SeriesQuery, WatchAction, WatchRecorder,
    },
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

struct BenchCountingAlloc;
static BENCH_HEAP_BYTES: AtomicIsize = AtomicIsize::new(0);

#[global_allocator]
static BENCH_ALLOC: BenchCountingAlloc = BenchCountingAlloc;

unsafe impl GlobalAlloc for BenchCountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            BENCH_HEAP_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            BENCH_HEAP_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        BENCH_HEAP_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            BENCH_HEAP_BYTES.fetch_add(
                new_size as isize - layout.size() as isize,
                Ordering::Relaxed,
            );
        }
        new_ptr
    }
}

fn bench_heap() -> usize {
    BENCH_HEAP_BYTES.load(Ordering::Relaxed).max(0) as usize
}

fn bench_write_bytes() -> u64 {
    let mut c = IO_COUNTERS::default();
    if unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut c) }.is_ok() {
        c.WriteTransferCount
    } else {
        0
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn folder(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("argus-watch-bench-{tag}-{}", std::process::id()))
}

fn own_start() -> WatchAction {
    let handle =
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()) }
            .unwrap();
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }.unwrap();
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(handle);
    }
    let ticks =
        ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)) as i64;
    WatchAction::Start {
        pid: std::process::id(),
        create_time: NtBirthTicks(ticks).to_birth_ms(),
        name: "owned-helper.exe".into(),
    }
}

struct TelemetryGen {
    rng_state: u64,
    mem_pages: i64,
    commit_extra_pages: i64,
    ws_extra_pages: i64,
    gpu_pages: i64,
    threads: i32,
    handles: i32,
}

impl TelemetryGen {
    fn new(seed: u64) -> Self {
        Self {
            rng_state: seed,
            mem_pages: 48_000,
            commit_extra_pages: 12_000,
            ws_extra_pages: 16_000,
            gpu_pages: 24_000,
            threads: 28,
            handles: 640,
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.rng_state = self.rng_state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_row(&mut self, pid: u32, create_time: ProcessBirthMs) -> ProcessRow {
        let r = self.next_u64();
        if r & 3 == 0 {
            self.mem_pages = (self.mem_pages + ((r >> 8) % 25) as i64 - 12).clamp(4_000, 300_000);
        }
        if r & 7 == 0 {
            self.commit_extra_pages =
                (self.commit_extra_pages + ((r >> 16) % 17) as i64 - 8).clamp(1_000, 80_000);
            self.ws_extra_pages =
                (self.ws_extra_pages + ((r >> 24) % 21) as i64 - 10).clamp(2_000, 90_000);
        }
        if r & 15 == 0 {
            self.gpu_pages = (self.gpu_pages + ((r >> 32) % 33) as i64 - 16).clamp(0, 131_072);
            self.threads = (self.threads + ((r >> 40) % 5) as i32 - 2).clamp(4, 128);
            self.handles = (self.handles + ((r >> 44) % 19) as i32 - 9).clamp(100, 4_000);
        }
        let r2 = self.next_u64();
        let cpu = if r2 % 10 < 4 {
            0.0
        } else {
            ((r2 >> 8) % 65_000) as f32 / 1_000.0
        };
        let gpu = if r2 % 10 < 6 {
            0.0
        } else {
            ((r2 >> 24) % 45_000) as f32 / 1_000.0
        };
        let disk_read = if (r2 >> 40) % 10 < 7 {
            0
        } else {
            ((r2 >> 44) % 8_192) * 4_096
        };
        let disk_write = if (r2 >> 48) % 10 < 7 {
            0
        } else {
            ((r2 >> 50) % 4_096) * 4_096
        };
        let r3 = self.next_u64();
        let io_read = if r3 % 10 < 5 {
            0
        } else {
            (r3 >> 8) % 5_000_000
        };
        let io_write = if (r3 >> 28) % 10 < 5 {
            0
        } else {
            (r3 >> 32) % 2_000_000
        };
        let net_rx = if (r3 >> 48) % 10 < 6 {
            0
        } else {
            (r3 >> 50) % 4_000_000
        };
        let net_tx = if (r3 >> 52) % 10 < 6 {
            0
        } else {
            (r3 >> 54) % 1_000_000
        };
        let unaligned = if r & 63 == 63 { (r >> 56) & 4095 } else { 0 };
        let priv_ws = (self.mem_pages as u64) * 4096 + unaligned;
        ProcessRow {
            pid,
            create_time,
            name: "owned-helper.exe".into(),
            private_ws: priv_ws,
            commit: priv_ws + (self.commit_extra_pages as u64) * 4096,
            working_set: priv_ws + (self.ws_extra_pages as u64) * 4096,
            cpu,
            gpu,
            gpu_dedicated: Some((self.gpu_pages as u64) * 4096),
            disk_read: Some(disk_read),
            disk_write: Some(disk_write),
            io_read,
            io_write,
            net_received: net_rx,
            net_sent: net_tx,
            threads: self.threads as u32,
            handles: self.handles as u32,
            ..Default::default()
        }
    }

    fn make_single_snap(&mut self, ts: i64, pid: u32, create_time: ProcessBirthMs) -> Snapshot {
        Snapshot {
            seq: 1,
            timestamp: ts,
            system: Default::default(),
            hardware: Default::default(),
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: true,
            local_network: Default::default(),
            processes: vec![self.next_row(pid, create_time)],
        }
    }
}

fn percentiles(samples: &mut [f64]) -> (f64, f64, f64) {
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    (samples[n / 2], samples[(n - 1) * 95 / 100], samples[n - 1])
}

#[test]
#[ignore = "full-load 131,072-point + 7-day 5s + multi-instance watch benchmark; run with --release --ignored --nocapture"]
fn bench_full_load_watch() {
    // -----------------------------------------------------------------------
    // 1. Single-instance 131,072-point full-capacity rollover + queries + reopen
    // -----------------------------------------------------------------------
    let dir = folder("full-cap");
    let _ = fs::remove_dir_all(&dir);
    history::prepare_directory(&dir, None).unwrap();

    let heap_base = bench_heap();
    let write_base = bench_write_bytes();
    let mut rec = WatchRecorder::open(dir.clone()).unwrap();
    rec.action(own_start()).unwrap();
    let fixed_empty_bytes = WatchRecorder::storage_bytes(&dir);
    let view0 = rec.view().unwrap();
    let pid = view0.pid;
    let create_time = view0.create_time;

    let mut tgen = TelemetryGen::new(0x9e37_79b9_7f4a_7c15);
    let end_now = now_ms();
    let persisted_total = PROGRAM_CAPACITY + 64;
    let live_persisted = 120usize;
    let hist_persisted = persisted_total - live_persisted;
    let step_ms = 4_500i64;
    let mut ts = end_now - (hist_persisted as i64 * step_ms) - 600_000;

    let mut persist_cap_us = Vec::with_capacity(2200);
    let mut fixed_one_bytes = 0u64;
    for i in 0..hist_persisted {
        let jitter = ((tgen.next_u64() % 201) as i64) - 100;
        if i > 0 {
            ts += step_ms + jitter;
        }
        let snap = tgen.make_single_snap(ts, pid, create_time);
        rec.__bench_arm_persist();
        let measure_this = i >= hist_persisted - 2_000;
        let t0 = Instant::now();
        rec.record_at_interval(&snap, Duration::from_millis(4_500))
            .unwrap();
        if measure_this {
            persist_cap_us.push(t0.elapsed().as_secs_f64() * 1e6);
        }
        if i == 0 {
            fixed_one_bytes = WatchRecorder::storage_bytes(&dir);
        }
    }

    let mut live_tick_us = Vec::with_capacity(500);
    for tick in 1..=600usize {
        ts += 1_000;
        let snap = tgen.make_single_snap(ts, pid, create_time);
        let persist = tick % 5 == 0;
        if persist {
            rec.__bench_arm_persist();
        }
        let t0 = Instant::now();
        rec.record_at_interval(&snap, Duration::from_secs(1))
            .unwrap();
        let us = t0.elapsed().as_secs_f64() * 1e6;
        if persist {
            persist_cap_us.push(us);
        } else {
            live_tick_us.push(us);
        }
    }

    let active_heap_bytes = bench_heap().saturating_sub(heap_base);
    let total_write_bytes = bench_write_bytes().saturating_sub(write_base);
    let full_disk_bytes = WatchRecorder::storage_bytes(&dir);
    let view = rec.view().unwrap();
    assert_eq!(view.total_points, PROGRAM_CAPACITY);
    let first_ts = view.runs[0].first_ts;
    let last_ts = view.runs[0].last_ts;

    let (p_med, p_p95, p_max) = percentiles(&mut persist_cap_us);
    let (l_med, l_p95, l_max) = percentiles(&mut live_tick_us);

    let keys: Vec<String> = [
        "memory",
        "commit",
        "workingSet",
        "cpu",
        "gpu",
        "diskRead",
        "ioRead",
        "netReceived",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let q_full = SeriesQuery {
        pid,
        create_time,
        from: first_ts,
        to: last_ts,
        bucket: 60_000,
        origin: 0,
        keys: keys.clone(),
    };
    let q_1h = SeriesQuery {
        pid,
        create_time,
        from: last_ts - 3_600_000,
        to: last_ts,
        bucket: 5_000,
        origin: 0,
        keys: keys.clone(),
    };

    let measure_q = |label: &str, f: &dyn Fn() -> history::HistorySeries| {
        let mut times = Vec::with_capacity(7);
        let mut pts = 0;
        for _ in 0..7 {
            let t0 = Instant::now();
            let res = f();
            times.push(t0.elapsed().as_secs_f64() * 1e3);
            pts = res.ts.len();
        }
        let first = times[0];
        times.sort_by(f64::total_cmp);
        println!(
            "watch {label}: first {first:.3} ms, median {:.3} ms, max {:.3} ms ({pts} buckets)",
            times[3], times[6]
        );
    };

    measure_q("query_series active 7d (full)", &|| {
        WatchRecorder::query_series(&dir, &q_full).unwrap()
    });
    measure_q("query_series active 1h", &|| {
        WatchRecorder::query_series(&dir, &q_1h).unwrap()
    });

    drop(view);
    drop(rec);

    measure_q("query_series disk 7d (full)", &|| {
        WatchRecorder::query_series(&dir, &q_full).unwrap()
    });
    measure_q("query_series disk 1h", &|| {
        WatchRecorder::query_series(&dir, &q_1h).unwrap()
    });

    let mut reopen_times = Vec::with_capacity(5);
    let mut reopened_heap = 0usize;
    for rep in 0..5 {
        let hb = bench_heap();
        let t0 = Instant::now();
        let r = WatchRecorder::open(dir.clone()).unwrap();
        reopen_times.push(t0.elapsed().as_secs_f64() * 1e3);
        if rep == 0 {
            reopened_heap = bench_heap().saturating_sub(hb);
            assert_eq!(r.view().unwrap().total_points, PROGRAM_CAPACITY);
        }
        drop(r);
    }
    reopen_times.sort_by(f64::total_cmp);

    println!(
        "watch storage: empty_fixed={fixed_empty_bytes} B, one_point={fixed_one_bytes} B, full_131072={full_disk_bytes} B, gross_per_pt={:.2} B, marginal_per_pt={:.2} B, total_written={total_write_bytes} B",
        full_disk_bytes as f64 / PROGRAM_CAPACITY as f64,
        full_disk_bytes.saturating_sub(fixed_empty_bytes) as f64 / PROGRAM_CAPACITY as f64
    );
    println!(
        "watch memory: active_with_recent_heap={active_heap_bytes} B ({:.2} B/pt), reopened_131072_heap={reopened_heap} B ({:.2} B/pt)",
        active_heap_bytes as f64 / PROGRAM_CAPACITY as f64,
        reopened_heap as f64 / PROGRAM_CAPACITY as f64
    );
    println!(
        "watch record persisted [capacity 131072] (n={}): median {p_med:.1} us, p95 {p_p95:.1} us, max {p_max:.1} us",
        persist_cap_us.len()
    );
    println!(
        "watch record 1s in-memory (n={}): median {l_med:.1} us, p95 {l_p95:.1} us, max {l_max:.1} us",
        live_tick_us.len()
    );
    println!(
        "watch reopen 131072: median {:.3} ms, max {:.3} ms",
        reopen_times[2], reopen_times[4]
    );
    fs::remove_dir_all(&dir).unwrap();

    // -----------------------------------------------------------------------
    // 2. Single-instance 5-second cadence reaching 7-day retention (120,960 pts + 2,048 rollover pts)
    // -----------------------------------------------------------------------
    let dir_7d = folder("7d-5s");
    let _ = fs::remove_dir_all(&dir_7d);
    history::prepare_directory(&dir_7d, None).unwrap();
    let mut rec_7d = WatchRecorder::open(dir_7d.clone()).unwrap();
    rec_7d.action(own_start()).unwrap();
    let v7 = rec_7d.view().unwrap();
    let mut gen7 = TelemetryGen::new(0x517c_c1b7_2722_0a95);
    let pts_7d = (PROGRAM_RETENTION_MS / SAMPLE_MS) as usize; // 120,960
    let extra_7d = 2_048usize;
    let total_7d = pts_7d + extra_7d;
    let mut ts7 = end_now - (total_7d as i64) * SAMPLE_MS;
    let mut persist_7d_us = Vec::with_capacity(extra_7d);
    let mut write_7d_rollover_base = 0u64;

    for i in 0..total_7d {
        let jitter = ((gen7.next_u64() % 101) as i64) - 50;
        if i > 0 {
            ts7 += SAMPLE_MS + jitter;
        }
        let snap = gen7.make_single_snap(ts7, v7.pid, v7.create_time);
        rec_7d.__bench_arm_persist();
        if i == pts_7d {
            write_7d_rollover_base = bench_write_bytes();
        }
        let measure_this = i >= pts_7d;
        let t0 = Instant::now();
        rec_7d
            .record_at_interval(&snap, Duration::from_millis(SAMPLE_MS as u64))
            .unwrap();
        if measure_this {
            persist_7d_us.push(t0.elapsed().as_secs_f64() * 1e6);
        }
    }
    let write_7d_rollover = bench_write_bytes().saturating_sub(write_7d_rollover_base);
    let retained_7d = rec_7d.view().unwrap().total_points;
    let bytes_7d = WatchRecorder::storage_bytes(&dir_7d);
    let (d_med, d_p95, d_max) = percentiles(&mut persist_7d_us);
    println!(
        "watch record persisted [7d 5s expiry, retained={retained_7d}, disk={bytes_7d} B, written_in_2048={write_7d_rollover} B] (n={}): median {d_med:.1} us, p95 {d_p95:.1} us, max {d_max:.1} us",
        persist_7d_us.len()
    );
    drop(rec_7d);
    fs::remove_dir_all(&dir_7d).unwrap();

    // -----------------------------------------------------------------------
    // 3. Multi-instance active observation at full 131,072-point capacity
    //    (including non-multiples of 128: 64, 150, 200, and 512 instances)
    // -----------------------------------------------------------------------
    for n_inst in [64usize, 150usize, 200usize, 512usize] {
        let dir_m = folder(&format!("multi-{n_inst}"));
        let _ = fs::remove_dir_all(&dir_m);
        history::prepare_directory(&dir_m, None).unwrap();
        let mut rec_m = WatchRecorder::open(dir_m.clone()).unwrap();
        rec_m.action(own_start()).unwrap();

        let inst_keys: Vec<(u32, ProcessBirthMs)> = (0..n_inst)
            .map(|k| {
                (
                    (10_000 + k) as u32,
                    ProcessBirthMs::from_raw(1_000_000 + k as i64),
                )
            })
            .collect();
        rec_m.__bench_seed_active_instances(&inst_keys);

        let mut gens: Vec<TelemetryGen> = (0..n_inst)
            .map(|k| TelemetryGen::new(0x1234_5678_9abc_def0u64.wrapping_add(k as u64 * 977)))
            .collect();

        let fill_ticks = PROGRAM_CAPACITY.div_ceil(n_inst);
        let measure_ticks = if n_inst <= 200 { 48usize } else { 24usize };
        let total_ticks = fill_ticks + measure_ticks;
        let step_m = 4_000i64; // Keeps all 131,072 multi-instance points inside 7d window to test pure capacity rollover
        let mut tsm = end_now - (total_ticks as i64) * step_m;

        let mut per_point_us = Vec::with_capacity(measure_ticks);
        let mut per_tick_us = Vec::with_capacity(measure_ticks);
        for tick in 0..total_ticks {
            if tick > 0 {
                tsm += step_m;
            }
            let processes: Vec<ProcessRow> = inst_keys
                .iter()
                .enumerate()
                .map(|(idx, &(p, c))| gens[idx].next_row(p, c))
                .collect();
            let snap = Snapshot {
                seq: 1,
                timestamp: tsm,
                system: Default::default(),
                hardware: Default::default(),
                sessions: Vec::new(),
                leaks: Vec::new(),
                windows: Vec::new(),
                process_network: true,
                local_network: Default::default(),
                processes,
            };
            if tick >= fill_ticks
                && let Some(gap) = std::env::var("WATCH_BENCH_TICK_GAP_MS")
                    .ok()
                    .and_then(|v| v.parse::<u64>().ok())
            {
                std::thread::sleep(Duration::from_millis(gap));
            }
            rec_m.__bench_arm_persist();
            let t0 = Instant::now();
            rec_m
                .record_at_interval(&snap, Duration::from_millis(step_m as u64))
                .unwrap();
            if tick >= fill_ticks {
                let tick_us = t0.elapsed().as_secs_f64() * 1e6;
                per_tick_us.push(tick_us);
                per_point_us.push(tick_us / (n_inst as f64));
            }
        }
        let disk_m = WatchRecorder::storage_bytes(&dir_m);
        let (pt_med, pt_p95, pt_max) = percentiles(&mut per_point_us);
        let (tk_med, tk_p95, tk_max) = percentiles(&mut per_tick_us);
        println!(
            "watch multi-instance [active={n_inst}, disk={disk_m} B] (ticks={measure_ticks}): per_point median {pt_med:.2} us, p95 {pt_p95:.2} us, max {pt_max:.2} us | per_tick median {tk_med:.1} us, p95 {tk_p95:.1} us, max {tk_max:.1} us"
        );
        drop(rec_m);
        fs::remove_dir_all(&dir_m).unwrap();
    }

    // -----------------------------------------------------------------------
    // 4. Slow 2,000 ms background flush simulation with N = 200 active instances:
    //    verifies sampler-thread per-tick latency stays completely decoupled from slow `sync_data`.
    // -----------------------------------------------------------------------
    {
        let n_inst = 200usize;
        let dir_slow = folder("slow-flush-200");
        let _ = fs::remove_dir_all(&dir_slow);
        history::prepare_directory(&dir_slow, None).unwrap();
        let mut rec_s = WatchRecorder::open(dir_slow.clone()).unwrap();
        rec_s.action(own_start()).unwrap();
        let inst_keys: Vec<(u32, ProcessBirthMs)> = (0..n_inst)
            .map(|k| {
                (
                    (20_000 + k) as u32,
                    ProcessBirthMs::from_raw(2_000_000 + k as i64),
                )
            })
            .collect();
        rec_s.__bench_seed_active_instances(&inst_keys);
        let mut gens: Vec<TelemetryGen> = (0..n_inst)
            .map(|k| TelemetryGen::new(0x9876_5432_10fe_dcba_u64.wrapping_add(k as u64 * 613)))
            .collect();

        let fill_ticks = PROGRAM_CAPACITY.div_ceil(n_inst);
        let measure_ticks = 32usize;
        let total_ticks = fill_ticks + measure_ticks;
        let step_s = 4_000i64;
        let mut tss = end_now - (total_ticks as i64) * step_s;

        // Warm up to full capacity (`131,072` points) first, then enable 2,000 ms sync_data delay!
        for tick in 0..fill_ticks {
            if tick > 0 {
                tss += step_s;
            }
            let processes: Vec<ProcessRow> = inst_keys
                .iter()
                .enumerate()
                .map(|(idx, &(p, c))| gens[idx].next_row(p, c))
                .collect();
            let snap = Snapshot {
                seq: 1,
                timestamp: tss,
                system: Default::default(),
                hardware: Default::default(),
                sessions: Vec::new(),
                leaks: Vec::new(),
                windows: Vec::new(),
                process_network: true,
                local_network: Default::default(),
                processes,
            };
            rec_s.__bench_arm_persist();
            rec_s
                .record_at_interval(&snap, Duration::from_millis(step_s as u64))
                .unwrap();
        }

        WatchRecorder::__bench_set_sync_delay_ms(2_000);
        let mut slow_pt_us = Vec::with_capacity(measure_ticks);
        let mut slow_tk_us = Vec::with_capacity(measure_ticks);
        for _ in 0..measure_ticks {
            tss += step_s;
            let processes: Vec<ProcessRow> = inst_keys
                .iter()
                .enumerate()
                .map(|(idx, &(p, c))| gens[idx].next_row(p, c))
                .collect();
            let snap = Snapshot {
                seq: 1,
                timestamp: tss,
                system: Default::default(),
                hardware: Default::default(),
                sessions: Vec::new(),
                leaks: Vec::new(),
                windows: Vec::new(),
                process_network: true,
                local_network: Default::default(),
                processes,
            };
            rec_s.__bench_arm_persist();
            let t0 = Instant::now();
            rec_s
                .record_at_interval(&snap, Duration::from_millis(step_s as u64))
                .unwrap();
            let tick_us = t0.elapsed().as_secs_f64() * 1e6;
            slow_tk_us.push(tick_us);
            slow_pt_us.push(tick_us / (n_inst as f64));
        }
        WatchRecorder::__bench_set_sync_delay_ms(0);

        let disk_s = WatchRecorder::storage_bytes(&dir_slow);
        let (pt_med, pt_p95, pt_max) = percentiles(&mut slow_pt_us);
        let (tk_med, tk_p95, tk_max) = percentiles(&mut slow_tk_us);
        println!(
            "watch slow-flush-2000ms [active={n_inst}, disk={disk_s} B] (ticks={measure_ticks}): per_point median {pt_med:.2} us, p95 {pt_p95:.2} us, max {pt_max:.2} us | per_tick median {tk_med:.1} us, p95 {tk_p95:.1} us, max {tk_max:.1} us"
        );
        assert!(
            tk_max < 250_000.0,
            "sampler thread tick took {tk_max:.1} us under 2,000,000 us slow sync_data"
        );
        drop(rec_s);
        fs::remove_dir_all(&dir_slow).unwrap();
    }
}
