//! Merging a raw day into a merged day file, and checking the result
//! before it replaces the raw day.
use super::aggregate::{FastMinuteAgg, PendingMinute};
use super::proc_block::build_v6_proc_raw_bounded;
use super::roll::V6QuarterRoll;
use super::sys_block::encode_v6_sys_raw;
use super::*;

/// Soft row-count hint triggering an early `V6_BLOCK` split before encoding.
const MAX_V6_BLOCK_ROWS: usize = 100_000;

/// Groups finished minutes into blocks of up to five minutes of the same
/// channels and writes them, with the presence masks and the quarter-hour
/// summaries between them.
struct BlockWriter<'a> {
    day: i64,
    catalog: &'a Catalog,
    peak_ch: Option<usize>,
    max_proc_raw_bytes: usize,
    minutes: Vec<PendingMinute>,
    slot: Option<i64>,
    prev_mask: Vec<u8>,
    minutes_written: usize,
    rows_written: usize,
    qroll: V6QuarterRoll,
}

impl BlockWriter<'_> {
    fn push(&mut self, m: PendingMinute, out: &mut BufWriter<fs::File>) -> io::Result<()> {
        let bslot = align(m.ts, 0, 5 * MINUTE_MS);
        let mask_changed = m.present != self.prev_mask;
        let cur_rows: usize = self.minutes.iter().map(|pm| pm.rows.len()).sum();
        let row_split = !self.minutes.is_empty() && cur_rows + m.rows.len() > MAX_V6_BLOCK_ROWS;
        if self
            .slot
            .is_some_and(|cur| cur != bslot || mask_changed || row_split)
        {
            self.flush(out)?;
        }
        if mask_changed {
            let mut pbuf = Vec::with_capacity(m.present.len() + 8);
            write_v5_packet(&mut pbuf, V5_PRESENCE, &m.present);
            out.write_all(&pbuf)?;
            self.prev_mask.clone_from(&m.present);
        }
        self.slot = Some(bslot);
        self.minutes.push(m);
        Ok(())
    }

    fn flush(&mut self, out: &mut BufWriter<fs::File>) -> io::Result<()> {
        let Some(bslot) = self.slot.take() else {
            return Ok(());
        };
        if self.minutes.is_empty() {
            return Ok(());
        }
        let block_start_ms = (bslot - self.day * DAY_MS) as u32;
        let mut minutes = std::mem::take(&mut self.minutes);
        self.encode(out, block_start_ms, &mut minutes)?;
        for m in &minutes {
            self.rows_written += m.rows.len();
            self.qroll
                .observe_minute(self.minutes_written, m, self.peak_ch, self.catalog, out)?;
            self.minutes_written += 1;
        }
        minutes.clear();
        self.minutes = minutes;
        if out.stream_position()? > MAX_FILE_BYTES as u64 {
            return Err(invalid());
        }
        Ok(())
    }

    /// Writes `minutes` (of the five-minute slot at `block_start_ms`) as one
    /// block, or, when their process plane would exceed
    /// `max_proc_raw_bytes`, as blocks of halves of them.
    fn encode(
        &self,
        out: &mut impl Write,
        block_start_ms: u32,
        minutes: &mut [PendingMinute],
    ) -> io::Result<()> {
        if minutes.is_empty() {
            return Ok(());
        }
        if let Some(proc_raw) = build_v6_proc_raw_bounded(minutes, self.max_proc_raw_bytes) {
            return self.write_block(out, block_start_ms, minutes, &proc_raw);
        }
        if minutes.len() <= 1 {
            return Err(invalid());
        }
        let (left, right) = minutes.split_at_mut(minutes.len() / 2);
        self.encode(out, block_start_ms, left)?;
        self.encode(out, block_start_ms, right)
    }

    fn write_block(
        &self,
        out: &mut impl Write,
        block_start_ms: u32,
        minutes: &mut [PendingMinute],
        proc_raw: &[u8],
    ) -> io::Result<()> {
        debug_assert!(!minutes.is_empty() && minutes.len() <= 5);
        let block_ts = self.day * DAY_MS + i64::from(block_start_ms);
        let mut minute_mask = 0u16;
        for m in minutes.iter() {
            let bit = ((m.ts - block_ts) / MINUTE_MS) as u16;
            debug_assert!(bit < 5);
            minute_mask |= 1u16 << bit;
        }
        let sys_raw = encode_v6_sys_raw(minutes, self.catalog, self.peak_ch);
        let sys_blob = wrap_crc_blob(deflate_compress_vec(&sys_raw, 15));
        let proc_blob = wrap_crc_blob(deflate_compress_vec(proc_raw, 15));

        let mut hdr = Vec::with_capacity(18);
        hdr.extend_from_slice(&block_start_ms.to_le_bytes());
        hdr.extend_from_slice(&minute_mask.to_le_bytes());
        put_uvar(&mut hdr, sys_blob.len() as u64);
        put_uvar(&mut hdr, proc_blob.len() as u64);

        let mut pkt = Vec::with_capacity(hdr.len() + 10);
        write_v5_packet(&mut pkt, V6_BLOCK, &hdr);
        out.write_all(&pkt)?;
        out.write_all(&sys_blob)?;
        out.write_all(&proc_blob)
    }
}

/// Merges either a v5 (`ARGH\x05`) or legacy v3 (`ARGH\x03`) raw day into an
/// atomic, power-safe `ARGH\x06` sealed day file.
pub(in crate::history) fn merge_day_v6(dir: &Path, day: i64, cap: u32) -> io::Result<()> {
    let path = day_path(dir, day);
    let tmp = path.with_extension("merge-tmp");
    let mut primary = fs::File::open(&path)?;
    let source_meta = primary.metadata()?;
    let len = usize::try_from(source_meta.len()).map_err(|_| invalid())?;
    if !(5..=MAX_FILE_BYTES).contains(&len) {
        return Err(invalid());
    }
    let mut magic = [0; 5];
    primary.read_exact(&mut magic)?;
    if &magic != V5_MAGIC && &magic != V3_MAGIC {
        return Err(invalid());
    }
    let mut hist_bytes = Vec::with_capacity(len);
    hist_bytes.extend_from_slice(&magic);
    (&mut primary)
        .take((len - 5) as u64)
        .read_to_end(&mut hist_bytes)?;
    drop(primary);
    if hist_bytes.len() != len {
        return Err(invalid());
    }

    let proc_path = path.with_extension("proc");
    // The writer creates `.proc` with the first process rows it seals: a day
    // that ended before then has none, and its `.tail` holds its own rows.
    let mut proc_file = match File::open(&proc_path) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let proc_meta_len = match &proc_file {
        Some(file) => file.metadata()?.len(),
        None => 0,
    };
    let mut tail_proc_overlay: Option<(u64, Vec<u8>)> = None;

    let mut idx = Index {
        day,
        version: magic[4],
        valid: 5,
        ..Default::default()
    };
    if idx.version == V5_VERSION {
        idx.scan_v5(&hist_bytes[5..], proc_meta_len, None);
        if idx.valid != len || idx.limited {
            return Err(invalid());
        }
        let mut tail_blobs: Vec<(Option<i64>, usize, Vec<u8>)> = Vec::new();
        for g in 0..2 {
            let tail_path = tail_path_gen(&path, g);
            if let Ok(mut tf) = File::open(&tail_path)
                && let Ok(tbytes) = read_tail_bounded(&mut tf)
                && tbytes.len() > 5
            {
                let first_ts = peek_v5_tail_first_frame_ts(&tbytes);
                tail_blobs.push((first_ts, g, tbytes));
            }
        }
        tail_blobs.sort_by_key(|&(ts, g, _)| (ts.is_none(), ts.unwrap_or(i64::MAX), g));
        let p_base = idx.proc_end;
        let mut combined_proc = Vec::new();
        for (_, _, tbytes) in tail_blobs {
            let unpack = unpack_v5_tail_to_streams(&tbytes, &idx, 2, 3);
            if !unpack.hist_bytes.is_empty()
                && hist_bytes.len().saturating_add(unpack.hist_bytes.len()) <= MAX_FILE_BYTES
            {
                let trial_proc_len = idx.proc_end.saturating_add(unpack.proc_bytes.len() as u64);
                let mut trial_idx = idx.clone();
                let scanned = trial_idx.scan_v5(&unpack.hist_bytes, trial_proc_len, None);
                if scanned == unpack.hist_bytes.len() && !trial_idx.limited {
                    hist_bytes.extend_from_slice(&unpack.hist_bytes);
                    idx = trial_idx;
                    combined_proc.extend_from_slice(&unpack.proc_bytes);
                }
            }
        }
        if !combined_proc.is_empty() {
            tail_proc_overlay = Some((p_base, combined_proc));
        }
    } else {
        idx.scan(&hist_bytes[5..], proc_meta_len, None);
    }
    if idx.valid != hist_bytes.len() || idx.limited || idx.frame_len() == 0 {
        return Err(invalid());
    }

    let result = (|| {
        let mut out = BufWriter::with_capacity(64 * 1024, fs::File::create_new(&tmp)?);
        out.write_all(MINUTE_V6_MAGIC)?;

        let mut dict_buf = Vec::with_capacity(8192);
        // The channel dictionary, with label changes during the day moved
        // to the start of their minute.
        let channels: Vec<(usize, HistoryChannel)> = if idx.labels.is_empty() {
            idx.catalog.rows.iter().cloned().enumerate().collect()
        } else {
            idx.labels
                .iter()
                .map(|(ts, i, label)| {
                    let mut c = idx.catalog.rows[*i].clone();
                    c.first = align(*ts, 0, MINUTE_MS);
                    c.label.clone_from(label);
                    (*i, c)
                })
                .collect()
        };
        write_v5_channel_batch(&mut dict_buf, &channels);

        let mut prog_by_exact: FastMap<&str, u32> = FastMap::default();
        for (i, name) in idx.programs.iter().enumerate() {
            prog_by_exact.entry(name.as_str()).or_insert(i as u32);
        }
        if !idx.programs.is_empty() {
            let refs: Vec<&str> = idx.programs.iter().map(String::as_str).collect();
            write_v5_program_batches(&mut dict_buf, 0, &refs);
        }
        if !idx.ids.is_empty() {
            let batch: Vec<(&Identity, Option<u32>)> = idx
                .ids
                .iter()
                .map(|id| (id, prog_by_exact.get(id.name.as_ref()).copied()))
                .collect();
            write_v5_instance_batches(&mut dict_buf, 0, day * DAY_MS, &batch);
        }
        out.write_all(&dict_buf)?;
        drop(dict_buf);

        let n_ch = idx.catalog.rows.len();
        let peak_ch = idx.catalog.by_key.get("cpuPeak").copied();
        let mut agg = FastMinuteAgg::new(n_ch, idx.ids.len());
        #[cfg(test)]
        let max_proc_raw_bytes = TEST_V6_PROC_RAW_CAP
            .with(|c| c.get())
            .unwrap_or(MAX_V6_PROC_RAW_BYTES);
        #[cfg(not(test))]
        let max_proc_raw_bytes = MAX_V6_PROC_RAW_BYTES;
        let mut blocks = BlockWriter {
            day,
            catalog: &idx.catalog,
            peak_ch,
            max_proc_raw_bytes,
            minutes: Vec::with_capacity(15),
            slot: None,
            prev_mask: Vec::new(),
            minutes_written: 0,
            rows_written: 0,
            qroll: V6QuarterRoll::new(n_ch),
        };

        let day_end = (day + 1) * DAY_MS;
        let total_frames = idx.frame_len();

        let mut feed_frame = |frame_idx: usize,
                              ts: i64,
                              span: i64,
                              get_val: &dyn Fn(usize) -> f64,
                              rows: &[(usize, Metrics)],
                              progs: Option<(u32, Vec<(u16, u16)>)>|
         -> io::Result<()> {
            let next = idx
                .frame_day_ms(frame_idx + 1)
                .map_or(day_end, |ms| day * DAY_MS + i64::from(ms));
            if next < ts {
                return Err(invalid());
            }
            let frame_end = (ts + span).min(next);
            let mut cur_ts = ts;
            while cur_ts < frame_end {
                let slot = align(cur_ts, 0, MINUTE_MS);
                let end = frame_end.min(slot + MINUTE_MS);
                if slot != agg.ts {
                    if let Some(finished) = agg.take_minute(&idx.ids, cap, &idx.catalog, peak_ch) {
                        blocks.push(finished, &mut out)?;
                    }
                    agg.ts = slot;
                }
                if progs.is_some() {
                    agg.programs.clone_from(&progs);
                }
                if let Some(last) = agg.coverage.last_mut().filter(|v| v.1 == cur_ts) {
                    last.1 = end;
                } else {
                    agg.coverage.push((cur_ts, end));
                }
                for (j, b) in agg.bands.iter_mut().enumerate() {
                    let v = get_val(j);
                    if v != f64::NEG_INFINITY {
                        agg.present[j / 8] |= 1 << (j % 8);
                    }
                    b.add(v);
                    if v.is_finite() && !b.sum.is_finite() {
                        b.sum = f64::MAX.copysign(b.sum);
                    }
                }
                for &(id, metrics) in rows {
                    if id >= idx.ids.len() {
                        return Err(invalid());
                    }
                    agg.add_proc(id, metrics, cur_ts, end - cur_ts)?;
                }
                cur_ts = end;
            }
            Ok(())
        };

        if idx.version == V5_VERSION {
            let mut global_frame = 0usize;
            for chunk in &idx.v5_chunks {
                let h_slice = hist_bytes
                    .get(chunk.hist_offset as usize..chunk.hist_end as usize)
                    .ok_or_else(invalid)?;
                let want_proc = usize::try_from(
                    chunk
                        .proc_end
                        .checked_sub(chunk.proc_offset)
                        .ok_or_else(invalid)?,
                )
                .map_err(|_| invalid())?;
                let p_vec = if want_proc == 0 {
                    Vec::new()
                } else if let Some((p_base, ref vp)) = tail_proc_overlay
                    && chunk.proc_offset >= p_base
                {
                    let o0 = usize::try_from(chunk.proc_offset - p_base).map_err(|_| invalid())?;
                    let o1 = o0.checked_add(want_proc).ok_or_else(invalid)?;
                    vp.get(o0..o1).ok_or_else(invalid)?.to_vec()
                } else {
                    let s = read_slice_clamped_from_open(
                        proc_file.as_mut().ok_or_else(invalid)?,
                        &proc_path,
                        chunk.proc_offset,
                        want_proc,
                    )
                    .ok_or_else(invalid)?;
                    if s.len() != want_proc {
                        return Err(invalid());
                    }
                    s
                };
                let count = usize::from(chunk.count);
                let mut seen_in_chunk = 0usize;
                let mut feed_err: Option<io::Error> = None;
                let ok = stream_v5_chunk_frames(
                    h_slice,
                    Some(&p_vec),
                    &idx,
                    0..count,
                    true,
                    true,
                    |ts, span, vals, rows, progs_slice, pcount, proc_ok| {
                        if !proc_ok {
                            feed_err = Some(invalid());
                            return false;
                        }
                        let progs = (pcount > 0 || !progs_slice.is_empty())
                            .then(|| (pcount, progs_slice.to_vec()));
                        if let Err(e) = feed_frame(
                            global_frame,
                            ts,
                            span,
                            &|j| vals.get(j).copied().unwrap_or(f64::NEG_INFINITY),
                            rows,
                            progs,
                        ) {
                            feed_err = Some(e);
                            return false;
                        }
                        global_frame += 1;
                        seen_in_chunk += 1;
                        true
                    },
                )
                .is_some();
                if let Some(e) = feed_err {
                    return Err(e);
                }
                if !ok || seen_in_chunk != count {
                    return Err(invalid());
                }
            }
            if global_frame != total_frames {
                return Err(invalid());
            }
        } else {
            // A v3 day: read each frame's slice of `.proc`, not the whole file.
            let mut rows_buf = Vec::new();
            for i in 0..total_frames {
                let (day_ms, off) = idx.frames[i];
                let slice = hist_bytes.get(off as usize..).ok_or_else(invalid)?;
                let (tag, payload) = next_packet(slice).ok_or_else(invalid)?;
                if tag != FRAME {
                    return Err(invalid());
                }
                let f = Stored::parse(payload).ok_or_else(invalid)?;
                if f.ts.div_euclid(DAY_MS) != day
                    || f.ts.rem_euclid(DAY_MS) != i64::from(day_ms)
                    || f.values.len() > idx.catalog.bytes
                {
                    return Err(invalid());
                }
                let p_raw = if f.len == 0 {
                    Vec::new()
                } else {
                    let s = read_slice_clamped_from_open(
                        proc_file.as_mut().ok_or_else(invalid)?,
                        &proc_path,
                        f.offset,
                        f.len,
                    )
                    .ok_or_else(invalid)?;
                    if s.len() != f.len {
                        return Err(invalid());
                    }
                    s
                };
                rows_buf.clear();
                decode_rows(&p_raw, |id, m| rows_buf.push((id, m))).ok_or_else(invalid)?;
                if rows_buf.iter().any(|(id, _)| *id >= idx.ids.len()) {
                    return Err(invalid());
                }
                let progs = slice
                    .get(5 + payload.len()..)
                    .and_then(next_packet)
                    .filter(|&(t, p)| {
                        t == PROGRAMS && p.len() == PROGRAMS_LEN && p.get(..2) != Some(&[0, 0][..])
                    })
                    .and_then(|(_, p)| parse_raw_programs_packet(p, idx.programs.len()));
                feed_frame(
                    i,
                    f.ts,
                    f.span,
                    &|j| f.value(j, &idx.catalog),
                    &rows_buf,
                    progs,
                )?;
            }
        }

        if let Some(finished) = agg.take_minute(&idx.ids, cap, &idx.catalog, peak_ch) {
            blocks.push(finished, &mut out)?;
        }
        blocks.flush(&mut out)?;
        blocks.qroll.flush(&idx.catalog, &mut out)?;

        let mut tail_buf = Vec::with_capacity(256);
        for g in &idx.gaps {
            let mut data = g.from.to_le_bytes().to_vec();
            data.extend_from_slice(&g.to.to_le_bytes());
            data.push(match g.reason {
                "off" => 0,
                "shutdown" => 2,
                "sleep" => 3,
                "notRunning" => 4,
                _ => 1,
            });
            write_v5_packet(&mut tail_buf, V6_GAP, &data);
        }
        // Carry the v5 tamper flags into v6: merged days have no chunk
        // descriptors or signatures left to re-check on read.
        let untrusted = idx.untrusted_ranges(day);
        if !untrusted.is_empty() {
            let mut data = Vec::with_capacity(untrusted.len() * 16);
            for (from, to) in &untrusted {
                data.extend_from_slice(&from.to_le_bytes());
                data.extend_from_slice(&to.to_le_bytes());
            }
            write_v5_packet(&mut tail_buf, V6_UNTRUSTED, &data);
        }
        let edges = encode_v6_edges([
            idx.first.ok_or_else(invalid)?,
            idx.last.ok_or_else(invalid)?,
        ]);
        write_v5_packet(&mut tail_buf, V6_EDGES, &edges);
        write_v5_packet(&mut tail_buf, V6_SEALED, V6_SEAL);
        out.write_all(&tail_buf)?;
        out.flush()?;
        if out.get_ref().metadata()?.len() > MAX_FILE_BYTES as u64 {
            return Err(invalid());
        }
        out.get_ref().sync_all()?;
        drop(out);

        // Decode every block of the new file before it replaces the raw day:
        // on a mismatch the raw day and its sidecars stay as they are.
        if let Err(e) =
            verify_merged_v6_file(&tmp, day, blocks.minutes_written, blocks.rows_written)
        {
            crate::diagnostics::warn(
                "history minute merge verify",
                format!(
                    "merged v6 verification failed; preserving source day; path={}",
                    crate::diagnostics::path(&path)
                ),
            );
            return Err(e);
        }

        let _publish = maintenance::PUBLICATION
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let current = fs::metadata(&path)?;
        if current.len() != source_meta.len()
            || current.modified()? != source_meta.modified()?
            || current.created()? != source_meta.created()?
        {
            return Err(invalid());
        }
        maintenance::rename_file(&tmp, &path, maintenance::RenameMode::Replace)?;
        forget(dir);
        maintenance::remove_sidecars(&path)
    })();
    if result.is_err() {
        let _ = maintenance::remove_if_exists(&tmp);
    }
    result
}

/// Parses a legacy v3 34-byte `PROGRAMS` packet into `(program_count, Vec<(prog_id, count)>)`.
fn parse_raw_programs_packet(p: &[u8], max_programs: usize) -> Option<(u32, Vec<(u16, u16)>)> {
    if p.len() != PROGRAMS_LEN {
        return None;
    }
    let total = u32::from(u16::from_le_bytes([p[0], p[1]]));
    let mut list = Vec::new();
    for chunk in p[2..].as_chunks::<4>().0 {
        let id = u16::from_le_bytes([chunk[0], chunk[1]]);
        let count = u16::from_le_bytes([chunk[2], chunk[3]]);
        if count == 0 {
            continue;
        }
        if usize::from(id) >= max_programs {
            return None;
        }
        list.push((id, count));
    }
    Some((total, list))
}

/// Decodes every block of the merged day file `tmp` (both planes), which
/// must hold `expected_minutes` minutes and `expected_proc_rows` process
/// rows.
pub(in crate::history) fn verify_merged_v6_file(
    tmp: &Path,
    day: i64,
    expected_minutes: usize,
    expected_proc_rows: usize,
) -> io::Result<()> {
    let mut f = File::open(tmp)?;
    let bytes = read_bounded(&mut f)?;
    if bytes.len() < MINUTE_V6_MAGIC.len() || !bytes.starts_with(MINUTE_V6_MAGIC) {
        return Err(invalid());
    }
    let mut v6_idx = Index {
        day,
        version: MINUTE_VERSION,
        valid: MINUTE_V6_MAGIC.len(),
        ..Default::default()
    };
    v6_idx.scan_v6(&bytes[MINUTE_V6_MAGIC.len()..]);
    if v6_idx.valid != bytes.len()
        || v6_idx.limited
        || !v6_idx.is_sealed()
        || v6_idx.frames.len() != expected_minutes
    {
        return Err(invalid());
    }
    let mut decoded_mins = 0usize;
    let mut decoded_rows = 0usize;
    for block in &v6_idx.v6_blocks {
        let sys_slice = bytes
            .get(block.sys_offset as usize..block.proc_offset() as usize)
            .ok_or_else(invalid)?;
        let proc_slice = bytes
            .get(block.proc_offset() as usize..block.end_offset() as usize)
            .ok_or_else(invalid)?;
        let sys_mins = decode_v6_sys_block(sys_slice, day, block, &v6_idx).ok_or_else(invalid)?;
        if sys_mins.len() != block.minute_mask.count_ones() as usize {
            return Err(invalid());
        }
        let proc_mins = decode_v6_proc_block(proc_slice, &sys_mins, &v6_idx).ok_or_else(invalid)?;
        if proc_mins.len() != sys_mins.len() {
            return Err(invalid());
        }
        decoded_mins += sys_mins.len();
        decoded_rows += proc_mins.iter().map(|pm| pm.rows.len()).sum::<usize>();
    }
    if decoded_mins != expected_minutes || decoded_rows != expected_proc_rows {
        return Err(invalid());
    }
    Ok(())
}
