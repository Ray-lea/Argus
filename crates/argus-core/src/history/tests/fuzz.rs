//! Day files whose content is damaged behind its checksums: one packet or
//! process blob at a time is inflated, damaged and packed again with the
//! lengths and checksums that match, then every query, the reopen and the
//! minute merge read the day.
use super::*;
use crate::history::{lz, minute_v6, quant};

const DAY: i64 = 20_737;
const TS: i64 = DAY * DAY_MS;
const FRAMES: i64 = 75;

/// The bytes of a packet or blob, with the Deflate stream at its end inflated.
#[derive(Clone, Default)]
struct Content {
    /// `bytes` up to here is stored as it is, the rest Deflated.
    split: Option<usize>,
    /// The inflated length is stored in front of the stream.
    sized: bool,
    bytes: Vec<u8>,
}

impl Content {
    fn of(payload: &[u8]) -> Self {
        let mut best: Option<(usize, Vec<u8>)> = None;
        for at in 0..payload.len().min(400) {
            if let Some(raw) = lz::deflate_decompress_bounded(&payload[at..], 4 << 20)
                && raw.len() > 8
                && raw.len() + 16 > payload.len() - at
                && best.as_ref().is_none_or(|(_, b)| raw.len() > b.len())
            {
                best = Some((at, raw));
            }
        }
        let Some((at, raw)) = best else {
            return Self {
                bytes: payload.to_vec(),
                ..Self::default()
            };
        };
        let mut len = Vec::new();
        quant::put_uvar(&mut len, raw.len() as u64);
        let sized = payload[..at].ends_with(&len) && !len.is_empty();
        let head = at - if sized { len.len() } else { 0 };
        Self {
            split: Some(head),
            sized,
            bytes: [&payload[..head], &raw].concat(),
        }
    }

    fn with(&self, bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.to_vec(),
            ..*self
        }
    }

    fn packed(&self) -> Vec<u8> {
        let Some(split) = self.split else {
            return self.bytes.clone();
        };
        let (head, raw) = self.bytes.split_at(split.min(self.bytes.len()));
        let mut out = head.to_vec();
        if self.sized {
            quant::put_uvar(&mut out, raw.len() as u64);
        }
        out.extend(lz::deflate_compress_vec(raw, 1));
        out
    }
}

/// A packet, and what belongs to it: the planes behind a merged block's
/// header, or the process blob of a sealed chunk in `.proc`.
#[derive(Clone)]
struct Packet {
    tag: u8,
    body: Content,
    planes: Vec<Content>,
}

fn sealed(content: &Content) -> Vec<u8> {
    let mut out = content.packed();
    let crc = quant::crc32c(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

fn unsealed(blob: &[u8]) -> Content {
    Content::of(&blob[..blob.len() - 4])
}

/// The packets of a file after its five header bytes.
fn read(file: &[u8], proc: &[u8]) -> Vec<Packet> {
    let mut out = Vec::new();
    let mut left = &file[5..];
    let merged = file.starts_with(MINUTE_MAGIC);
    let mut proc_at = 0;
    while let Some((tag, p, total)) = v5::next_v5_packet(left) {
        left = &left[total..];
        let mut planes = Vec::new();
        let mut body = Content::of(p);
        if merged && tag == minute_v6::V6_BLOCK {
            let (_, _, sys, processes) = minute_v6::parse_v6_block_header(p).unwrap();
            let (a, rest) = left.split_at(sys as usize);
            let (b, rest) = rest.split_at(processes as usize);
            planes = vec![unsealed(a), unsealed(b)];
            left = rest;
            body = Content {
                bytes: p[..6].to_vec(),
                ..Content::default()
            };
        } else if tag == v5::V5_SEALED_CHUNK && file.starts_with(v5::V5_MAGIC) && !proc.is_empty() {
            let (_, len, sys) = v5::parse_v5_sealed_chunk_header(p).unwrap();
            planes = vec![unsealed(&proc[proc_at..proc_at + len])];
            proc_at += len;
            let raw = lz::deflate_decompress_bounded(sys, 4 << 20).unwrap();
            // The process length stands between: `write` puts it back.
            let mut after = &p[18..p.len() - sys.len()];
            quant::get_uvar(&mut after).unwrap();
            let head = [&p[..18], after].concat();
            body = Content {
                split: Some(head.len()),
                sized: false,
                bytes: [head, raw].concat(),
            };
        }
        out.push(Packet { tag, body, planes });
    }
    out
}

/// The file, and its `.proc`, that hold `packets`.
fn write(magic: &[u8], packets: &[Packet]) -> (Vec<u8>, Vec<u8>) {
    let (mut out, mut proc) = (magic.to_vec(), Vec::new());
    for p in packets {
        let mut payload = p.body.packed();
        let planes: Vec<_> = p.planes.iter().map(sealed).collect();
        if planes.len() == 2 {
            payload.truncate(6);
            for plane in &planes {
                quant::put_uvar(&mut payload, plane.len() as u64);
            }
        } else if let [blob] = planes.as_slice() {
            let mut len = Vec::new();
            quant::put_uvar(&mut len, blob.len() as u64);
            let at = payload.len().min(18);
            payload.splice(at..at, len);
            proc.extend_from_slice(blob);
        }
        v5::write_v5_packet(&mut out, p.tag.clamp(1, 15), &payload);
        if planes.len() == 2 {
            planes.iter().for_each(|plane| out.extend_from_slice(plane));
        }
    }
    (out, proc)
}

/// The files of one state a day is in on disk.
#[derive(Clone)]
struct Files {
    name: &'static str,
    /// `.hist`, `.proc`, `.idx`, `.roll` and `.tail`.
    bytes: [Vec<u8>; 5],
}

const EXTENSIONS: [&str; 5] = ["hist", "proc", "idx", "roll", "tail"];

fn sample_at(i: i64) -> Snapshot {
    let mut first = rich_proc(
        11,
        "alpha.exe",
        (i % 40) as f32 + 0.5,
        4096 * (100 + i as u64),
        i as u64 * 1500,
        9000,
    );
    first.gpu = (i % 7) as f32;
    let mut processes = vec![first, proc(22, "beta.exe", 3.25, 8192 * 64)];
    if i % 9 < 5 {
        processes.push(rich_proc(
            30 + (i / 9) as u32,
            "gamma.exe",
            0.2,
            1 << 20,
            0,
            1 << 22,
        ));
    }
    let mut s = snapshot(TS + i * FRAME_MS, (i % 95) as f32, processes);
    s.process_network = i % 20 != 3;
    s
}

/// A day with a sealed chunk and one still written frame by frame, as it is
/// while Argus records, and the same day merged into minutes.
fn days() -> Vec<Files> {
    let dir = temp_dir("fuzz-seed");
    let path = day_path(&dir, DAY);
    let mut tail = Vec::new();
    let mut open = None;
    let mut rec = HistoryRecorder::new(dir.clone());
    for i in 0..FRAMES {
        rec.record(&sample_at(i));
        if i == 25 {
            tail = fs::read(path.with_extension("tail")).unwrap_or_default();
            open = Some(EXTENSIONS.map(|e| fs::read(path.with_extension(e)).unwrap_or_default()));
        }
    }
    drop(rec);
    let mut closed = EXTENSIONS.map(|e| fs::read(path.with_extension(e)).unwrap_or_default());
    assert!(closed[0].starts_with(v5::V5_MAGIC));
    {
        let mut cp =
            v5::V5Checkpoints::open_incremental(path.with_extension("idx"), &closed[0]).unwrap();
        cp.commit().unwrap();
    }
    closed[2] = fs::read(path.with_extension("idx")).unwrap();
    minute::merge(&dir, DAY, 20).unwrap();
    let merged = fs::read(&path).unwrap();
    assert!(merged.starts_with(MINUTE_MAGIC));
    fs::remove_dir_all(&dir).unwrap();
    assert!(tail.starts_with(v5::V5_TAIL_MAGIC));
    vec![
        Files {
            name: "closed",
            bytes: closed,
        },
        Files {
            name: "open",
            bytes: open.unwrap(),
        },
        Files {
            name: "merged",
            bytes: [merged, vec![], vec![], vec![], vec![]],
        },
    ]
}

/// One piece of content an input can replace.
#[derive(Clone, Copy)]
struct Part {
    day: usize,
    file: usize,
    packet: usize,
    plane: Option<usize>,
}

fn queries(dir: &Path) {
    let keys: Vec<String> = ["cpu", "memUsed", "netReceived", "missing"]
        .map(Into::into)
        .into();
    let end = TS + (FRAMES + 5) * FRAME_MS;
    let hint = std::hint::black_box::<Option<usize>>;
    hint(super::super::events(dir, TS, end).map(|_| 0));
    hint(Some(series(dir, TS, end, FRAME_MS, TS, &keys).ts.len()));
    hint(Some(
        plot_series(dir, TS - DAY_MS, TS + DAY_MS, 7 * MINUTE_MS, 13, &keys)
            .ts
            .len(),
    ));
    hint(Some(channels(dir, TS, end).len()));
    for at in [
        TS,
        TS + 26 * FRAME_MS,
        TS + 73 * FRAME_MS,
        TS + 40 * MINUTE_MS,
    ] {
        hint(frame(dir, at).map(|f| f.processes.len()));
    }
    for key in ["cpu", "memory", "net", "power"] {
        hint(Some(
            table(dir, TS + 7000, end - 11_000, key, 9).processes.len(),
        ));
    }
    hint(Some(
        table(dir, TS, TS + DAY_MS, "gpu", 100).processes.len(),
    ));
    hint(Some(
        tables_of_pid(dir, TS, end, &["cpu", "diskRead"], 30_000, 11).len(),
    ));
    std::hint::black_box(usage(dir));
    std::hint::black_box(range(dir));
}

#[test]
fn fuzz_history_files() {
    let mut days = days();
    // Without its checkpoints a day is indexed from the frames themselves.
    let read_in: Vec<[Vec<Packet>; 5]> = days
        .iter()
        .map(|d| {
            std::array::from_fn(|f| match f {
                _ if d.bytes[f].len() < 5 || f == 1 => Vec::new(),
                0 => read(&d.bytes[0], &d.bytes[1]),
                _ => read(&d.bytes[f], &[]),
            })
        })
        .collect();
    let mut parts = Vec::new();
    for (day, files) in read_in.iter().enumerate() {
        for (file, packets) in files.iter().enumerate() {
            for (packet, p) in packets.iter().enumerate() {
                parts.push(Part {
                    day,
                    file,
                    packet,
                    plane: None,
                });
                parts.extend((0..p.planes.len()).map(|n| Part {
                    day,
                    file,
                    packet,
                    plane: Some(n),
                }));
            }
        }
    }
    // Many frames alike add nothing: the first few of each kind and length.
    let mut known: HashMap<(usize, usize, u8, Option<usize>), u32> = HashMap::new();
    parts.retain(|p| {
        let tag = read_in[p.day][p.file][p.packet].tag;
        let n = known.entry((p.day, p.file, tag, p.plane)).or_default();
        *n += 1;
        *n <= 4
    });
    let content = |p: &Part| {
        let packet = &read_in[p.day][p.file][p.packet];
        p.plane.map_or(&packet.body, |n| &packet.planes[n])
    };
    let seeds: Vec<Vec<u8>> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| [&(i as u16).to_le_bytes()[..], &[255, 0], &content(p).bytes].concat())
        .collect();
    // What is read back is what was written.
    for d in days.iter_mut().zip(&read_in) {
        let (hist, proc) = write(&d.0.bytes[0][..5], &d.1[0]);
        let again = read(&hist, &proc);
        assert_eq!(again.len(), d.1[0].len(), "{}", d.0.name);
        if !proc.is_empty() && d.0.name == "closed" {
            assert!(!again.is_empty());
        }
    }

    let dir = temp_dir("fuzz-files");
    let path = day_path(&dir, DAY);
    argus_fuzz::Fuzz::new("core-history-files", seeds)
        .longest(48 << 10)
        .cases(80)
        .run(|input| {
            let Some((&[a, b, op, at], bytes)) = input.split_first_chunk::<4>() else {
                return;
            };
            let part = parts[usize::from(u16::from_le_bytes([a, b])) % parts.len()];
            let mut files = days[part.day].bytes.clone();
            let mut packets = read_in[part.day][part.file].clone();
            let damaged = content(&part).with(bytes);
            let into = &mut packets[part.packet];
            match part.plane {
                Some(n) => into.planes[n] = damaged,
                None => into.body = damaged,
            }
            let at = usize::from(at) % packets.len();
            match op {
                0..16 => drop(packets.remove(at)),
                16..32 => packets.insert(at, packets[at].clone()),
                32..48 => packets.swap(at, part.packet),
                48..64 => packets[at].tag = op & 15,
                _ => {}
            }
            let header = files[part.file][..5].to_vec();
            let (bytes, proc) = write(&header, &packets);
            files[part.file] = bytes;
            if part.file == 0 {
                if !proc.is_empty() {
                    files[1] = proc;
                }
                files[2].clear();
            }
            test_files::install(&dir, DAY);
            for (file, bytes) in files.iter().enumerate() {
                if !bytes.is_empty() {
                    open_writable(&path.with_extension(EXTENSIONS[file]))
                        .and_then(|mut f| f.write_all(bytes))
                        .unwrap();
                }
            }
            forget(&dir);
            queries(&dir);
            let _ = minute::merge(&dir, DAY, 20);
            forget(&dir);
            drop(open_day(&dir, DAY));
        });
    let _ = fs::remove_dir_all(dir);
}

/// The frame codecs a recording has open: what the compressor of live frames
/// and the packed rows make of any bytes.
#[test]
fn fuzz_history_codecs() {
    let mut seeds = Vec::new();
    for raw in [
        vec![7u8; 300],
        (0..=255).collect(),
        b"Contoso.exe Contoso.exe".to_vec(),
    ] {
        let mut enc = lz::CausalLzEncoder::with_window_log(11);
        let mut out = Vec::new();
        enc.encode_frame(&raw, &mut out);
        enc.encode_frame(&raw, &mut out);
        seeds.push([&[0u8][..], &out].concat());
        seeds.push([&[1u8][..], &lz::deflate_compress_vec(&raw, 6)].concat());
    }
    seeds.push([&[2u8][..], &[0, 1, 0, 0, 128, 63, 1, 0, 0, 1, 2]].concat());
    argus_fuzz::Fuzz::new("core-history-codecs", seeds).run(|input| {
        let Some((&kind, mut bytes)) = input.split_first() else {
            return;
        };
        match kind % 4 {
            0 => {
                let mut dec = lz::CausalLzDecoder::with_window_log(11);
                while let Some((&len, rest)) = bytes.split_first() {
                    let (one, rest) = rest.split_at(rest.len().min(usize::from(len)));
                    if dec.decode_frame(one).is_none() {
                        break;
                    }
                    bytes = rest;
                }
                let _ = lz::CausalLzDecoder::with_window_log(15).decode_frame(&input[1..]);
            }
            1 => {
                std::hint::black_box(lz::deflate_decompress_bounded(bytes, 1 << 20));
            }
            2 => {
                let mut roll = Roll::default();
                let _ = decode_rows(bytes, |i, m| {
                    roll.rows.insert(i, Totals::observation(m, TS, FRAME_MS));
                });
                let mut raw = bytes;
                while Totals::decode(&mut raw).is_some() {}
            }
            _ => {
                let _ = serde_json::from_slice::<(usize, HistoryChannel)>(bytes);
                let _ = serde_json::from_slice::<(usize, Identity)>(bytes);
            }
        }
    });
}
