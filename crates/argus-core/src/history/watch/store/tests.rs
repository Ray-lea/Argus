//! Core rolling-store lifecycle, retention pruning, invalid-file rejection, and `v1 -> v2`
//! upgrade tests, plus shared fixtures used across `store` test modules.

use super::legacy::{LEGACY_HEADER, LEGACY_RECORD};
use super::*;

pub(super) fn meta() -> Metadata {
    Metadata {
        name: "same.exe".into(),
        program: Some(ProgramIdentity {
            native_path: "\\Device\\disk\\one\\same.exe".into(),
            display_path: "C:\\one\\same.exe".into(),
        }),
    }
}

pub(super) fn point(ts: i64, value: u64) -> WatchPoint {
    WatchPoint {
        memory: Some(value),
        commit: Some(value + 1),
        working_set: Some(value + 2),
        cpu: Some(12.5),
        gpu: Some(4.25),
        npu: None,
        gpu_memory: Some(value + 3),
        disk_read: Some(value + 4),
        disk_write: Some(value + 5),
        io_read: Some(value + 6),
        io_write: Some(value + 7),
        net_received: Some(value + 8),
        net_sent: Some(value + 9),
        threads: Some(16),
        handles: Some(256),
        ..WatchPoint::marker(ts, WatchState::Recording)
    }
}

pub(super) fn path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "argus-watch-store-{}-{tag}.bin",
        std::process::id()
    ))
}

pub(super) fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

pub(super) fn high_entropy_point(ts: i64, r: u64, alt: bool) -> WatchPoint {
    let rate_a = if alt {
        100_123 + (r % 90_000)
    } else {
        ((1u64 << 44) + ((r & 0x1FFF) << 31)) & !4095
    };
    let rate_b = if alt {
        ((1u64 << 42) + (((r >> 13) & 0x1FFF) << 29)) & !4095
    } else {
        135_791 + ((r >> 24) % 80_000)
    };
    let mem_high = if alt { 1u64 << 63 } else { 0 };
    WatchPoint {
        ts,
        memory: Some(mem_high | (250_000 * 4096 + (r % 1_000_003))),
        commit: Some(mem_high | (310_000 * 4096 + ((r >> 7) % 1_000_033))),
        working_set: Some((mem_high ^ (1u64 << 63)) | (280_000 * 4096 + ((r >> 13) % 1_000_037))),
        cpu: Some(200.0 + ((r % 99_999) as f32) / 100.0),
        gpu: Some(200.0 + (((r >> 11) % 99_999) as f32) / 100.0),
        npu: None,
        gpu_memory: Some(mem_high | (64_000 * 4096 + ((r >> 17) % 500_009))),
        disk_read: Some(rate_a),
        disk_write: Some(rate_b),
        io_read: Some(rate_a + 4096),
        io_write: Some(rate_b + 4096),
        net_received: Some(rate_a + 8192),
        net_sent: Some(rate_b + 8192),
        threads: Some(1 + ((r >> 29) as u32 % 400_000)),
        handles: Some(50 + ((r >> 37) as u32 % 900_000)),
        state: WatchState::Recording,
    }
}

#[test]
fn rolling_quota_and_runs_survive_reopen_without_splicing() {
    let path = path("quota");
    let _ = std::fs::remove_file(&path);
    let start = super::super::now_ms();
    let began = std::time::Instant::now();
    let mut store = Store::create(&path, meta()).unwrap();
    let empty_len = store.file.metadata().unwrap().len();
    assert!(
        empty_len <= 32 * 1024,
        "fixed empty overhead {empty_len} > 32 KiB"
    );
    // Push `CAPACITY + SEG_POINTS + 3` points so full segment rollover and arena slot recycling execute.
    let total_pushed = CAPACITY + SEG_POINTS + 3;
    for i in 0..total_pushed {
        store
            .push(
                if i % 2 == 0 { 17 } else { 18 },
                100 + (i % 2) as i64,
                &point(start + i as i64, i as u64),
            )
            .unwrap();
    }
    store.sync_and_reclaim_for_test();
    store.flush().unwrap();
    assert_eq!(store.entries.len(), CAPACITY);
    let disk_bytes = store.file.metadata().unwrap().len();
    assert!(
        disk_bytes <= (CAPACITY as u64) * 14,
        "disk_bytes {disk_bytes} exceeded 14 B/pt"
    );
    let writer_us = began.elapsed().as_micros();
    drop(store);
    let began = std::time::Instant::now();
    let store = Store::open(&path, start + total_pushed as i64).unwrap();
    println!(
        "ring_records={} bytes={} writer_us={writer_us} reopen_us={}",
        CAPACITY,
        disk_bytes,
        began.elapsed().as_micros()
    );
    assert_eq!(store.entries.len(), CAPACITY);
    let expected_first = (total_pushed - CAPACITY) as u64;
    assert_eq!(
        store.entries.front().unwrap().point.to_watch_point().memory,
        Some(expected_first)
    );
    let last = store.entries.back().unwrap().point.to_watch_point();
    let expected = (total_pushed - 1) as u64;
    assert_eq!(last.memory, Some(expected));
    assert_eq!(last.commit, Some(expected + 1));
    assert_eq!(last.working_set, Some(expected + 2));
    assert_eq!(last.cpu, Some(12.5));
    assert_eq!(last.gpu, Some(4.25));
    assert_eq!(last.gpu_memory, Some(expected + 3));
    assert_eq!(last.disk_read, Some(expected + 4));
    assert_eq!(last.disk_write, Some(expected + 5));
    assert_eq!(last.io_read, Some(expected + 6));
    assert_eq!(last.io_write, Some(expected + 7));
    assert_eq!(last.net_received, Some(expected + 8));
    assert_eq!(last.net_sent, Some(expected + 9));
    assert_eq!(last.threads, Some(16));
    assert_eq!(last.handles, Some(256));
    assert_eq!(
        store.entries.front().unwrap().pid,
        if expected_first.is_multiple_of(2) {
            17
        } else {
            18
        }
    );
    assert!(!store.damaged);
    drop(store);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn maintenance_prunes_only_expired_slots_without_opening_a_view() {
    let dir = path("background");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let file = dir.join(FILE_NAME);
    let now = super::super::now_ms();
    let mut store = Store::create(&file, meta()).unwrap();
    let wal_start = store.wal_start as usize;
    store
        .push(17, 100, &point(now - RETENTION_MS - 60_000, 12345))
        .unwrap();
    let first_len = WAL_SLOT_BYTES;
    store.push(18, 200, &point(now - 120_000, 23456)).unwrap();
    let before = std::fs::read(&file).unwrap();
    let run = || crate::history::maintain(&dir, Default::default(), i64::MIN).unwrap();
    run();
    assert_eq!(std::fs::read(&file).unwrap(), before);
    drop(store);
    run();
    let mut expected = before;
    expected[wal_start..wal_start + first_len].fill(0);
    assert_eq!(std::fs::read(&file).unwrap(), expected);
    let reopened = Store::read_only(&file, now).unwrap();
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened.front().unwrap().point.memory, 23456);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unknown_header_and_oversize_are_rejected_without_truncation() {
    let path = path("invalid");
    let _ = std::fs::remove_file(&path);
    let store = Store::create(&path, meta()).unwrap();
    drop(store);
    let mut raw = std::fs::read(&path).unwrap();
    raw[0] ^= 1;
    std::fs::write(&path, &raw).unwrap();
    assert!(matches!(
        Store::open(&path, super::super::now_ms()),
        Err(WatchError::Invalid)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let file = OpenOptions::new().write(true).open(&path).unwrap();
    file.set_len(MAX_BYTES + 1).unwrap();
    drop(file);
    assert!(matches!(
        Store::open(&path, super::super::now_ms()),
        Err(WatchError::Invalid)
    ));
    assert_eq!(std::fs::metadata(&path).unwrap().len(), MAX_BYTES + 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn legacy_v1_store_reads_in_place_and_upgrades_atomically_to_v2() {
    let dir = path("legacy-upgrade");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v1_path = dir.join(LEGACY_FILE_NAME);
    let now = super::super::now_ms();
    let mut entries = Vec::with_capacity(300);
    for i in 0..300u64 {
        entries.push(Entry {
            seq: i + 1,
            pid: 42,
            created: 777,
            point: CompactPoint::from_watch_point(&point(
                now - 2_000_000 + (i as i64) * 5000,
                4096 * (i + 1),
            )),
        });
    }
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();

    // Read-only fallback reads `program-watch.v1.bin` without modifying disk.
    let ro = Store::read_only_dir(&dir, now).unwrap();
    assert_eq!(ro.len(), 300);
    assert!(v1_path.exists());
    assert!(!dir.join(FILE_NAME).exists());

    // `open_dir` atomically upgrades `v1` -> `v2` and removes `v1`.
    let mut store = Store::open_dir(&dir, now).unwrap().unwrap();
    assert!(!v1_path.exists());
    assert!(dir.join(FILE_NAME).exists());
    assert_eq!(store.entries.len(), 300);
    assert_eq!(store.entries.front().unwrap().point.memory, 4096);
    assert_eq!(store.entries.back().unwrap().point.memory, 4096 * 300);
    store.push(42, 777, &point(now, 999_999)).unwrap();
    store.sync_and_reclaim_for_test();
    store.flush().unwrap();
    drop(store);

    let reopened = Store::open_dir(&dir, now).unwrap().unwrap();
    assert_eq!(reopened.entries.len(), 301);
    assert_eq!(reopened.entries.back().unwrap().point.memory, 999_999);
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}

// Upgrading a v1 file that had a damaged slot reports `damaged == true` on that
// upgrade open (matching v1) and `damaged == false` on all subsequent opens.
#[test]
fn upgrading_damaged_v1_reports_once_and_clears_on_reopen() {
    let dir = path("damaged-v1-upgrade");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v1_path = dir.join(LEGACY_FILE_NAME);
    let now = 1_700_000_000_000i64;
    let entries: Vec<Entry> = (0..200u64)
        .map(|i| Entry {
            seq: i + 1,
            pid: 42,
            created: 777,
            point: CompactPoint::from_watch_point(&point(
                now - 1_500_000 + (i as i64) * 5_000,
                4096 * (i + 1),
            )),
        })
        .collect();
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();
    // Inject one torn non-zero slot in v1 at slot 250.
    let mut f = OpenOptions::new().write(true).open(&v1_path).unwrap();
    f.seek(SeekFrom::Start(LEGACY_HEADER + 250 * LEGACY_RECORD))
        .unwrap();
    f.write_all(&[0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
    drop(f);

    let first_open = Store::open_dir(&dir, now).unwrap().unwrap();
    assert!(
        first_open.damaged,
        "initial upgrade open reports v1 slot damage"
    );
    assert_eq!(first_open.entries.len(), 200);
    drop(first_open);

    let second_open = Store::open_dir(&dir, now).unwrap().unwrap();
    assert!(
        !second_open.damaged,
        "upgraded v2 store must not stay permanently marked damaged"
    );
    assert_eq!(second_open.entries.len(), 200);
    drop(second_open);
    std::fs::remove_dir_all(dir).unwrap();
}

// A full 131,072-point high-entropy random v1 file (> 8 MiB when encoded to v2)
// upgrades without hitting `MAX_BYTES` and preserves all 131,072 points.
#[test]
fn full_capacity_high_entropy_v1_upgrades_cleanly() {
    let dir = path("high-entropy-v1-upgrade");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v1_path = dir.join(LEGACY_FILE_NAME);
    let now = 1_700_500_000_000i64;
    let base_ts = now - (CAPACITY as i64) * 4_000;
    let mut rng = 0xfeed_face_cafe_babeu64;
    let mut entries = Vec::with_capacity(CAPACITY);
    let mut ts = base_ts;
    for i in 0..CAPACITY {
        let r = splitmix64(&mut rng);
        ts += 3_500 + (r % 500) as i64;
        let pt = high_entropy_point(ts, r, i % 2 == 1);
        entries.push(Entry {
            seq: i as u64 + 1,
            pid: ((r % 120) as u32) + 1,
            created: 10_000 + (i as i64 % 64),
            point: CompactPoint::from_watch_point(&pt),
        });
    }
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();

    let upgraded = Store::open_dir(&dir, ts + 1_000).unwrap().unwrap();
    assert_eq!(upgraded.entries.len(), CAPACITY);
    assert!(!upgraded.damaged);
    let v2_bytes = std::fs::metadata(dir.join(FILE_NAME)).unwrap().len();
    assert!(
        v2_bytes > (8 << 20) && v2_bytes <= MAX_BYTES,
        "expected high-entropy v2 size in (8 MiB, MAX_BYTES], got {v2_bytes}"
    );
    drop(upgraded);

    let reopened = Store::open_dir(&dir, ts + 1_000).unwrap().unwrap();
    assert_eq!(reopened.entries.len(), CAPACITY);
    assert!(!reopened.damaged);
    drop(reopened);
    std::fs::remove_dir_all(dir).unwrap();
}

// The upgrade temporary file uses the single `UPGRADE_TMP_NAME` constant everywhere,
// counts toward `storage_bytes_dir`, and is cleaned by `prune_saved_dir`, `open_dir`, and
// `delete_saved_dir`.
#[test]
fn upgrade_temp_file_is_counted_and_cleaned_consistently() {
    let dir = path("upgrade-tmp");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let now = 1_700_000_000_000i64;
    let v2_path = dir.join(FILE_NAME);
    let tmp_path = dir.join(UPGRADE_TMP_NAME);
    let mut s = Store::create(&v2_path, meta()).unwrap();
    s.push(42, 100, &point(now - 5_000, 4096)).unwrap();
    drop(s);
    let v2_len = std::fs::metadata(&v2_path).unwrap().len();

    std::fs::write(&tmp_path, vec![0xAB; 4096]).unwrap();
    assert_eq!(Store::storage_bytes_dir(&dir), v2_len + 4096);
    Store::prune_saved_dir(&dir, now).unwrap();
    assert!(!tmp_path.exists());
    assert_eq!(Store::storage_bytes_dir(&dir), v2_len);

    std::fs::write(&tmp_path, vec![0xCD; 2048]).unwrap();
    let opened = Store::open_dir(&dir, now).unwrap().unwrap();
    assert!(!tmp_path.exists());
    drop(opened);

    std::fs::write(&tmp_path, vec![0xEF; 1024]).unwrap();
    Store::delete_saved_dir(&dir).unwrap();
    assert!(!tmp_path.exists());
    assert!(!v2_path.exists());
    assert_eq!(Store::storage_bytes_dir(&dir), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

// `read_only` opens with `FILE_SHARE_DELETE` so concurrent upgrade unlinks `v1`;
// residual `v1` alongside valid `v2` is counted in `storage_bytes_dir` and deleted by
// `prune_saved_dir`, while corrupt `v2` never deletes `v1`.
#[test]
fn residual_v1_alongside_valid_v2_is_counted_and_cleaned_with_shared_readers() {
    let dir = path("residual-v1");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v1_path = dir.join(LEGACY_FILE_NAME);
    let v2_path = dir.join(FILE_NAME);
    let now = 1_700_000_000_000i64;
    let entries = vec![Entry {
        seq: 1,
        pid: 42,
        created: 777,
        point: CompactPoint::from_watch_point(&point(now - 5_000, 8192)),
    }];
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();
    let v1_len = std::fs::metadata(&v1_path).unwrap().len();

    // Hold an open handle with `read_only`'s exact share flags (`1 | 2 | 4`) during upgrade.
    let mut ro_opts = OpenOptions::new();
    ro_opts.read(true);
    let held_reader = open_with_share(&mut ro_opts, 1 | 2 | 4, &v1_path).unwrap();
    Store::prune_saved_dir(&dir, now).unwrap();
    drop(held_reader);
    assert!(v2_path.exists());
    assert!(
        !v1_path.exists(),
        "FILE_SHARE_DELETE must allow upgrade to unlink v1 while a reader holds it"
    );
    let v2_len = std::fs::metadata(&v2_path).unwrap().len();

    // Simulate crash between rename(tmp -> v2) and remove_file(v1): both v2 and v1 exist.
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();
    assert_eq!(Store::storage_bytes_dir(&dir), v2_len + v1_len);
    Store::prune_saved_dir(&dir, now).unwrap();
    assert!(v2_path.exists());
    assert!(!v1_path.exists());
    assert_eq!(Store::storage_bytes_dir(&dir), v2_len);

    // Corrupt v2 alongside valid v1 must not delete v1.
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();
    std::fs::write(&v2_path, b"corrupt").unwrap();
    assert!(Store::prune_saved_dir(&dir, now).is_err());
    assert!(
        v1_path.exists(),
        "valid v1 must not be deleted when v2 is corrupt"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

// `read_only_dir` retries `v2` when `v2` was missing and a concurrent upgrade
// replaced `v1 -> v2` before `read_only(&v1)` ran.
#[test]
fn concurrent_upgrade_during_read_only_dir_never_returns_spurious_missing() {
    let dir = path("readonly-upgrade-race");
    let _ = std::fs::remove_dir_all(&dir);
    crate::history::prepare_directory(&dir, None).unwrap();
    let v1_path = dir.join(LEGACY_FILE_NAME);
    let now = 1_700_000_000_000i64;
    let entries: Vec<Entry> = (0..150u64)
        .map(|i| Entry {
            seq: i + 1,
            pid: 42,
            created: 777,
            point: CompactPoint::from_watch_point(&point(
                now - 1_000_000 + (i as i64) * 5_000,
                4096 * (i + 1),
            )),
        })
        .collect();
    write_legacy_v1_file_for_test(&v1_path, &meta(), &entries).unwrap();

    let dir_for_hook = dir.clone();
    *READ_ONLY_RACE_HOOK
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
        Store::prune_saved_dir(&dir_for_hook, now).unwrap();
        assert!(!dir_for_hook.join(LEGACY_FILE_NAME).exists());
        assert!(dir_for_hook.join(FILE_NAME).exists());
    }));

    let ring = Store::read_only_dir(&dir, now).unwrap();
    assert_eq!(ring.len(), 150);
    assert_eq!(ring.front().unwrap().point.memory, 4096);
    assert_eq!(ring.back().unwrap().point.memory, 4096 * 150);
    std::fs::remove_dir_all(dir).unwrap();
}
