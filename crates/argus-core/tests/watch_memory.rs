//! Regression and heap-allocation test for process observation (`WatchRecorder`)
//! modeled on `watch_probe.rs`: verifies bounded live heap on full-ring open,
//! zero/amortized allocation on single-record expiry, and bounded per-tick
//! allocation during active sub-5s sampling.

#![cfg(windows)]

use argus_core::{
    ProcessBirthMs, ProcessRow, Snapshot, history,
    watch::{FILE_NAME, PROGRAM_CAPACITY, SeriesQuery, WatchAction, WatchRecorder},
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

struct Meter;
static GROSS: AtomicU64 = AtomicU64::new(0);
static FREED: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
static ALLOCATOR: Meter = Meter;

unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            GROSS.fetch_add(layout.size() as u64, Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        FREED.fetch_add(layout.size() as u64, Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
}

fn live_bytes() -> u64 {
    GROSS.load(Relaxed).saturating_sub(FREED.load(Relaxed))
}

fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(2166136261_u32, |hash, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    })
}

fn own_birth_ms() -> ProcessBirthMs {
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
    // Windows FILETIME (100ns since 1601-01-01) -> Unix epoch milliseconds.
    ProcessBirthMs::from_raw(ticks / 10_000 - 11_644_473_600_000)
}

#[test]
fn full_ring_open_expiry_and_active_ticks_avoid_whole_ring_copies() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let dir =
        std::env::temp_dir().join(format!("argus-watch-mem-test-{}-{now}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir(&dir).unwrap();
    history::prepare_directory(&dir, None).unwrap();

    let ring = dir.join(FILE_NAME);
    let first = now - 7 * 24 * 60 * 60 * 1000 + 60_000;
    let mut file = BufWriter::new(File::create_new(&ring).unwrap());
    let meta = br#"{"name":"Example.exe"}"#;
    file.write_all(b"ARGWCH01").unwrap();
    file.write_all(&(meta.len() as u32).to_le_bytes()).unwrap();
    file.write_all(&checksum(meta).to_le_bytes()).unwrap();
    file.write_all(meta).unwrap();
    file.seek(SeekFrom::Start(1 << 20)).unwrap();
    for slot in 0..PROGRAM_CAPACITY {
        let seq = slot as u64 + 1;
        let mut buf = [0_u8; 144];
        buf[..8].copy_from_slice(&seq.to_le_bytes());
        buf[8..16].copy_from_slice(&(first + slot as i64 * 2000).to_le_bytes());
        buf[16..20].copy_from_slice(&1234_u32.to_le_bytes());
        buf[20..28].copy_from_slice(&(first - 10_000).to_le_bytes());
        buf[28..36].copy_from_slice(&(seq * 4096).to_le_bytes());
        buf[124] = 1;
        buf[126..128].copy_from_slice(&1_u16.to_le_bytes());
        let sum = checksum(&buf[..128]);
        buf[128..132].copy_from_slice(&sum.to_le_bytes());
        buf[136..144].copy_from_slice(&(!seq).to_le_bytes());
        file.write_all(&buf).unwrap();
    }
    file.flush().unwrap();
    drop(file);

    let before_open = live_bytes();
    let mut recorder = WatchRecorder::open(dir.clone()).unwrap();
    let open_live_heap = live_bytes() - before_open;
    let view = recorder.view().unwrap();
    assert!(!view.damaged);
    assert_eq!(view.total_points, PROGRAM_CAPACITY);
    println!(
        "open_live_heap_bytes={open_live_heap} entries={}",
        view.total_points
    );
    drop(view);
    // Previously ~58 MiB (60.8M bytes) in 299fd44b and ~29 MiB (30.4M bytes) in 16bc227f.
    assert!(
        open_live_heap < 20 * 1024 * 1024,
        "full-ring open live heap too high: {open_live_heap} bytes"
    );

    let mut snap = Snapshot {
        seq: 0,
        timestamp: 0,
        hardware: Default::default(),
        system: Default::default(),
        processes: Vec::new(),
        leaks: Vec::new(),
        sessions: Vec::new(),
        process_network: false,
        local_network: Default::default(),
        windows: Vec::new(),
    };

    // Exact 12-tick alternating expiry/no-op probe from watch_probe.rs.
    for index in 0..12 {
        snap.timestamp = first + 7 * 24 * 60 * 60 * 1000 + (index / 2) * 2000 + 1;
        let gross_before = GROSS.load(Relaxed);
        let start = Instant::now();
        recorder
            .record_at_interval(&snap, Duration::from_secs(1))
            .unwrap();
        let elapsed_us = start.elapsed().as_micros();
        let alloc = GROSS.load(Relaxed) - gross_before;
        println!(
            "entries={} expiry_count={} allocated_bytes={alloc} elapsed_us={elapsed_us}",
            PROGRAM_CAPACITY - 1 - index as usize / 2,
            u8::from(index % 2 == 0)
        );
        assert_eq!(
            alloc, 0,
            "tick {index} allocated {alloc} bytes during stopped expiry/no-op"
        );
    }
    assert_eq!(recorder.view().unwrap().total_points, PROGRAM_CAPACITY - 6);

    // Cross a full 128-entry chunk boundary: amortized allocation stays tiny and chunk memory frees.
    let gross_before_chunk = GROSS.load(Relaxed);
    for step in 6..140_i64 {
        snap.timestamp = first + 7 * 24 * 60 * 60 * 1000 + step * 2000 + 1;
        recorder
            .record_at_interval(&snap, Duration::from_secs(1))
            .unwrap();
    }
    let chunk_cross_alloc = GROSS.load(Relaxed) - gross_before_chunk;
    assert!(
        chunk_cross_chunk_bounded(chunk_cross_alloc),
        "crossing chunk boundary allocated too much: {chunk_cross_alloc} bytes"
    );
    assert_eq!(
        recorder.view().unwrap().total_points,
        PROGRAM_CAPACITY - 140
    );

    // Verify query_series works against the active published chunked ring.
    let series = WatchRecorder::query_series(
        &dir,
        &SeriesQuery {
            pid: 1234,
            create_time: ProcessBirthMs::from_raw(first - 10_000),
            from: first + 140 * 2000,
            to: first + 150 * 2000,
            bucket: 2000,
            origin: 0,
            keys: vec!["memory".into()],
        },
    )
    .unwrap();
    assert_eq!(series.ts.len(), 11);

    // Now test active per-tick sub-5s updates with 500 accumulated recent samples.
    recorder.action(WatchAction::Delete).unwrap();
    let birth = own_birth_ms();
    recorder
        .action(WatchAction::Start {
            pid: std::process::id(),
            create_time: birth,
            name: "watch-mem-self.exe".into(),
        })
        .unwrap();

    let base_ts = now;
    snap.processes = vec![ProcessRow {
        pid: std::process::id(),
        create_time: birth,
        private_ws: 65_536,
        commit: 131_072,
        ..Default::default()
    }];
    for step in 0..500_i64 {
        snap.timestamp = base_ts + step * 250;
        snap.processes[0].private_ws = 65_536 + step as u64;
        recorder
            .record_at_interval(&snap, Duration::from_millis(250))
            .unwrap();
    }

    // Measure 10 subsequent active ticks: must not copy the 500-sample RecentRun history!
    let mut max_tick_alloc = 0;
    for step in 500..510_i64 {
        snap.timestamp = base_ts + step * 250;
        snap.processes[0].private_ws = 65_536 + step as u64;
        let gross_before = GROSS.load(Relaxed);
        recorder
            .record_at_interval(&snap, Duration::from_millis(250))
            .unwrap();
        let tick_alloc = GROSS.load(Relaxed) - gross_before;
        max_tick_alloc = max_tick_alloc.max(tick_alloc);
    }
    println!("active_500_recent_max_tick_alloc_bytes={max_tick_alloc}");
    // 500 full WatchPoints was ~116 KiB per tick; tail chunk (<=32 CompactPoints) is <= 8 KiB.
    assert!(
        max_tick_alloc < 12 * 1024,
        "active tick copied too much recent history: {max_tick_alloc} bytes"
    );

    let live_series = WatchRecorder::query_series(
        &dir,
        &SeriesQuery {
            pid: std::process::id(),
            create_time: birth,
            from: base_ts,
            to: base_ts + 510 * 250,
            bucket: 1_000,
            origin: 0,
            keys: vec!["memory".into()],
        },
    )
    .unwrap();
    assert_eq!(live_series.ts.len(), 510);

    drop(recorder);
    fs::remove_dir_all(dir).unwrap();
}

fn chunk_cross_chunk_bounded(bytes: u64) -> bool {
    bytes <= 32 * 1024
}
