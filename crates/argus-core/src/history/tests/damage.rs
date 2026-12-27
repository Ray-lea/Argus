//! Damaged, truncated or foreign files are read without a panic: queries answer from what is
//! intact, damaged sidecars fall back to the day itself, the reopen keeps the committed prefix,
//! and neither the merge nor the watch file replaces good data with damaged data.

use super::*;
use crate::history::watch::{
    FILE_NAME as WATCH_FILE_NAME, SeriesQuery as WatchSeriesQuery, WatchPoint, WatchRecorder,
    WatchState,
};
use crate::identity::ProcessBirthMs;

const DAY: i64 = 20_737;
const TS: i64 = DAY * DAY_MS;

fn v4_files(dir: &Path) -> [Vec<u8>; 4] {
    let path = day_path(dir, DAY);
    let mut main = V3_MAGIC.to_vec();
    let channel = HistoryChannel {
        key: "cpu".into(),
        unit: "percent".into(),
        first: TS,
        last: TS,
        ..Default::default()
    };
    packet(
        &mut main,
        CHANNEL,
        &serde_json::to_vec(&(0, channel)).unwrap(),
    )
    .unwrap();
    let id = Identity {
        name: "p".into(),
        pid: 7,
        created: 1,
    };
    packet(&mut main, INSTANCE, &serde_json::to_vec(&(0, id)).unwrap()).unwrap();
    packet(&mut main, PRESENCE, &[1]).unwrap();
    packet(
        &mut main,
        PROGRAM,
        &serde_json::to_vec(&(0, "p.exe")).unwrap(),
    )
    .unwrap();
    let rows = vec![0, 1, 0, 0, 128, 63, 1, 0, 0, 1, 2];
    let mut f = TS.to_le_bytes().to_vec();
    f.extend(1i64.to_le_bytes());
    f.extend((FRAME_MS as u32).to_le_bytes());
    f.extend(0u64.to_le_bytes());
    f.extend((rows.len() as u32).to_le_bytes());
    f.extend(1f32.to_le_bytes());
    packet(&mut main, FRAME, &f).unwrap();
    let mut programs = [0; PROGRAMS_LEN];
    programs[..6].copy_from_slice(&[1, 0, 0, 0, 3, 0]);
    packet(&mut main, PROGRAMS, &programs).unwrap();
    let mut sys = SystemRoll::default();
    sys.add(TS, &[1.], 1.);
    sys.finish(&mut main).unwrap();
    let mut roll = Roll {
        first: TS,
        end: TS + FRAME_MS,
        recorded: FRAME_MS,
        ..Default::default()
    };
    decode_rows(&rows, |i, m| {
        roll.rows.insert(i, Totals::observation(m, TS, FRAME_MS));
    })
    .unwrap();
    let mut summary = Vec::new();
    roll.write(&mut summary).unwrap();
    let mut cp = Checkpoints::open(path.with_extension("idx"), &main).unwrap();
    cp.commit().unwrap();
    drop(cp);
    [
        main,
        rows,
        fs::read(path.with_extension("idx")).unwrap(),
        summary,
    ]
}

fn exercise(dir: &Path) {
    let keys = ["cpu".into(), "missing".into()];
    std::hint::black_box(super::super::events(dir, TS, TS + ROLL_MS));
    std::hint::black_box(series(dir, TS, TS + ROLL_MS, ROLL_MS, TS, &keys));
    std::hint::black_box(channels(dir, TS, TS + ROLL_MS));
    std::hint::black_box(frame(dir, TS));
    std::hint::black_box(table(dir, TS, TS + ROLL_MS, "cpu", 1));
    std::hint::black_box(usage(dir));
    std::hint::black_box(range(dir));
}

#[test]
fn corrupt_run_address_reads_the_primary_and_matches_its_frames() {
    let dir = temp_dir("run-address");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    let [main, rows, mut idx, _] = v4_files(&dir);
    fs::write(&path, &main).unwrap();
    fs::write(path.with_extension("proc"), &rows).unwrap();
    let expected = || serde_json::to_value(frame(&dir, TS).unwrap()).unwrap();
    let intact = expected();
    let (_, block) = next_packet(&idx).unwrap();
    let mut offset = None;
    packets(&block[8..], 0, |at, tag, _| {
        if tag == FRAME_RUN || tag == FRAME_RUN_COUNTED {
            offset = Some(5 + 8 + at + 5 + 52);
        }
        true
    });
    let at = offset.unwrap();
    for addr in [0, 6, main.len() as u32, u32::MAX] {
        idx[at..at + 4].copy_from_slice(&addr.to_le_bytes());
        fs::write(path.with_extension("idx"), &idx).unwrap();
        forget(&dir);
        assert_eq!(expected(), intact);
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn device_churn_and_a_stalled_clock_have_bounded_live_storage() {
    let dir = temp_dir("bounded-live");
    let mut recorder = HistoryRecorder::new(dir.clone());
    let sample = snapshot(TS, 1., Vec::new());
    recorder.record(&sample);
    let held = live(&dir);
    for _ in 0..MAX_RECENT + 1 {
        recorder.record(&sample);
    }
    assert_eq!(live(&dir).samples.len(), MAX_RECENT);
    assert_eq!(held.samples.len(), 1);
    for i in 0..MAX_CHANNELS + 1 {
        recorder
            .catalog
            .register(&format!("churn-{i}"), "count", "system", "", None, TS);
    }
    assert_eq!(recorder.catalog.rows.len(), MAX_CHANNELS);
    assert_eq!(recorder.catalog.by_key.len(), MAX_CHANNELS);
    recorder.record(&snapshot(TS + DAY_MS, 2., Vec::new()));
    assert!(recorder.catalog.rows.len() < MAX_CHANNELS);
    let pinned = live(&dir);
    recorder.clear().unwrap();
    assert!(live(&dir).samples.is_empty());
    assert!(!pinned.samples.is_empty());
    drop(recorder);
    fs::remove_dir_all(dir).unwrap();
}

/// `src` cut short, with a bit flipped, replaced by noise, overwritten in part, or extended,
/// depending on `case`.
fn damage(rng: &mut XorShift, src: &[u8], case: usize) -> Vec<u8> {
    let mut next = || rng.next_u64() as usize;
    let mut b = src.to_vec();
    let at = next() % b.len();
    match case % 5 {
        0 => b.truncate(at),
        1 => b[at] ^= 1 << (next() % 8),
        2 => {
            b.resize(next() % 192, 0);
            b.iter_mut().for_each(|v| *v = next() as u8);
        }
        3 => {
            let end = (at + 1 + next() % 64).min(b.len());
            b[at..end].iter_mut().for_each(|v| *v = next() as u8);
        }
        _ => b.extend((0..next() % 32 + 1).map(|_| next() as u8)),
    }
    b
}

#[test]
fn rejects_extreme_query_arguments_and_preserves_negative_dates() {
    let dir = temp_dir("extreme");
    let base = -DAY_MS + FRAME_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.record(&snapshot(base, 7., vec![proc(7, "p", 1., 4096)]));
    drop(rec);
    let keys = ["cpu".into()];
    for (from, to, bucket) in [
        (base + 1, base, 1000),
        (base, base, 0),
        (base, base, i64::MIN),
        (base, base, i64::MAX),
        (i64::MIN, i64::MAX, 1000),
        (base, base + 100_000 * 1000, 1000),
    ] {
        assert!(
            series(&dir, from, to, bucket, i64::MAX, &keys)
                .ts
                .is_empty()
        );
    }
    for origin in [i64::MIN, i64::MAX] {
        assert_eq!(
            series(&dir, base, base + 1000, 5000, origin, &keys).series["cpu"].mean,
            [Some(7.)]
        );
    }
    assert!(channels(&dir, base + 1, base).is_empty());
    assert!(frame(&dir, i64::MIN).is_none());
    assert!(frame(&dir, i64::MAX).is_none());
    assert!(
        table(&dir, i64::MIN, i64::MAX, "cpu", usize::MAX)
            .processes
            .is_empty()
    );
    assert_eq!(
        table(&dir, i64::MIN, i64::MAX, "cpu", 4096).processes[0]
            .trend
            .len(),
        4096
    );
    assert!(day_number("9223372036854775807-01-01").is_none());
    assert!(day_number("2001-02-31").is_none());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_accelerators_fall_back_and_reopen_keeps_the_committed_prefix() {
    let dir = temp_dir("accelerators");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    let [mut main, rows, mut idx, mut roll] = v4_files(&dir);
    // Point the checkpoint end inside a record. Corrupt the per-channel count
    // in the embedded roll and invalidate the last process total in the sidecar.
    idx[9..13].copy_from_slice(&17u32.to_le_bytes());
    let mut summary = 0;
    packets(&main, 5, |at, tag, _| {
        if tag == SYSTEM_ROLL {
            summary = at + 5;
        }
        true
    });
    main[summary + 36..summary + 40].copy_from_slice(&u32::MAX.to_le_bytes());
    roll.extend_from_slice(&[0, 0]);
    let len = (roll.len() - 5) as u32;
    roll[1..5].copy_from_slice(&len.to_le_bytes());
    let committed = main.len();
    packet(&mut main, CHANNEL, br#"[1,{"key":"cut"#).unwrap();
    for (ext, data) in [
        ("hist", &main),
        ("proc", &rows),
        ("idx", &idx),
        ("roll", &roll),
    ] {
        fs::write(path.with_extension(ext), data).unwrap();
    }
    assert_eq!(
        series(&dir, TS, TS + ROLL_MS, ROLL_MS, TS, &["cpu".into()]).series["cpu"].mean,
        [Some(1.)]
    );
    assert_eq!(table(&dir, TS, TS + ROLL_MS, "cpu", 1).processes[0].cpu, 1.);
    drop(open_day(&dir, DAY).unwrap());
    assert_eq!(fs::metadata(&path).unwrap().len(), committed as u64);
    assert_eq!(fs::metadata(path.with_extension("roll")).unwrap().len(), 0);
    let mut r = HistoryRecorder::new(dir.clone());
    r.record(&snapshot(TS + FRAME_MS, 9., vec![]));
    drop(r);
    assert_eq!(frame(&dir, TS + FRAME_MS).unwrap().system["cpu"], Some(9.));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn torn_process_tail_preserves_neighbors_and_drops_incomplete_rows() {
    let dir = temp_dir("proc-tail-neighbor");
    let mut rec = HistoryRecorder::new(dir.clone());
    for n in 0..2 {
        rec.record(&snapshot(
            TS + n * FRAME_MS,
            3.,
            vec![proc(1, "p", 2., 4096), proc(2, "q", 1., 4096)],
        ));
    }
    drop(rec);
    let path = day_path(&dir, DAY).with_extension("proc");
    let mut bytes = fs::read(&path).unwrap();
    let tail = bytes.pop().unwrap();
    fs::write(&path, &bytes).unwrap();
    assert_eq!(frame(&dir, TS).unwrap().processes.len(), 2);
    assert!(frame(&dir, TS + FRAME_MS).unwrap().processes.is_empty());
    bytes.push(tail | 128);
    fs::write(&path, &bytes).unwrap();
    assert!(frame(&dir, TS + FRAME_MS).unwrap().processes.is_empty());
    assert_eq!(
        table(&dir, TS, TS + 2 * FRAME_MS, "cpu", 1).processes[0].seen,
        FRAME_MS
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn oversized_main_is_left_intact() {
    let dir = temp_dir("large-main");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    let mut f = fs::File::create(&path).unwrap();
    f.write_all(MAGIC).unwrap();
    f.set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
    drop(f);
    assert!(range(&dir).is_none());
    assert!(open_day(&dir, DAY).is_err());
    assert_eq!(fs::metadata(path).unwrap().len(), MAX_FILE_BYTES as u64 + 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_corrupt_process_frame_never_replaces_the_source_day() {
    let dir = temp_dir("merge-invalid");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    let [main, rows, ..] = v4_files(&dir);
    let mut invalid_main = V3_MAGIC.to_vec();
    let duplicated = [rows.as_slice(), rows.as_slice()].concat();
    packets(&main, 5, |_, tag, p| {
        let mut payload = p.to_vec();
        if tag == FRAME {
            payload[28..32].copy_from_slice(&(duplicated.len() as u32).to_le_bytes());
        }
        packet(&mut invalid_main, tag, &payload).unwrap();
        true
    });
    fs::write(&path, &invalid_main).unwrap();
    fs::write(path.with_extension("proc"), &duplicated).unwrap();
    assert!(minute::merge(&dir, DAY, 20).is_err());
    assert_eq!(fs::read(&path).unwrap(), invalid_main);
    assert_eq!(fs::read(path.with_extension("proc")).unwrap(), duplicated);
    assert!(!path.with_extension("merge-tmp").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn program_counts_survive_checkpoints_and_the_minute_merge() {
    let dir = temp_dir("programs-fixture");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    for (ext, bytes) in ["hist", "proc", "idx", "roll"]
        .into_iter()
        .zip(v4_files(&dir))
    {
        fs::write(path.with_extension(ext), bytes).unwrap();
    }
    let expect = vec![ProgramCount {
        name: "p.exe".into(),
        count: 3,
    }];
    assert_eq!(frame(&dir, TS).unwrap().programs, expect);
    minute::merge(&dir, DAY, 20).unwrap();
    forget(&dir);
    let merged = frame(&dir, TS).unwrap();
    assert_eq!((merged.programs, merged.program_count), (expect, 1));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn days_of_other_versions_are_neither_read_nor_merged() {
    let dir = temp_dir("other-version-merge");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    fs::write(&path, b"ARGH\x02\x02\x00\x00\x00\x00").unwrap();
    // Nor are they recorded into, or started over.
    assert!(open_day(&dir, DAY).is_err());
    assert!(!minute::is_current(&path));
    assert!(minute::merge(&dir, DAY, 0).is_err());
    assert!(!path.with_extension("merge-tmp").exists());
    maintenance::maintain_at(
        &dir,
        HistoryOptions {
            detail: HistoryDetail::Minute7,
            ..Default::default()
        },
        DAY + 8,
        DAY + 8,
        || false,
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"ARGH\x02\x02\x00\x00\x00\x00");
    assert!(frame(&dir, TS).is_none());
    assert!(table(&dir, TS, TS + 60_000, "cpu", 0).processes.is_empty());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_day_whose_records_cannot_be_merged_is_read_again_only_once_it_changes() {
    let dir = temp_dir("unmergeable-day");
    fs::create_dir_all(&dir).unwrap();
    let path = day_path(&dir, DAY);
    // The v3 header over a name record of a layout no release wrote, without sidecars.
    let bytes = b"ARGH\x03\x01\x02\x00\x0bContoso.exe".to_vec();
    fs::write(&path, &bytes).unwrap();
    assert!(minute::is_current(&path));
    let maintain = || {
        maintenance::MERGE_ATTEMPTS.with(|n| n.set(0));
        maintenance::maintain_at(
            &dir,
            HistoryOptions {
                detail: HistoryDetail::Minute7,
                ..Default::default()
            },
            DAY + 8,
            DAY + 8,
            || false,
        )
        .unwrap();
        maintenance::MERGE_ATTEMPTS.with(|n| n.get())
    };
    assert_eq!(maintain(), 1);
    assert_eq!(maintain(), 0, "the same bytes fail the same way");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!path.with_extension("merge-tmp").exists());
    // Any change to the day is worth another try.
    fs::write(&path, [bytes.as_slice(), b"\x00"].concat()).unwrap();
    assert_eq!(maintain(), 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_files_through_queries_and_reopen() {
    let disk_only = std::env::var("ARGUS_HISTORY_TEST_REAL_FILES").is_ok_and(|v| v == "1");
    std::thread::scope(|scope| {
        for kind in 2usize..7 {
            for lane in 0..2 {
                scope.spawn(move || {
                    let dir = temp_dir(&format!("damage-{kind}-{lane}"));
                    fs::create_dir_all(&dir).unwrap();
                    let path = day_path(&dir, DAY);
                    let mut files = v4_files(&dir);
                    let which = if kind == 6 { 0 } else { kind.saturating_sub(2) };
                    let paths = ["hist", "proc", "idx", "roll"].map(|ext| path.with_extension(ext));
                    if kind == 6 {
                        for (p, b) in paths.iter().zip(&files) {
                            fs::write(p, b).unwrap();
                        }
                        minute::merge(&dir, DAY, 20).unwrap();
                        files = [fs::read(&path).unwrap(), Vec::new(), Vec::new(), Vec::new()];
                    }
                    let mut rng = XorShift(0x4217_05bf + (kind * 2 + lane) as u64);
                    for case in (lane..2048).step_by(2) {
                        // The first ten cases per lane use real files. The full corpus
                        // exercises the same query, seek, truncate and reopen code with
                        // memory-backed bytes to keep the debug test fast on Windows.
                        if !disk_only && case / 2 == 10 {
                            test_files::install(&dir, DAY);
                        }
                        for (i, p) in paths.iter().enumerate() {
                            let bytes = if i == which {
                                damage(&mut rng, &files[i], case)
                            } else if kind == 2 && i == 2 {
                                // Exercise primary damage without an intact checkpoint masking it.
                                Vec::new()
                            } else {
                                files[i].clone()
                            };
                            let mut file = open_writable(p).unwrap();
                            file.set_len(0).unwrap();
                            file.write_all(&bytes).unwrap();
                        }
                        // The cache is the process's: another test's panic
                        // must not fail this one.
                        INDEXES
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&path);
                        exercise(&dir);
                        // This is the same repairing open used by HistoryRecorder::open.
                        drop(open_day(&dir, DAY));
                    }
                    forget(&dir);
                    fs::remove_dir_all(dir).unwrap();
                });
            }
        }
    });
}

/// A packet of a day file. A merged block's header is followed by its two planes, outside the
/// packet: they are kept inflated.
struct CheckedPacket {
    tag: u8,
    payload: Vec<u8>,
    planes: Vec<Vec<u8>>,
}

fn checked_packets(file: &[u8]) -> Vec<CheckedPacket> {
    let mut packets = Vec::new();
    let mut left = &file[5..];
    while let Some((tag, payload, total)) = v5::next_v5_packet(left) {
        left = &left[total..];
        let mut planes = Vec::new();
        if file.starts_with(MINUTE_MAGIC) && tag == minute_v6::V6_BLOCK {
            let (_, _, sys, proc) = minute_v6::parse_v6_block_header(payload).unwrap();
            for len in [sys, proc] {
                let (plane, rest) = left.split_at(len as usize);
                let deflated = &plane[..plane.len() - 4];
                planes.push(
                    lz::deflate_decompress_bounded(deflated, lz::MAX_CHUNK_RAW_BYTES).unwrap(),
                );
                left = rest;
            }
        }
        packets.push(CheckedPacket {
            tag,
            payload: payload.to_vec(),
            planes,
        });
    }
    packets
}

/// The day file of `packets`, with the lengths and checksums that match them.
fn with_checksums(magic: &[u8], packets: &[CheckedPacket]) -> Vec<u8> {
    let mut out = magic.to_vec();
    for packet in packets {
        let mut payload = packet.payload.clone();
        let mut planes = Vec::new();
        if !packet.planes.is_empty() {
            // The slot and its minutes, then the length of each plane.
            payload.truncate(6);
            for raw in &packet.planes {
                let mut plane = lz::deflate_compress_vec(raw, 15);
                let crc = quant::crc32c(&plane);
                plane.extend_from_slice(&crc.to_le_bytes());
                quant::put_uvar(&mut payload, plane.len() as u64);
                planes.extend(plane);
            }
        }
        v5::write_v5_packet(&mut out, packet.tag, &payload);
        out.extend(planes);
    }
    out
}

#[test]
fn randomly_damaged_raw_merged_and_watch_files_are_read_and_reopened_without_panic() {
    let mut rng = SplitMix64(0xd4a6_6576_3536_7732);
    let mutate = |rng: &mut SplitMix64, src: &[u8], case: usize| -> Vec<u8> {
        let mut b = src.to_vec();
        if b.is_empty() {
            return vec![rng.next() as u8];
        }
        let at = (rng.next() as usize) % b.len();
        match case % 5 {
            0 => b.truncate(at),
            1 => b[at] ^= 1 << (rng.next() % 8),
            2 => {
                let len = (rng.next() as usize) % 256;
                b.resize(len, 0);
                for v in &mut b {
                    *v = rng.next() as u8;
                }
            }
            3 => {
                let end = (at + 1 + (rng.next() as usize) % 96).min(b.len());
                for v in &mut b[at..end] {
                    *v = rng.next() as u8;
                }
            }
            _ => {
                for _ in 0..((rng.next() as usize) % 48 + 1) {
                    b.push(rng.next() as u8);
                }
            }
        }
        b
    };

    let mutate_crc_valid = |rng: &mut SplitMix64, src: &[u8], case: usize| -> Vec<u8> {
        if src.len() <= 5 {
            return mutate(rng, src, case);
        }
        let mut packets = checked_packets(src);
        if packets.is_empty() {
            return mutate(rng, src, case);
        }
        let target_idx = (rng.next() as usize) % packets.len();
        let CheckedPacket {
            tag,
            payload: ref mut pay,
            ref mut planes,
        } = packets[target_idx];
        // Three times in four the damage goes into the columns, behind the checksum: those of a
        // merged block are the planes after its header, those of a sealed chunk are inflated
        // here and deflated again.
        let mut did_inner = false;
        if !planes.is_empty() && !case.is_multiple_of(4) {
            let plane = &mut planes[(rng.next() as usize) % 2];
            *plane = mutate(rng, plane, case);
            did_inner = true;
        } else if planes.is_empty()
            && tag == v5::V5_SEALED_CHUNK
            && case.is_multiple_of(2)
            && pay.len() > 16
        {
            // Try finding a valid deflate tail inside `pay` or mutate `pay` directly.
            for off in 2..pay.len().min(32) {
                if let Some(mut raw) =
                    lz::deflate_decompress_bounded(&pay[off..], lz::MAX_CHUNK_RAW_BYTES)
                    && !raw.is_empty()
                {
                    let mutated_raw = mutate(rng, &raw, case / 2);
                    raw.clear();
                    let recompressed = lz::deflate_compress_vec(&mutated_raw, 1);
                    let mut rebuilt = pay[..off].to_vec();
                    rebuilt.extend_from_slice(&recompressed);
                    *pay = rebuilt;
                    did_inner = true;
                    break;
                }
            }
        }
        if !did_inner {
            *pay = mutate(rng, pay, case);
        }
        with_checksums(&src[..5], &packets)
    };

    let mutate_proc_crc_valid = |rng: &mut SplitMix64, src: &[u8], case: usize| -> Vec<u8> {
        if src.len() <= 8 {
            return mutate(rng, src, case);
        }
        let body = mutate(rng, &src[..src.len() - 4], case);
        let mut out = body;
        let crc = quant::crc32c(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    };

    // 1. Build multi-chunk `ARGH\x05` day + sidecars, live `.tail` (`ARGT\x01`), and `ARGH\x06` merged day.
    let seed_dir = temp_dir("damage-v5-seed");
    let seed_path = day_path(&seed_dir, DAY);
    let base_ts = DAY * DAY_MS;
    let live_tail_bytes = {
        let mut rec = HistoryRecorder::new(seed_dir.clone());
        let mut captured_tail = Vec::new();
        for i in 0..75i64 {
            let mut p1 = proc(
                11,
                "alpha.exe",
                (i % 40) as f32 + 0.5,
                4096 * (100 + i as u64),
            );
            p1.disk_read = Some(4096 * (i as u64 % 5));
            p1.net_received = (i as u64) * 1500;
            let p2 = proc(22, "beta.exe", 3.25, 8192 * 64);
            rec.record(&snapshot(
                base_ts + i * FRAME_MS,
                (i % 95) as f32,
                vec![p1, p2],
            ));
            if i == 25 {
                captured_tail = fs::read(seed_path.with_extension("tail")).unwrap();
            }
        }
        assert!(captured_tail.starts_with(v5::V5_TAIL_MAGIC));
        captured_tail
    };
    let seed_hist = fs::read(&seed_path).unwrap();
    {
        let mut cp =
            v5::V5Checkpoints::open_incremental(seed_path.with_extension("idx"), &seed_hist)
                .unwrap();
        cp.commit().unwrap();
    }
    let raw_files: [Vec<u8>; 5] = [
        seed_hist,
        fs::read(seed_path.with_extension("proc")).unwrap(),
        fs::read(seed_path.with_extension("idx")).unwrap(),
        fs::read(seed_path.with_extension("roll")).unwrap(),
        live_tail_bytes,
    ];
    assert!(raw_files[0].starts_with(MAGIC));
    minute::merge(&seed_dir, DAY, 20).unwrap();
    let merged_v6 = fs::read(&seed_path).unwrap();
    assert!(merged_v6.starts_with(MINUTE_MAGIC));
    fs::remove_dir_all(seed_dir).unwrap();
    // What the damage is put into is the whole merged day, blocks and all.
    let packets = checked_packets(&merged_v6);
    assert!(packets.iter().filter(|p| p.planes.len() == 2).count() >= 2);
    assert!(with_checksums(&merged_v6[..5], &packets) == merged_v6);

    // Exercise 1,400 random + CRC-valid damage cases across `.hist` (v5), `.proc`, `.idx` (ARGI\x01),
    // `.roll` (ARGR\x01), `.tail` (ARGT\x01), and sealed `.hist` (v6) using memory-backed `test_files`.
    let fuzz_dir = temp_dir("damage-v5-fuzz");
    let fuzz_path = day_path(&fuzz_dir, DAY);
    let exts = ["hist", "proc", "idx", "roll", "tail"].map(|e| fuzz_path.with_extension(e));
    test_files::install(&fuzz_dir, DAY);
    let keys = ["cpu".into(), "memUsed".into(), "missing".into()];
    // `kind`: 0=hist(v5), 1=proc, 2=idx, 3=roll, 4=tail(overlay on v5), 5=hist(v6), 6=each of
    // them in turn with valid checksums.
    for kind in 0..7usize {
        for case in 0..200usize {
            let crc_mode = kind == 6 || case >= 100;
            let active_stream = if kind == 6 { case % 6 } else { kind };
            for (i, p) in exts.iter().enumerate() {
                let bytes = if active_stream == 5 {
                    if i == 0 {
                        if crc_mode {
                            mutate_crc_valid(&mut rng, &merged_v6, case)
                        } else {
                            mutate(&mut rng, &merged_v6, case)
                        }
                    } else {
                        Vec::new()
                    }
                } else if i == active_stream {
                    if crc_mode {
                        if i == 1 {
                            mutate_proc_crc_valid(&mut rng, &raw_files[i], case)
                        } else {
                            mutate_crc_valid(&mut rng, &raw_files[i], case)
                        }
                    } else {
                        mutate(&mut rng, &raw_files[i], case)
                    }
                } else if (active_stream == 0 && i == 2) || (active_stream != 4 && i == 4) {
                    Vec::new()
                } else {
                    raw_files[i].clone()
                };
                let mut f = open_writable(p).unwrap();
                f.set_len(0).unwrap();
                f.write_all(&bytes).unwrap();
            }
            INDEXES
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&fuzz_path);
            std::hint::black_box(super::super::events(&fuzz_dir, base_ts, base_ts + 400_000));
            std::hint::black_box(series(
                &fuzz_dir,
                base_ts,
                base_ts + 400_000,
                15_000,
                base_ts,
                &keys,
            ));
            std::hint::black_box(channels(&fuzz_dir, base_ts, base_ts + 400_000));
            std::hint::black_box(frame(&fuzz_dir, base_ts + 25_000));
            std::hint::black_box(table(&fuzz_dir, base_ts, base_ts + 400_000, "cpu", 8));
            std::hint::black_box(usage(&fuzz_dir));
            std::hint::black_box(range(&fuzz_dir));
            drop(open_day(&fuzz_dir, DAY));
        }
    }
    forget(&fuzz_dir);
    fs::remove_dir_all(fuzz_dir).unwrap();

    // 2. Build multi-segment + WAL tail `ARGWCH02` file and exercise 200 random damage cases.
    let w_dir = temp_dir("damage-watch-v2");
    let w_path = w_dir.join(WATCH_FILE_NAME);
    let w_now = unix_ms();
    {
        use crate::history::watch::store::{Metadata as WatchMeta, Store as WatchStore};
        let mut s = WatchStore::create(
            &w_path,
            WatchMeta {
                name: "fuzz.exe".into(),
                program: None,
            },
        )
        .unwrap();
        for i in 0..300usize {
            s.push(
                77,
                1000,
                &WatchPoint {
                    memory: Some(4096 * (i as u64 + 1)),
                    cpu: Some((i % 50) as f32 * 0.5),
                    io_read: Some((i as u64) * 9999),
                    ..WatchPoint::marker(
                        w_now - 2_000_000 + (i as i64) * 5_000,
                        WatchState::Recording,
                    )
                },
            )
            .unwrap();
        }
        s.flush().unwrap();
    }
    let intact_watch = fs::read(&w_path).unwrap();
    let wq = WatchSeriesQuery {
        pid: 77,
        create_time: ProcessBirthMs::from_raw(1000),
        from: w_now - 2_000_000,
        to: w_now,
        bucket: 10_000,
        origin: 0,
        keys: vec!["memory".into(), "cpu".into(), "ioRead".into()],
    };
    for case in 0..200usize {
        let damaged_bytes = mutate(&mut rng, &intact_watch, case);
        fs::write(&w_path, &damaged_bytes).unwrap();
        let _ = std::hint::black_box(WatchRecorder::query_series(&w_dir, &wq));
        if let Ok(rec) = WatchRecorder::open(w_dir.clone()) {
            let _ = std::hint::black_box(rec.view());
            let _ = std::hint::black_box(rec.series(&wq));
        }
    }
    fs::remove_dir_all(w_dir).unwrap();
}

/// The header of a merged day's block has its own checksum, which a bad writer or a crafted
/// file can match with any slot and minutes. The header's parser takes only minutes of the
/// day (an aligned slot, five minute bits) and a block's minutes run forwards, so a block out
/// of order is out of order at its first minute: the index refuses it, and the blocks after
/// it, before it records any of its minutes. Every header the parser takes, put in place of
/// one block, leaves no frame pointing at a block the index does not hold, and the blocks
/// before it read as they did.
#[test]
fn a_merged_block_out_of_order_is_refused_before_any_of_its_minutes() {
    let dir = temp_dir("damage-v6-block-order");
    let from = TS + 3_600_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..360 {
        let procs = vec![proc(7, "Contoso.exe", 1.0 + (f % 3) as f32, 1 << 20)];
        rec.record(&snapshot(from + f * FRAME_MS, 10.0 + (f % 7) as f32, procs));
    }
    drop(rec);
    minute::merge(&dir, DAY, 20).unwrap();
    let path = day_path(&dir, DAY);
    let merged = fs::read(&path).unwrap();
    assert!(merged.starts_with(MINUTE_MAGIC));

    // Where the header packet of each block is.
    let mut headers = Vec::new();
    let mut at = MINUTE_MAGIC.len();
    while let Some((tag, p, total)) = v5::next_v5_packet(&merged[at..]) {
        let mut step = total;
        if tag == minute_v6::V6_BLOCK {
            let (_, _, sys_len, proc_len) = minute_v6::parse_v6_block_header(p).unwrap();
            headers.push((at, total, p.to_vec()));
            step += (sys_len + proc_len) as usize;
        }
        at += step;
    }
    assert_eq!((at, headers.len()), (merged.len(), 6));
    let k = 2;
    let with_header = |start_ms: u32, mask: u16| {
        let (at, total, p) = &headers[k];
        let (at, total) = (*at, *total);
        let mut header = p.clone();
        header[..4].copy_from_slice(&start_ms.to_le_bytes());
        header[4..6].copy_from_slice(&mask.to_le_bytes());
        let mut packet = Vec::new();
        v5::write_v5_packet(&mut packet, minute_v6::V6_BLOCK, &header);
        assert_eq!(packet.len(), total);
        let mut bytes = merged.clone();
        bytes[at..at + total].copy_from_slice(&packet);
        bytes
    };
    let scan = |bytes: &[u8]| {
        let mut idx = Index {
            day: DAY,
            version: MINUTE_VERSION,
            valid: MINUTE_MAGIC.len(),
            ..Default::default()
        };
        idx.scan_v6(&bytes[idx.valid..]);
        idx
    };
    let block = |b: &minute_v6::V6BlockRef| (b.sys_offset, b.start_ms, b.minute_mask);
    let minutes = |blocks: &[minute_v6::V6BlockRef]| -> usize {
        blocks
            .iter()
            .map(|b| b.minute_mask.count_ones() as usize)
            .sum()
    };
    let intact = scan(&merged);
    assert_eq!(intact.v6_blocks.len(), 6);
    let n_before = minutes(&intact.v6_blocks[..k]);

    let slot = 5 * MINUTE_MS as u32;
    let starts = (0..288)
        .map(|s| s * slot)
        .chain([DAY_MS as u32 - 60_000, DAY_MS as u32]);
    let (mut taken, mut refused) = (0, 0);
    for start_ms in starts {
        for mask in (0..=32).chain([u16::MAX]) {
            let idx = scan(&with_header(start_ms, mask));
            let case = format!("slot at {start_ms} ms, minutes {mask:#b}");
            let blocks = &idx.v6_blocks;
            if blocks.len() > k {
                taken += 1;
            } else {
                refused += 1;
            }
            assert_eq!(idx.frames.len(), minutes(blocks), "{case}");
            assert!(
                (idx.frames.iter()).all(|&(_, at)| {
                    let b = (at >> 6) as usize;
                    b < blocks.len() && (at & 63) < blocks[b].minute_mask.count_ones()
                }),
                "{case}"
            );
            assert!(idx.frames.windows(2).all(|w| w[0].0 < w[1].0), "{case}");
            let ts = |&(ms, _): &(u32, u32)| DAY * DAY_MS + i64::from(ms);
            assert_eq!(
                idx.first.map(|s| s.ts),
                idx.frames.first().map(ts),
                "{case}"
            );
            assert_eq!(idx.last.map(|s| s.ts), idx.frames.last().map(ts), "{case}");
            assert!(
                (blocks.iter().take(k).map(block)).eq(intact.v6_blocks[..k].iter().map(block)),
                "{case}"
            );
            assert_eq!(idx.frames[..n_before], intact.frames[..n_before], "{case}");
        }
    }
    assert!(
        taken > 0 && refused > 0,
        "{taken} headers taken, {refused} refused"
    );

    // The queries over the blocks before read as they did, and the rest reads without a
    // panic, with the block put before its neighbour, on it, and after the rest of the day
    // with its minutes or fewer.
    let read_before = |d: &Path| {
        let to = from + 10 * MINUTE_MS - 1;
        let s = series(d, from, to, MINUTE_MS, from, &["cpu".into()]);
        let t = table(d, from, to, "cpu", 1);
        let rows: Vec<(u32, i64)> = t.processes.iter().map(|p| (p.pid, p.seen)).collect();
        let f = frame(d, from + 7 * MINUTE_MS).map(|f| (f.ts, f.processes.len()));
        (s.ts, s.series["cpu"].mean.clone(), rows, f)
    };
    forget(&dir);
    let want = read_before(&dir);
    assert_eq!(
        want.0,
        (0..10).map(|m| from + m * MINUTE_MS).collect::<Vec<_>>()
    );
    assert_eq!(want.2.len(), 1);
    let neighbour = intact.v6_blocks[k - 1].start_ms;
    for (start_ms, mask) in [
        (neighbour - slot, 0b11111),
        (neighbour, 0b10000),
        (DAY_MS as u32 - slot, 0b11111),
        (DAY_MS as u32 - slot, 0b00101),
    ] {
        fs::write(&path, with_header(start_ms, mask)).unwrap();
        forget(&dir);
        assert_eq!(read_before(&dir), want, "slot at {start_ms} ms");
        let keys = ["cpu".into(), "missing".into()];
        let (day_from, day_to) = (TS, TS + DAY_MS);
        std::hint::black_box(series(&dir, day_from, day_to, MINUTE_MS, TS, &keys));
        std::hint::black_box(table(&dir, day_from, day_to, "cpu", 8));
        std::hint::black_box(super::super::events(&dir, day_from, day_to));
        for minute in (0..1440).step_by(5) {
            std::hint::black_box(frame(&dir, TS + minute * MINUTE_MS));
        }
    }
    forget(&dir);
    fs::remove_dir_all(dir).unwrap();
}
