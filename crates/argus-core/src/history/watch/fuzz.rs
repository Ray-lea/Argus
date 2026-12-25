//! Watch files whose segments, log slots and marks are damaged behind their
//! checksums, read and written on by the recorder.
use super::store::{Metadata, Store};
use super::v2::{
    SEG_POINTS, WAL_SLOT_BYTES, WAL_SLOTS, WatchSegment, decode_wal_slot, empty_entry,
};
use super::*;
use crate::history::quant::crc32c;

const PID: u32 = 77;
const CREATED: i64 = 1000;

fn query(from: i64, to: i64, bucket: i64) -> SeriesQuery {
    SeriesQuery {
        pid: PID,
        create_time: ProcessBirthMs::from_raw(CREATED),
        from,
        to,
        bucket,
        origin: 0,
        keys: [
            "memory",
            "cpu",
            "ioRead",
            "gpuMemory",
            "netSent",
            "threads",
            "handles",
            "gpu",
        ]
        .map(Into::into)
        .into(),
    }
}

/// A mark (0), a log slot (1) or a segment (2), and the bytes its checksum
/// covers.
type Record = (u8, Vec<u8>);

/// The head of `file`, where its segments begin, and its records.
fn records(file: &[u8]) -> (Vec<u8>, usize, Vec<Record>) {
    let meta = u32::from_le_bytes(file[8..12].try_into().unwrap()) as usize;
    let marks = (16 + meta).next_multiple_of(64);
    let log = marks + 64;
    let arena = log + WAL_SLOTS * WAL_SLOT_BYTES;
    let mut out = Vec::new();
    for mark in file[marks..log]
        .chunks(32)
        .filter(|m| m.iter().any(|&b| b != 0))
    {
        out.push((0, mark[8..].to_vec()));
    }
    for slot in file[log..arena]
        .chunks(WAL_SLOT_BYTES)
        .filter(|s| s.iter().any(|&b| b != 0))
    {
        out.push((1, slot[..WAL_SLOT_BYTES - 4].to_vec()));
    }
    let mut at = arena;
    while at + 12 <= file.len() {
        if &file[at..at + 4] != b"WSEG" {
            at += 8;
            continue;
        }
        let word = |i| usize::from(u16::from_le_bytes([file[at + i], file[at + i + 1]]));
        out.push((2, file[at + 12..at + 12 + word(6)].to_vec()));
        at += word(4);
    }
    (file[..marks].to_vec(), arena, out)
}

fn assemble(head: &[u8], arena: usize, records: &[Record], xor: u32) -> Vec<u8> {
    let mut file = head.to_vec();
    file.resize(arena, 0);
    let (mut marks, mut slots) = (0, 0);
    for (kind, bytes) in records {
        match kind % 3 {
            0 if marks < 2 => {
                let mut body = bytes.clone();
                body.resize(24, 0);
                let at = head.len() + marks * 32;
                file[at..at + 4].copy_from_slice(b"WSTA");
                file[at + 4..at + 8].copy_from_slice(&crc32c(&body).to_le_bytes());
                file[at + 8..at + 32].copy_from_slice(&body);
                marks += 1;
            }
            1 if slots < WAL_SLOTS => {
                let mut body = bytes.clone();
                body.resize(WAL_SLOT_BYTES - 4, 0);
                let sum = crc32c(&body) ^ xor;
                body.extend_from_slice(&sum.to_le_bytes());
                let at = head.len() + 64 + slots * WAL_SLOT_BYTES;
                file[at..at + WAL_SLOT_BYTES].copy_from_slice(&body);
                slots += 1;
            }
            2 => {
                let body = &bytes[..bytes.len().min(60_000)];
                let slot = (12 + body.len()).next_multiple_of(8);
                let mut one = b"WSEG".to_vec();
                one.extend((slot as u16).to_le_bytes());
                one.extend((body.len() as u16).to_le_bytes());
                let sum = crc32c(body) ^ crc32c(&one);
                one.extend(sum.to_le_bytes());
                one.extend_from_slice(body);
                one.resize(slot, 0);
                file.extend(one);
            }
            _ => {}
        }
    }
    file
}

#[test]
fn fuzz_watch_files() {
    let dir = std::env::temp_dir().join(format!("argus-watch-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(store::FILE_NAME);
    let now = now_ms();
    let from = now - 2_000_000;
    {
        let meta = Metadata {
            name: "Contoso.exe".into(),
            program: None,
        };
        let mut s = Store::create(&path, meta).unwrap();
        for i in 0..300i64 {
            let state = match i % 97 {
                40 => WatchState::Gap,
                41 => WatchState::Interrupted,
                _ => WatchState::Recording,
            };
            let mut point = WatchPoint::marker(from + i * 5_000, state);
            if state == WatchState::Recording {
                point.memory = Some(4096 * (i as u64 + 1));
                point.cpu = Some((i % 50) as f32 * 0.5);
                point.io_read = Some(i as u64 * 9_999);
                point.threads = (i % 3 != 0).then_some(12);
                point.net_sent = (i > 150).then_some(1 << 30);
            }
            s.push(if i > 280 { 78 } else { PID }, CREATED, &point)
                .unwrap();
        }
        s.flush().unwrap();
    }
    let file = fs::read(&path).unwrap();
    let (head, arena, base) = records(&file);
    assert!(base.iter().any(|r| r.0 == 2) && base.iter().any(|r| r.0 == 1));
    // The log's checksums are xored with a constant.
    let log = head.len() + 64;
    let slot = &file[log..arena]
        .chunks(WAL_SLOT_BYTES)
        .find(|s| s.iter().any(|&b| b != 0))
        .unwrap();
    let stored = u32::from_le_bytes(slot[WAL_SLOT_BYTES - 4..].try_into().unwrap());
    let xor = stored ^ crc32c(&slot[..WAL_SLOT_BYTES - 4]);

    // An input replaces one record; a few records are enough to read.
    let mut kept = Vec::new();
    for kind in 0..3 {
        kept.extend(base.iter().filter(|r| r.0 == kind).take(4).cloned());
    }
    let seeds: Vec<Vec<u8>> = kept
        .iter()
        .enumerate()
        .map(|(i, (_, bytes))| [&[i as u8, 255][..], bytes].concat())
        .collect();
    argus_fuzz::Fuzz::new("core-watch-files", seeds)
        .longest(24 << 10)
        .cases(80)
        .run(|input| {
            let Some((&[at, op], bytes)) = input.split_first_chunk::<2>() else {
                return;
            };
            let mut records = kept.clone();
            let at = usize::from(at) % records.len();
            let kind = records[at].0;
            match op {
                0..32 => records.insert(at, (kind, bytes.to_vec())),
                32..48 => records = vec![(kind, bytes.to_vec())],
                _ => records[at].1 = bytes.to_vec(),
            }
            fs::write(&path, assemble(&head, arena, &records, xor)).unwrap();
            for q in [
                query(from, now, 10_000),
                query(from - 9_999_999, now + 7, 1),
                query(0, i64::MAX, i64::MAX),
            ] {
                let _ = std::hint::black_box(WatchRecorder::query_series(&dir, &q));
            }
            if let Ok(mut rec) = WatchRecorder::open(dir.clone()) {
                std::hint::black_box(rec.view());
                let _ = std::hint::black_box(rec.series(&query(from, now, 10_000)));
                let _ = rec.action(WatchAction::Status);
            }
        });
    let _ = fs::remove_dir_all(dir);
}

/// Segments and log slots alone, thousands of times faster than files.
#[test]
fn fuzz_watch_segments() {
    let entries: Vec<_> = (0..SEG_POINTS as i64)
        .map(|i| store::Entry {
            seq: i as u64 + 5,
            created: CREATED + i / 70,
            pid: PID,
            point: chunks::CompactPoint::from_watch_point(&WatchPoint {
                memory: Some(4096 * (i as u64 + 1)),
                cpu: Some((i % 50) as f32 * 0.5),
                io_read: Some(i as u64 * 9_999),
                threads: Some(12),
                handles: (i % 2 == 0).then_some(i as u32),
                ..WatchPoint::marker(1_790_000_000_000 + i * 5_000 + i % 3, WatchState::Recording)
            }),
        })
        .collect();
    let slot = v2::encode_wal_slot(&entries[3]);
    let xor = u32::from_le_bytes(slot[WAL_SLOT_BYTES - 4..].try_into().unwrap())
        ^ crc32c(&slot[..WAL_SLOT_BYTES - 4]);
    let seeds = [
        [&[0][..], &WatchSegment::encode(&entries).data[..]].concat(),
        [&[0][..], &WatchSegment::encode(&entries[..60]).data[..]].concat(),
        [&[0][..], &WatchSegment::encode(&entries[..1]).data[..]].concat(),
        [&[1][..], &slot[..WAL_SLOT_BYTES - 4]].concat(),
    ];
    argus_fuzz::Fuzz::new("core-watch-segments", seeds).run(|input| {
        let Some((&kind, bytes)) = input.split_first() else {
            return;
        };
        if kind % 2 == 1 {
            let mut slot = [0u8; WAL_SLOT_BYTES];
            let n = bytes.len().min(WAL_SLOT_BYTES - 4);
            slot[..n].copy_from_slice(&bytes[..n]);
            let sum = crc32c(&slot[..WAL_SLOT_BYTES - 4]) ^ xor;
            slot[WAL_SLOT_BYTES - 4..].copy_from_slice(&sum.to_le_bytes());
            if let Some(entry) = decode_wal_slot(&slot) {
                std::hint::black_box(WatchSegment::encode(&[entry]));
            }
            return;
        }
        let Some(segment) = WatchSegment::from_validated_bytes(bytes) else {
            return;
        };
        let mut out = [empty_entry(); SEG_POINTS];
        let n = segment.decode_entries_into(0, &mut out);
        if n > 0 {
            std::hint::black_box(WatchSegment::encode(&out[..n]));
        }
        std::hint::black_box(segment.entry_at(segment.len() - 1));
        let ring = v2::WatchEntryRing::from_segments_and_tail(
            std::iter::once(std::sync::Arc::new(segment)).collect(),
            0,
            Vec::new(),
        );
        let q = query(1_789_999_999_000, 1_790_001_000_000, 10_000);
        std::hint::black_box(series::series_from_watch_ring(&ring, None, &q));
    });
}
