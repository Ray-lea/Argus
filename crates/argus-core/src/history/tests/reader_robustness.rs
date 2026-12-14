//! Reading a day while it changes underneath, malformed checkpoints, panics
//! in parallel queries and buffer reuse on the reading paths.

use super::*;
use std::sync::mpsc;
use std::time::Duration;

const READER_DAY: i64 = 20_790;

/// End offsets in `.hist` of each frame packet (frames written one by one).
fn frame_packet_ends(hist: &[u8]) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut at = 5;
    while let Some((tag, _, total)) = v5::next_v5_packet(&hist[at..]) {
        at += total;
        if matches!(tag, v5::V5_KEYFRAME | v5::V5_DELTA_FRAME | v5::V5_STD_DELTA) {
            ends.push(at);
        }
    }
    ends
}

/// The tags of the packets in `.hist`, in order.
fn packet_tags(hist: &[u8]) -> Vec<u8> {
    let mut tags = Vec::new();
    let mut at = 5;
    while let Some((tag, _, total)) = v5::next_v5_packet(&hist[at..]) {
        at += total;
        tags.push(tag);
    }
    tags
}

/// Overwrites `path` in place, as an appending writer leaves it (the file
/// keeps its creation time).
fn rewrite_in_place(path: &Path, bytes: &[u8]) {
    let mut f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)
        .unwrap();
    f.write_all(bytes).unwrap();
    f.set_len(bytes.len() as u64).unwrap();
}

/// Records `frames` frames frame by frame into `.hist`, as the recorder does
/// when it cannot use a `.tail` (a directory stands in its way).
fn record_without_tail(dir: &Path, base: i64, frames: i64, procs: impl Fn(i64) -> Vec<ProcessRow>) {
    fs::create_dir_all(day_path(dir, READER_DAY).with_extension("tail")).unwrap();
    let mut rec = HistoryRecorder::new(dir.to_path_buf());
    for f in 0..frames {
        rec.record(&snapshot(
            base + f * FRAME_MS,
            10.0 + (f % 7) as f32,
            procs(f),
        ));
    }
    drop(rec);
}

fn cpu_points(s: &HistorySeries) -> usize {
    s.series["cpu"].mean.iter().filter(|m| m.is_some()).count()
}

/// A reader of a day being written frame by frame (another process, such as
/// the MCP server, that never sees the writer's cache eviction) caches the
/// decoded system curve of the chunk being written. When the chunk grows,
/// the curve must include the new frames.
#[test]
fn cached_system_curve_follows_a_chunk_that_grows_in_place() {
    let dir_w = temp_dir("reader-grow-w");
    let dir_r = temp_dir("reader-grow-r");
    let base = READER_DAY * DAY_MS + 3_600_000;
    record_without_tail(&dir_w, base, 60, |_| {
        vec![proc(7, "Contoso.exe", 1.0, 1 << 20)]
    });
    let path_w = day_path(&dir_w, READER_DAY);
    let hist = fs::read(&path_w).unwrap();
    let ends = frame_packet_ends(&hist);
    assert!(ends.len() >= 40, "frames are in .hist one by one");
    assert!(!packet_tags(&hist).contains(&v5::V5_SEALED_CHUNK));
    let half = ends.len() / 2;

    let path_r = day_path(&dir_r, READER_DAY);
    fs::copy(path_w.with_extension("proc"), path_r.with_extension("proc")).unwrap();
    rewrite_in_place(&path_r, &hist[..ends[half - 1]]);
    let keys = vec!["cpu".to_string()];
    let to = base + 60 * FRAME_MS;
    let query = || series(&dir_r, base, to, FRAME_MS, base, &keys);
    assert_eq!(cpu_points(&query()), half);
    // Decoded curves share one budget with the tests running alongside: should it be full
    // just now, query again until this day's curve is kept.
    for _ in 0..50 {
        if Index::cached_decoded_sys_bytes_for_dir(&dir_r) > 0 {
            break;
        }
        assert_eq!(cpu_points(&query()), half);
    }
    assert!(
        Index::cached_decoded_sys_bytes_for_dir(&dir_r) > 0,
        "the query keeps the decoded curve of the chunk"
    );
    // Served from the decoded curve cached by the first query.
    assert_eq!(cpu_points(&query()), half);

    rewrite_in_place(&path_r, &hist);
    let warm = query();
    forget(&dir_r);
    let cold = query();
    assert_eq!(cpu_points(&cold), ends.len());
    assert_eq!(warm.series["cpu"].mean, cold.series["cpu"].mean);
    assert_eq!(warm.ts, cold.ts);

    let _ = fs::remove_dir_all(&dir_w);
    let _ = fs::remove_dir_all(&dir_r);
}

/// Writes a fresh `.idx` for `path` from its `.hist`.
fn write_checkpoints(path: &Path) -> Vec<u8> {
    let hist = fs::read(path).unwrap();
    let _ = fs::remove_file(path.with_extension("idx"));
    let mut cp = v5::V5Checkpoints::open_incremental(path.with_extension("idx"), &hist).unwrap();
    cp.commit().unwrap();
    drop(cp);
    hist
}

fn index_from_checkpoints(path: &Path, len: u64) -> (Index, usize) {
    let mut idx = Index {
        day: READER_DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    let used = idx.load_v5_checkpoints(path, len);
    (idx, used)
}

fn index_from_scan(hist: &[u8]) -> Index {
    let mut idx = Index {
        day: READER_DAY,
        version: VERSION,
        valid: 5,
        ..Default::default()
    };
    idx.scan_v5(&hist[5..], u64::MAX, None);
    idx
}

fn chunk_extents(idx: &Index) -> Vec<(u32, u32, u16)> {
    idx.v5_chunks
        .iter()
        .map(|c| (c.hist_offset, c.hist_end, c.count))
        .collect()
}

/// In a chunk written frame by frame, processes that appear between frames
/// put their records inside the chunk; the checkpoints list them before the
/// chunk's descriptor. Such checkpoints still load.
#[test]
fn checkpoints_of_a_chunk_written_frame_by_frame_load_with_records_inside_it() {
    let dir = temp_dir("reader-idx-inner");
    let base = READER_DAY * DAY_MS + 7_200_000;
    record_without_tail(&dir, base, 50, |f| {
        let mut procs = vec![proc(7, "Contoso.exe", 1.0, 1 << 20)];
        if f >= 20 {
            procs.push(proc(8, "Fabrikam.exe", 2.0, 2 << 20));
        }
        if f >= 35 {
            procs.push(proc(9, "Northwind.exe", 3.0, 3 << 20));
        }
        procs
    });
    let path = day_path(&dir, READER_DAY);
    let hist = write_checkpoints(&path);
    // A process record lies between two frames of the chunk.
    let tags = packet_tags(&hist);
    let first_frame = tags.iter().position(|&t| t == v5::V5_KEYFRAME).unwrap();
    assert!(
        tags[first_frame..]
            .windows(2)
            .any(|w| w[0] == v5::V5_INSTANCE && w[1] != v5::V5_INSTANCE),
        "a process record inside the chunk: {tags:?}"
    );

    let (idx, used) = index_from_checkpoints(&path, hist.len() as u64);
    let scanned = index_from_scan(&hist);
    assert!(used > 5, "checkpoints rejected");
    assert_eq!(chunk_extents(&idx), chunk_extents(&scanned));
    assert_eq!(idx.v5_frame_count, scanned.v5_frame_count);
    assert_eq!(idx.ids.len(), scanned.ids.len());
    let _ = fs::remove_dir_all(&dir);
}

/// Rewrites the first chunk descriptor of `.idx` with `hist_offset`, keeping
/// everything else.
fn patch_first_descriptor(
    idx_bytes: &[u8],
    patch: impl Fn(&[(usize, u8, usize)]) -> u32,
) -> Vec<u8> {
    let (tag, payload, total) = v5::next_v5_packet(&idx_bytes[5..]).unwrap();
    let base = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
    let records_owned;
    let records: &[u8] = if tag == 2 {
        records_owned =
            lz::deflate_decompress_bounded(&payload[8..], v5::MAX_IDX_BLOCK_BYTES).unwrap();
        &records_owned
    } else {
        &payload[8..]
    };
    // `.hist` offset, tag and record length of each record before the first descriptor.
    let mut before = Vec::new();
    let mut at = 0;
    let mut valid = base;
    let mut out_records = Vec::new();
    let mut patched = false;
    while let Some((rtag, rp, rtotal)) = v5::next_v5_packet(&records[at..]) {
        if rtag == 9 && !patched {
            let mut p = rp.to_vec();
            p[0..4].copy_from_slice(&patch(&before).to_le_bytes());
            v5::write_v5_packet(&mut out_records, 9, &p);
            patched = true;
        } else {
            if !patched {
                before.push((valid, rtag, rtotal));
                valid += rtotal;
            }
            out_records.extend_from_slice(&records[at..at + rtotal]);
        }
        at += rtotal;
    }
    assert!(patched);
    let mut block = payload[..8].to_vec();
    block.extend_from_slice(&out_records);
    let mut out = idx_bytes[..5].to_vec();
    v5::write_v5_packet(&mut out, 1, &block);
    out.extend_from_slice(&idx_bytes[5 + total..]);
    out
}

/// A sealed chunk holds no records of other kinds: a checkpoint descriptor
/// that makes it start among the records before it is damaged, and the day
/// is read from `.hist` instead.
#[test]
fn checkpoint_descriptor_reaching_into_records_before_a_sealed_chunk_is_rejected() {
    let dir = temp_dir("reader-idx-sealed");
    let base = READER_DAY * DAY_MS + 10_800_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..40i64 {
        rec.record(&snapshot(
            base + f * FRAME_MS,
            10.0 + (f % 5) as f32,
            vec![
                proc(7, "Contoso.exe", 1.0, 1 << 20),
                proc(8, "Fabrikam.exe", 2.0, 2 << 20),
            ],
        ));
    }
    drop(rec);
    let path = day_path(&dir, READER_DAY);
    let hist = write_checkpoints(&path);
    assert!(packet_tags(&hist).contains(&v5::V5_SEALED_CHUNK));
    let intact = fs::read(path.with_extension("idx")).unwrap();
    let (idx, used) = index_from_checkpoints(&path, hist.len() as u64);
    assert!(used > 5);
    assert_eq!(chunk_extents(&idx), chunk_extents(&index_from_scan(&hist)));

    // At the first process record before the sealed chunk.
    let at_record = |before: &[(usize, u8, usize)]| {
        let &(offset, _, _) = before
            .iter()
            .rev()
            .take_while(|&&(_, t, _)| t == v5::V5_PROGRAM || t == v5::V5_INSTANCE)
            .last()
            .expect("process records right before the sealed chunk");
        offset as u32
    };
    // Inside the last record before it.
    let inside_record = |before: &[(usize, u8, usize)]| {
        let &(offset, _, len) = before.last().unwrap();
        (offset + len - 1) as u32
    };
    for patch in [
        &at_record as &dyn Fn(&[(usize, u8, usize)]) -> u32,
        &inside_record,
    ] {
        fs::write(
            path.with_extension("idx"),
            patch_first_descriptor(&intact, patch),
        )
        .unwrap();
        let (idx, used) = index_from_checkpoints(&path, hist.len() as u64);
        assert_eq!(used, 0, "damaged checkpoints accepted");
        assert!(idx.v5_chunks.is_empty());
        assert_eq!(idx.valid, 5);
    }
    let _ = fs::remove_dir_all(&dir);
}

/// Records two frames on each of `days` consecutive days.
fn record_days(dir: &Path, days: i64) {
    let mut rec = HistoryRecorder::new(dir.to_path_buf());
    for d in 0..days {
        let base = (READER_DAY + d) * DAY_MS + 3_600_000;
        for f in 0..2 {
            rec.record(&snapshot(
                base + f * FRAME_MS,
                5.0 + d as f32,
                vec![proc(7, "Contoso.exe", 1.0 + d as f32, 1 << 20)],
            ));
        }
    }
    drop(rec);
}

/// Runs a table query over `days` days on another thread; `Some(panicked)`,
/// or `None` if it does not return.
fn table_outcome(dir: &Path, days: i64) -> Option<bool> {
    let (tx, rx) = mpsc::channel();
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        let from = READER_DAY * DAY_MS;
        let to = (READER_DAY + days) * DAY_MS;
        let r = std::panic::catch_unwind(|| table(&dir, from, to, "cpu", 8));
        let _ = tx.send(r.is_err());
    });
    // Only bounds a hang: the query itself takes milliseconds.
    rx.recv_timeout(Duration::from_secs(120)).ok()
}

/// A panic while a helper thread loads a day reaches the caller of a
/// multi-day table query instead of leaving it waiting for that day.
#[test]
fn table_query_returns_the_panic_of_a_helper_thread() {
    let dir = temp_dir("reader-table-helper-panic");
    record_days(&dir, 4);
    let _panic = table::set_test_table_panic(day_path(&dir, READER_DAY + 1), false);
    assert_eq!(table_outcome(&dir, 4), Some(true));
    drop(_panic);
    assert_eq!(table_outcome(&dir, 4), Some(false));
    let _ = fs::remove_dir_all(&dir);
}

/// A panic while merging the days stops the helpers waiting for it to catch
/// up (more days than they load ahead; the injected panic waits until one of
/// them does), so it reaches the caller.
#[test]
fn table_query_returns_a_panic_while_merging_days() {
    let dir = temp_dir("reader-table-merge-panic");
    record_days(&dir, 9);
    let _panic = table::set_test_table_panic(day_path(&dir, READER_DAY), true);
    assert_eq!(table_outcome(&dir, 9), Some(true));
    let _ = fs::remove_dir_all(&dir);
}

/// Process rollups inflate into the caller's buffer, which a query keeps
/// from one rollup to the next.
#[test]
fn process_rollups_inflate_into_the_callers_buffer() {
    let dir = temp_dir("reader-roll-buffer");
    let base = READER_DAY * DAY_MS + 3_600_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..(2 * PROCESS_ROLL_MS / FRAME_MS + 2) {
        rec.record(&snapshot(
            base + f * FRAME_MS,
            10.0,
            vec![proc(7, "Contoso.exe", 1.0 + (f % 3) as f32, 1 << 20)],
        ));
    }
    drop(rec);
    let path = day_path(&dir, READER_DAY);
    let idx = index(&path).unwrap();
    let bytes = fs::read(path.with_extension("roll")).unwrap();
    let rolls = table::parse_valid_v5_rolls(&bytes, &idx);
    assert!(!rolls.is_empty());
    let mut buf = Vec::with_capacity(1 << 20);
    let at = buf.as_ptr();
    let mut rows = 0;
    for &(first, end, recorded, comp) in &rolls {
        v5::visit_v5_roll_rows_buf(
            first,
            end,
            recorded,
            comp,
            idx.ids.len(),
            &mut buf,
            |_, _| {
                rows += 1;
            },
        )
        .unwrap();
        assert_eq!(buf.as_ptr(), at);
    }
    assert!(rows > 0);
    let _ = fs::remove_dir_all(&dir);
}

/// A process row as compared below: every field, bit for bit.
type RowKey = (
    usize,
    [u64; 4],
    u64,
    Option<u32>,
    Option<u32>,
    [Option<u64>; 4],
    crate::history::gpu_shares::GpuShares,
);

fn row_key(&(j, m): &(usize, Metrics)) -> RowKey {
    (
        j,
        [m.cpu, m.gpu, m.io, m.net].map(f64::to_bits),
        m.mem,
        m.threads,
        m.handles,
        [
            m.disk_read.map(f64::to_bits),
            m.disk_write.map(f64::to_bits),
            m.gpu_mem,
            m.power.map(f64::to_bits),
        ],
        m.gpu_shares,
    )
}

/// Frames whose processes change in every field the process record holds:
/// churn in the roster, GPU use split over two adapters, disk and power
/// that come and go, and thread and handle counts that jump.
fn varied_snapshot(ts: i64, f: u64) -> Snapshot {
    let mix = |k: u64| {
        let mut z = (f * 64 + k).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z ^ (z >> 31)
    };
    let gpu = |id: &str| crate::hardware::GpuStats {
        info: Arc::new(crate::hardware::GpuInfo {
            id: id.into(),
            name: "Contoso Graphics".into(),
            ..Default::default()
        }),
        util: 10.0,
        ..Default::default()
    };
    let mut procs = Vec::new();
    for i in 0..24u64 {
        let r = mix(i);
        // Processes 16 and up come and go.
        if i >= 16 && (f / 9 + i).is_multiple_of(3) {
            continue;
        }
        let g0 = if i < 4 && r % 3 != 0 {
            (r % 900) as f32 / 10.0
        } else {
            0.
        };
        let g1 = if i % 5 == 1 && r % 4 != 0 {
            (r % 300) as f32 / 10.0
        } else {
            0.
        };
        let mut engines = Vec::new();
        for (id, util) in [("101:0:0", g0), ("202:0:0", g1)] {
            if util > 0. {
                engines.push(crate::gpu_process::GpuEngineUsage {
                    id: id.into(),
                    name: "3D".into(),
                    util,
                });
            }
        }
        procs.push(ProcessRow {
            pid: 400 + i as u32 * 4,
            create_time: crate::identity::ProcessBirthMs::from_raw(1_000 + i as i64),
            name: format!("Contoso{i}.exe").into(),
            cpu: if r % 6 == 0 {
                0.
            } else {
                (r % 2_500) as f32 / 100.
            },
            gpu: g0.max(g1),
            gpu_engines: engines,
            private_ws: ((8 + i * 3) << 20) | ((r % 64) << 12),
            working_set: (12 + i * 3) << 20,
            commit: (10 + i * 3) << 20,
            io_read: if r % 4 == 0 { 0 } else { (r >> 8) % 700_000 },
            io_write: (r >> 20) % 90_000,
            disk_read: (i < 12 && r % 7 != 0).then_some((r >> 12) % 64 * 4096),
            disk_write: (i < 12 && r % 5 != 0).then_some((r >> 18) % 16 * 4096),
            net_received: if i < 6 { (r >> 16) % 2_000_000 } else { 0 },
            net_sent: if i < 6 { (r >> 30) % 300_000 } else { 0 },
            gpu_dedicated: (i < 8 && r % 9 != 0).then_some((i + 1 + r % 3) << 24),
            gpu_shared: Some(4 << 20),
            power: (i < 10 && r % 8 != 0).then_some((r % 500) as f32 / 100.),
            threads: 3 + (i as u32 % 20) + if r % 11 == 0 { 400 } else { 0 },
            handles: 100 + i as u32 * 13 + if r % 13 == 0 { 70_000 } else { (r % 9) as u32 },
            session_id: 1,
            base_priority: 8,
            ..ProcessRow::default()
        });
    }
    let mut s = snapshot(ts, 20.0 + (f % 13) as f32, procs);
    s.hardware.gpus = vec![gpu("101"), gpu("202")];
    s.process_network = true;
    s
}

/// The process rows of each frame of chunk `c`, read by the table's visitor
/// (sealed chunks: in place from the columns) and by the frame streamer
/// (sealed chunks: from the rebuilt row-major frames).
#[allow(clippy::type_complexity)]
fn chunk_rows_both_ways(
    idx: &Index,
    hist: &[u8],
    procs: &[u8],
    c: usize,
    range: std::ops::Range<usize>,
) -> (Vec<(i64, i64, Vec<RowKey>)>, Vec<(i64, i64, Vec<RowKey>)>) {
    let chunk = &idx.v5_chunks[c];
    let h = &hist[chunk.hist_offset as usize..chunk.hist_end as usize];
    let p = &procs[chunk.proc_offset as usize..chunk.proc_end as usize];
    let mut in_place = Vec::new();
    let mut pred = v5::ChunkPredictor::default();
    let mut dec = lz::CausalLzDecoder::default();
    let mut rows_buf = Vec::new();
    v5::visit_v5_chunk_proc_frames(
        h,
        Some(p),
        idx,
        &mut pred,
        &mut dec,
        &mut rows_buf,
        range.clone(),
        |ts, span, rows| in_place.push((ts, span, rows.iter().map(row_key).collect())),
    )
    .unwrap();
    let mut rebuilt = Vec::new();
    v5::stream_v5_chunk_frames(
        h,
        Some(p),
        idx,
        range,
        false,
        true,
        |ts, span, _, rows, _, _, ok| {
            assert!(ok);
            rebuilt.push((ts, span, rows.iter().map(row_key).collect()));
            true
        },
    )
    .unwrap();
    (in_place, rebuilt)
}

/// Sealed chunks keep their process record in columns. The table reads the
/// rows from the columns in place; they must be the rows of the row-major
/// frames the columns were packed from, field for field.
#[test]
fn process_rows_read_from_sealed_columns_match_the_row_major_frames() {
    let dir = temp_dir("reader-columns");
    let base = READER_DAY * DAY_MS;
    let mut rec = HistoryRecorder::new(dir.clone());
    for f in 0..(2 * 180 + 30) {
        rec.record(&varied_snapshot(base + f as i64 * FRAME_MS, f));
    }
    drop(rec);
    let path = day_path(&dir, READER_DAY);
    let idx = index(&path).unwrap();
    let hist = fs::read(&path).unwrap();
    let procs = fs::read(path.with_extension("proc")).unwrap();

    let mut sealed = 0;
    let mut rows = 0;
    let (mut shares, mut disk, mut power, mut counts) = (0, 0, 0, 0);
    for (c, chunk) in idx.v5_chunks.iter().enumerate() {
        let h = &hist[chunk.hist_offset as usize..];
        if v5::next_v5_packet(h).map(|(tag, _, _)| tag) != Some(v5::V5_SEALED_CHUNK) {
            continue;
        }
        sealed += 1;
        let count = usize::from(chunk.count);
        let (in_place, rebuilt) = chunk_rows_both_ways(&idx, &hist, &procs, c, 0..count);
        assert_eq!(in_place.len(), count);
        assert!(in_place == rebuilt, "chunk {c}: rows differ");
        for (_, _, frame) in &in_place {
            rows += frame.len();
            for (_, _, _, threads, handles, opt, gpu_shares) in frame {
                shares += usize::from(*gpu_shares != Default::default());
                disk += usize::from(opt[0].is_some() && opt[1].is_some());
                power += usize::from(opt[3].is_some());
                counts += usize::from(threads.is_some() && handles.is_some_and(|h| h > 50_000));
            }
        }
        // A window that starts and ends inside the chunk.
        if count < 60 {
            continue;
        }
        let (in_place, rebuilt) = chunk_rows_both_ways(&idx, &hist, &procs, c, 37..count - 11);
        assert_eq!(in_place.len(), count - 48);
        assert!(in_place == rebuilt, "chunk {c}: rows of a window differ");
    }
    assert!(sealed >= 2, "the day has sealed chunks");
    assert!(rows > 0 && shares > 0 && disk > 0 && power > 0 && counts > 0);
    let _ = fs::remove_dir_all(&dir);
}

/// The files of the reader day in `dir`, by extension.
fn day_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let stem = day_path(dir, READER_DAY);
    let stem = stem.file_stem().unwrap().to_owned();
    let mut files = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        if p.file_stem() == Some(stem.as_os_str()) && p.is_file() {
            let ext = p.extension().unwrap().to_string_lossy().into_owned();
            files.push((ext, fs::read(&p).unwrap()));
        }
    }
    files
}

fn write_day_files(dir: &Path, files: &[(String, Vec<u8>)]) {
    for (ext, bytes) in files {
        rewrite_in_place(&day_path(dir, READER_DAY).with_extension(ext), bytes);
    }
}

/// A seal appends the frames of a tail to `.hist`, then deletes the tail.
/// A reader that took the `.hist` length before the seal and reads the
/// tails after it finds those frames in neither: it must read the day again.
#[test]
fn frames_sealed_out_of_a_tail_while_the_day_is_read_stay_visible() {
    let base = READER_DAY * DAY_MS + 7_200_000;
    let procs = |_| vec![proc(9, "Contoso.exe", 2.0, 1 << 20)];
    // Before the seal: the frames are in a tail.
    let dir_a = temp_dir("reader-seal-race-a");
    let mut rec = HistoryRecorder::new(dir_a.clone());
    for f in 0..30 {
        rec.record(&snapshot(base + f * FRAME_MS, 10.0 + f as f32, procs(f)));
    }
    let before = day_files(&dir_a);
    drop(rec);
    assert!(
        before
            .iter()
            .any(|(ext, b)| ext.starts_with("tail") && b.len() > 5),
        "the frames are in a tail"
    );
    // After it: the same frames in `.hist`, no tail.
    let dir_b = temp_dir("reader-seal-race-b");
    record_without_tail(&dir_b, base, 30, procs);
    let after = day_files(&dir_b);

    let dir_n = temp_dir("reader-seal-race-n");
    write_day_files(&dir_n, &before);
    let committed = index(&day_path(&dir_n, READER_DAY)).unwrap().frame_len();
    assert!(committed > 0);

    let dir_r = temp_dir("reader-seal-race-r");
    write_day_files(&dir_r, &before);
    let path_r = day_path(&dir_r, READER_DAY);
    let seal = {
        let path_r = path_r.clone();
        move || {
            write_day_files(path_r.parent().unwrap(), &after);
            for ext in ["tail", "tail1"] {
                let _ = fs::remove_file(path_r.with_extension(ext));
            }
        }
    };
    index::set_test_before_tail_read(path_r.clone(), seal);
    let idx = index(&path_r).unwrap();
    assert!(
        idx.frame_len() >= committed,
        "{} of {committed} frames",
        idx.frame_len()
    );
    for dir in [dir_a, dir_b, dir_n, dir_r] {
        let _ = fs::remove_dir_all(&dir);
    }
}
