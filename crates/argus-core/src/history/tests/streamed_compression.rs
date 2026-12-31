//! The writer compresses without holding its input or output whole: sealing streams a
//! chunk's process blob to `.proc` as Deflate emits it, and a process summary goes to
//! Deflate a few rows at a time. The bytes are the ones of compressing everything at once,
//! and a blob write that fails part-way is cut back and its frames replayed on reopen.
//! A quarter's summary handed over with a chunk is written once, also when that chunk's
//! seal fails part-way. System frames are packed by channel without a grid of cells, into
//! the same bytes.

use super::*;

/// A generator for `seed`, which may be zero.
fn seeded(seed: u64) -> XorShift {
    XorShift(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
}

/// Bytes shaped like packed process planes: runs, small deltas and noise.
fn planes(len: usize, seed: u64) -> Vec<u8> {
    let mut rng = seeded(seed);
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        let r = rng.next_u64();
        let run = 1 + (r >> 8) as usize % 48;
        match r % 3 {
            0 => out.extend(std::iter::repeat_n((r >> 16) as u8, run)),
            1 => out.extend((0..run).map(|i| (i as u8) & 7)),
            _ => out.extend((0..run).map(|_| rng.next_u64() as u8)),
        }
    }
    out.truncate(len);
    out
}

#[test]
fn a_streamed_process_blob_has_the_bytes_of_the_collected_one() {
    for (len, seed) in [(1usize, 1u64), (700, 2), (40_000, 3), (600_000, 4)] {
        let packed = planes(len, seed);
        for level in [6, 9] {
            let mut collected = Vec::new();
            v5::finish_v5_sealed_proc_blob(packed.clone(), level, &mut collected);
            let mut streamed = Vec::new();
            let mut pieces = 0usize;
            let n = v5::stream_v5_sealed_proc_blob(&packed, level, |piece| {
                pieces += 1;
                streamed.extend_from_slice(piece);
                Ok(())
            })
            .unwrap();
            assert_eq!(n as usize, streamed.len());
            assert_eq!(streamed, collected, "{len} bytes at level {level}");
            assert!(v5::verify_v5_sealed_proc_blob(&streamed).is_some());
            if len == 600_000 {
                assert!(pieces > 2, "a large blob arrives in several pieces");
            }
        }
    }
}

#[test]
fn a_checksum_fed_in_pieces_matches_the_checksum_of_the_whole() {
    let bytes = planes(10_000, 5);
    let whole = quant::crc32c(&bytes);
    for cuts in [
        vec![],
        vec![0],
        vec![1, 2],
        vec![7, 8, 9, 17],
        vec![4_096, 9_999],
    ] {
        let mut crc = quant::Crc32c::new();
        let mut from = 0;
        for &cut in &cuts {
            crc.update(&bytes[from..cut]);
            from = cut;
        }
        crc.update(&bytes[from..]);
        assert_eq!(crc.finish(), whole, "cut at {cuts:?}");
    }
}

#[test]
fn a_failing_sink_ends_the_stream_with_its_error() {
    let packed = planes(600_000, 6);
    let mut calls = 0usize;
    let res = v5::stream_v5_sealed_proc_blob(&packed, 6, |_| {
        calls += 1;
        if calls == 2 {
            Err(io::Error::new(io::ErrorKind::StorageFull, "full"))
        } else {
            Ok(())
        }
    });
    assert_eq!(res.unwrap_err().kind(), io::ErrorKind::StorageFull);
    assert_eq!(calls, 2, "nothing more is handed over after the failure");
}

/// Two processes, so a chunk's process blob has some bulk.
fn two_processes(ts: i64, pid: u32) -> Snapshot {
    snapshot(
        ts,
        10.0 + (ts / FRAME_MS % 7) as f32,
        vec![
            proc(pid, "Contoso.exe", 1.5, 48 << 20),
            proc(
                pid + 1,
                "Fabrikam.exe",
                (ts / FRAME_MS % 5) as f32,
                12 << 20,
            ),
        ],
    )
}

#[test]
fn a_process_blob_write_failing_part_way_is_cut_back_and_replayed() {
    let dir = temp_dir("seal-stream-proc-fail");
    let hist = day_path(&dir, SEG_DAY);
    let proc_path = hist.with_extension("proc");
    let mut rec = HistoryRecorder::new(dir.clone());
    record_each(&mut rec, seg(0), 12, |ts| two_processes(ts, 2000));
    record_each(&mut rec, seg(1), 12, |ts| two_processes(ts, 2010));
    rec.wait_background_idle_for_test();
    let hist_len = fs::metadata(&hist).unwrap().len();
    let proc_len = fs::metadata(&proc_path).unwrap().len();
    assert!(proc_len > 0, "the first segment is sealed");

    writer::fail_test_proc_writes(proc_path.clone(), 1);
    // Seals segment 1: its blob fails after a first piece.
    record_each(&mut rec, seg(2), 2, |ts| two_processes(ts, 2020));
    rec.wait_background_idle_for_test();
    assert_eq!(fs::metadata(&hist).unwrap().len(), hist_len);
    assert_eq!(
        fs::metadata(&proc_path).unwrap().len(),
        proc_len,
        "the part of the failed blob that reached .proc is cut off again"
    );
    drop(rec);

    drop(open_day(&dir, SEG_DAY).expect("reopen"));
    assert_eq!(
        frames(&dir, SEG_BASE, seg(2) + FRAME_MS),
        26,
        "two segments and both frames of the third, the one open at the stop among them"
    );
    let _ = fs::remove_dir_all(&dir);
}

/// Records frames without a gap from `SEG_BASE` across the next quarter hour, whose first
/// frame seals the chunk together with the summary of the quarter before. With `fail`, that
/// seal's process blob fails part-way. The recorder is returned still open.
fn across_a_quarter(tag: &str, fail: bool) -> (PathBuf, HistoryRecorder) {
    let dir = temp_dir(tag);
    if fail {
        writer::fail_test_proc_writes(day_path(&dir, SEG_DAY).with_extension("proc"), 1);
    }
    let mut rec = HistoryRecorder::new(dir.clone());
    let quarter_end = SEG_BASE - SEG_BASE.rem_euclid(ROLL_MS) + ROLL_MS;
    let n = (quarter_end - SEG_BASE) / FRAME_MS + 6;
    // The seal waits for the last frame: once the recorder learns that one
    // failed it pauses for five real seconds and drops the frames of that time.
    let gate = writer::set_test_bg_gate(day_path(&dir, SEG_DAY), writer::GatePoint::Seal);
    let watchdog = gate.watchdog(std::time::Duration::from_secs(60));
    record_each(&mut rec, SEG_BASE, n, |ts| two_processes(ts, 3000));
    gate.wait_entered(1);
    assert!(!watchdog.fired(), "the recorder waited for the held seal");
    gate.open();
    rec.wait_background_idle_for_test();
    (dir, rec)
}

#[test]
fn a_summary_sealed_with_its_chunk_is_written_once_also_when_the_seal_fails() {
    let (clean, clean_rec) = across_a_quarter("summary-with-seal-clean", false);
    let (failed, failed_rec) = across_a_quarter("summary-with-seal-failed", true);
    let quarter_end = SEG_BASE - SEG_BASE.rem_euclid(ROLL_MS) + ROLL_MS;
    let roll_of = |dir: &Path| fs::read(day_path(dir, SEG_DAY).with_extension("roll")).unwrap();
    let roll = roll_of(&clean);
    let (tag, p, total) = v5::next_v5_packet(&roll[v5::V5_ROLL_MAGIC.len()..]).expect("a summary");
    assert_eq!(tag, 1);
    assert_eq!(p[0..8], SEG_BASE.to_le_bytes());
    assert_eq!(
        p[8..16],
        quarter_end.to_le_bytes(),
        "the closed quarter only"
    );
    assert_eq!(v5::V5_ROLL_MAGIC.len() + total, roll.len(), "one summary");
    assert_eq!(
        roll_of(&failed),
        roll,
        "a seal that stops early still writes the summary handed over with it, once"
    );
    drop(clean_rec);
    drop(failed_rec);

    // The frames that were closed before the close. (The one still open then is sealed by a
    // clean close; after a failed frame write it is not, and it never went to `.tail`.)
    let first = SEG_BASE - SEG_BASE.rem_euclid(ROLL_MS);
    let to = quarter_end + 5 * FRAME_MS;
    let mut seen = Vec::new();
    for dir in [&clean, &failed] {
        drop(open_day(dir, SEG_DAY).expect("reopen"));
        forget(dir);
        let t = table(dir, first, to, "cpu", 1);
        let procs: Vec<(String, u32, u64)> = t
            .processes
            .iter()
            .map(|p| (p.name.clone(), p.pid, (p.cpu * 1e6) as u64))
            .collect();
        seen.push((frames(dir, first, to - 1), t.recorded, procs));
    }
    assert_eq!(
        seen[1], seen[0],
        "the replay neither loses nor repeats a frame"
    );
    let _ = fs::remove_dir_all(&clean);
    let _ = fs::remove_dir_all(&failed);
}

#[test]
fn deflate_fed_in_pieces_matches_deflate_of_the_whole() {
    for (len, seed) in [
        (0usize, 7u64),
        (1, 8),
        (5_000, 9),
        (70_000, 10),
        (300_000, 11),
    ] {
        let src = planes(len, seed);
        for level in [3, 6, 9] {
            let mut whole = vec![0xAB; 3];
            lz::deflate_compress_into(&src, level, &mut whole);
            for piece in [1usize, 777, 8 * 1024, 65_536] {
                let mut fed = vec![0xAB; 3];
                let mut z = lz::DeflateFeed::new(level, &mut fed);
                for part in src.chunks(piece) {
                    z.feed(part);
                }
                z.feed(&[]);
                z.finish();
                assert_eq!(
                    fed, whole,
                    "{len} bytes at level {level} in pieces of {piece}"
                );
            }
        }
    }
}

/// A quarter hour of process summaries for `ids` processes, varied enough that the rows
/// reach Deflate in several pieces.
fn quarter_roll(ids: usize) -> DenseRoll {
    let first = SEG_BASE - SEG_BASE.rem_euclid(ROLL_MS);
    let mut roll = DenseRoll::default();
    roll.first = first;
    roll.end = first + ROLL_MS;
    roll.recorded = ROLL_MS;
    for f in 0..(ROLL_MS / FRAME_MS) {
        let ts = first + f * FRAME_MS;
        for id in 0..ids {
            if (id + f as usize).is_multiple_of(11) {
                continue;
            }
            let k = (id * 31 + f as usize * 7) as f64;
            let m = Metrics {
                cpu: (k % 97.0) * 0.25,
                mem: (8 << 20) + ((id as u64 * 4_096) % (64 << 20)) + (f as u64 % 3) * 4_096,
                io: k % 13.0 * 1_000.0,
                net: if id % 3 == 0 { k % 7.0 * 512.0 } else { 0.0 },
                threads: Some(4 + (id % 40) as u32),
                handles: Some(100 + (id % 400) as u32),
                disk_read: Some(k % 5.0 * 4_096.0),
                disk_write: Some(if id % 2 == 0 { 0.0 } else { 8_192.0 }),
                ..Default::default()
            };
            roll.merge_obs(id, Totals::observation(m, ts, FRAME_MS));
        }
    }
    roll
}

#[test]
fn a_process_summary_packet_holds_the_deflate_of_all_its_rows() {
    for ids in [1usize, 40, 3_000] {
        let mut roll = quarter_roll(ids);
        let (first, end, recorded) = (roll.first, roll.end, roll.recorded);
        let mut pkt = vec![0x5A; 5];
        let n = roll.write_v5(1, &mut pkt).unwrap() as usize;
        assert_eq!(&pkt[..5], &[0x5A; 5]);
        let (tag, p, total) = v5::next_v5_packet(&pkt[5..]).expect("a whole packet");
        assert_eq!((tag, total, n), (1, pkt.len() - 5, pkt.len() - 5));
        assert_eq!(p[0..8], first.to_le_bytes());
        assert_eq!(p[8..16], end.to_le_bytes());
        assert_eq!(p[16..24], recorded.to_le_bytes());

        let mut comp = &p[24..];
        let raw_len = quant::get_uvar(&mut comp).unwrap() as usize;
        let mut raw = Vec::new();
        assert!(lz::deflate_decompress_into_bounded(comp, raw_len, &mut raw));
        assert_eq!(raw.len(), raw_len);
        if ids == 3_000 {
            assert!(
                raw_len > 3 * 8 * 1024,
                "the rows reach Deflate in several pieces"
            );
        }
        let mut whole = Vec::new();
        lz::deflate_compress_into(&raw, 9, &mut whole);
        assert_eq!(comp, &whole[..], "{ids} processes");

        let mut seen = 0usize;
        let mut buf = Vec::new();
        v5::visit_v5_roll_rows_buf(first, end, recorded, &p[24..], ids, &mut buf, |id, _| {
            assert_eq!(id, seen);
            seen += 1;
        })
        .expect("the rows read back");
        assert_eq!(seen, ids);
    }
}

#[test]
fn a_process_summary_that_cannot_be_written_leaves_the_buffer_as_it_was() {
    let first = SEG_BASE - SEG_BASE.rem_euclid(ROLL_MS);
    let good = Totals {
        first,
        last: first,
        seen: FRAME_MS,
        mem: 8 << 20,
        mem_sum: (8u64 << 20) as f64 * FRAME_MS as f64,
        ..Default::default()
    };
    // Disk bytes without a read or write split are not representable in a packet.
    let unwritable = Totals {
        disk: 4_096.0,
        ..good
    };
    let rows: Vec<(usize, Totals)> = (0..2_000)
        .map(|id| (id, good))
        .chain([(2_000, unwritable)])
        .collect();
    let mut out = vec![1, 2, 3];
    v5::encode_v5_totals_iter(
        1,
        first,
        first + ROLL_MS,
        FRAME_MS,
        rows.len(),
        rows,
        &mut out,
    );
    assert_eq!(out, [1, 2, 3]);
}

#[test]
fn a_sealed_chunk_packet_built_in_place_matches_the_collected_one() {
    let first = SEG_BASE;
    for (m, gappy) in [(1usize, false), (12, true), (180, false), (180, true)] {
        let clocks: Vec<(i64, i64, i64)> = (0..m as i64)
            .map(|k| {
                let skip = if gappy && k >= 5 { 60_000 } else { 0 };
                let ts = first + k * FRAME_MS + skip;
                (ts, ts - first, FRAME_MS)
            })
            .collect();
        let sys = sys_frames(m, m as u64 + u64::from(gappy));
        let proc_blob_len = 12_345 + m;

        let mut payload = Vec::new();
        v5::encode_v5_sealed_hist_payload(&clocks, proc_blob_len, &sys, 9, &mut payload);
        let mut collected = vec![7u8; 9];
        v5::write_v5_packet(&mut collected, v5::V5_SEALED_CHUNK, &payload);

        let mut in_place = vec![7u8; 9];
        let packed = v5::pack_v5_sealed_sys(&sys);
        v5::write_v5_sealed_chunk_packet(&mut in_place, &clocks, proc_blob_len, packed, 9);
        assert_eq!(in_place, collected, "{m} frames, gaps: {gappy}");
    }
}

#[test]
fn a_packet_built_in_place_has_the_head_of_one_written_whole() {
    for len in [0usize, 1, 14, 15, 16, 142, 143, 20_000, 2_000_000] {
        let payload = planes(len, len as u64 + 1);
        for tag in [1u8, v5::V5_SEALED_CHUNK, v5::V5_STD_DELTA] {
            let mut whole = vec![3u8; 2];
            v5::write_v5_packet(&mut whole, tag, &payload);
            let mut in_place = vec![3u8; 2];
            let start = v5::begin_v5_packet_in_place(&mut in_place);
            in_place.extend_from_slice(&payload);
            v5::end_v5_packet_in_place(&mut in_place, start, tag);
            assert_eq!(in_place, whole, "{len} bytes, tag {tag}");
        }
    }
}

/// System frames as the writer encodes them: the channel count, the change mask and one
/// token per changed channel. Some frames are empty, some have fewer channels.
fn sys_frames(m: usize, seed: u64) -> Vec<Vec<u8>> {
    let mut rng = seeded(seed);
    (0..m)
        .map(|k| {
            let r = rng.next_u64();
            if k > 0 && r.is_multiple_of(23) {
                return Vec::new();
            }
            let n = if r.is_multiple_of(7) {
                40 + (r >> 8) as usize % 13
            } else {
                53
            };
            let mut mask = vec![0u8; n.div_ceil(8)];
            let mut toks = Vec::new();
            for c in 0..n {
                let q = rng.next_u64();
                if k == 0 || !q.is_multiple_of(3) {
                    mask[c / 8] |= 1 << (c % 8);
                    let code = match q % 5 {
                        0 => 3,
                        1 => (q >> 8) % 128,
                        2 => 128 + (q >> 8) % 16_000,
                        _ => (q >> 8) % 5,
                    };
                    quant::put_uvar(&mut toks, code);
                    if code == 3 {
                        toks.extend_from_slice(&q.to_le_bytes());
                    }
                }
            }
            let mut f = Vec::new();
            quant::put_uvar(&mut f, n as u64);
            quant::put_bitmask(&mut f, &mask, n);
            f.extend_from_slice(&toks);
            f
        })
        .collect()
}

#[test]
fn system_frames_pack_by_channel_into_the_bytes_of_the_cell_grid() {
    for (m, seed) in [(1usize, 31u64), (2, 32), (13, 33), (180, 34), (180, 35)] {
        let frames = sys_frames(m, seed);
        let packed = v5::pack_sys_frames_columnar(&frames);
        assert!(packed.is_some(), "{m} frames pack by channel");
        assert_eq!(
            packed,
            v5::pack_sys_frames_columnar_by_grid(&frames),
            "{m} frames"
        );
        // Debug builds also unpack it again and compare with the frames.
        assert_eq!(Some(v5::pack_v5_sealed_sys(&frames)), packed);
    }

    let empty = vec![Vec::<u8>::new(); 5];
    assert_eq!(
        v5::pack_sys_frames_columnar(&empty),
        v5::pack_sys_frames_columnar_by_grid(&empty)
    );

    let mut cut = sys_frames(4, 36);
    cut[0].pop(); // frame 0 is never empty: its last token is cut short
    let mut longer = sys_frames(4, 37);
    longer[0].push(0);
    for frames in [cut, longer] {
        assert_eq!(v5::pack_sys_frames_columnar(&frames), None);
        assert_eq!(v5::pack_sys_frames_columnar_by_grid(&frames), None);
    }
}
