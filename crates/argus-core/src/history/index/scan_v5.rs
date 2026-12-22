//! Indexing a raw day (`ARGH\x05`) from its `.hist` packets or from the
//! checkpoint records in `.idx`.
use super::*;

impl Index {
    /// Adds catalog channel `i`, refusing one that disagrees with the catalog.
    pub(super) fn register_channel(&mut self, i: usize, c: HistoryChannel) -> Option<()> {
        if i == MAX_CHANNELS && i == self.catalog.rows.len() {
            self.limited = true;
            return None;
        }
        if self.labels.len() >= MAX_FRAMES {
            self.limited = true;
            return None;
        }
        if i > self.catalog.rows.len()
            || self
                .catalog
                .rows
                .get(i)
                .is_some_and(|old| old.key != c.key || old.unit != c.unit)
            || self.catalog.by_key.get(&c.key).is_some_and(|&j| j != i)
        {
            return None;
        }
        let j = self.catalog.register(
            &c.key,
            &c.unit,
            &c.group,
            &c.label,
            c.device.as_deref(),
            c.first,
        )?;
        self.catalog.rows[j].service = c.service;
        self.labels.push((c.first, j, c.label));
        Some(())
    }

    /// Records a channel, program, instance or presence packet, which raw
    /// and merged days write alike. Presence starts at frame `frame`.
    pub(super) fn record_dictionary(
        &mut self,
        tag: u8,
        p: &[u8],
        total: usize,
        frame: usize,
        scratch: &mut Vec<u8>,
    ) -> Option<()> {
        if matches!(tag, v5::V5_CHANNEL | v5::V5_PROGRAM | v5::V5_INSTANCE)
            && p.len() > MAX_METADATA_BYTES
        {
            self.limited = true;
            return None;
        }
        match tag {
            v5::V5_CHANNEL => {
                for (i, c) in v5::decode_v5_channels(p)? {
                    self.register_channel(i, c)?;
                }
            }
            v5::V5_PROGRAM => {
                let orig_len = self.programs.len();
                let first_id = v5::decode_v5_program_batch_into(
                    p,
                    scratch,
                    &mut self.programs,
                    &mut self.program_arcs,
                )?;
                if first_id != orig_len {
                    self.programs.truncate(orig_len);
                    self.program_arcs.truncate(orig_len);
                    return None;
                }
                if self.programs.len() > MAX_INSTANCES {
                    self.programs.truncate(orig_len);
                    self.program_arcs.truncate(orig_len);
                    self.limited = true;
                    return None;
                }
                self.process_bytes += total as u64;
            }
            v5::V5_INSTANCE => {
                let orig_len = self.ids.len();
                v5::decode_v5_instance_batch_into(
                    p,
                    self.day * DAY_MS,
                    &self.program_arcs,
                    scratch,
                    &mut self.ids,
                    Some(orig_len),
                )?;
                if self.ids.len() > MAX_INSTANCES {
                    self.ids.truncate(orig_len);
                    self.limited = true;
                    return None;
                }
                self.process_bytes += total as u64;
            }
            v5::V5_PRESENCE => {
                if self.masks.len() >= MAX_FRAMES {
                    self.limited = true;
                    return None;
                }
                if p.len() != self.catalog.rows.len().div_ceil(8) {
                    return None;
                }
                self.masks.push((frame, p.to_vec()));
            }
            _ => return None,
        }
        Some(())
    }

    /// Scans v5 (`ARGH\x05`) primary packets or `ARGI\x01` checkpoint inner records.
    pub(in crate::history) fn scan_v5(
        &mut self,
        bytes: &[u8],
        proc_limit: u64,
        checkpoint_end: Option<usize>,
    ) -> usize {
        self.scan_v5_records(bytes, proc_limit, checkpoint_end, &mut Vec::new())
    }

    /// `scan_v5`. Checkpoint descriptors of chunks written frame by frame
    /// that start before the records preceding them (see
    /// `record_v5_idx_chunk`) add their offset to `inner_dict_chunks`, for
    /// `load_v5_checkpoints` to check against `.hist`.
    fn scan_v5_records(
        &mut self,
        mut bytes: &[u8],
        proc_limit: u64,
        checkpoint_end: Option<usize>,
        inner_dict_chunks: &mut Vec<u32>,
    ) -> usize {
        let start_len = bytes.len();
        let limit = checkpoint_end.unwrap_or(MAX_FILE_BYTES);
        // Absolute file offset of `bytes[0]`: chunk descriptors and `at` store
        // absolute offsets, so signature verification subtracts this to index
        // into the slice (which may start mid-file after a checkpoint prefix).
        let slice_base = self.valid;
        // The full `.hist` slice, kept unadvanced: chunk descriptors store
        // absolute offsets, so signature verification indexes into this.
        let full_bytes = bytes;
        let mut scratch = Vec::new();
        // Offsets of the `V5_PROGRAM` / `V5_INSTANCE` checkpoint records read
        // since the last record of another kind.
        let mut dict_run: Vec<usize> = Vec::new();
        while let Some((tag, p, total)) = v5::next_v5_packet(bytes) {
            // A chunk descriptor (tag 9, checkpoints only) stands for many
            // `.hist` packets: it moves `valid` to the chunk's end.
            if tag == 9 {
                if checkpoint_end.is_none()
                    || self
                        .record_v5_idx_chunk(p, proc_limit, limit, &dict_run, inner_dict_chunks)
                        .is_none()
                {
                    break;
                }
                dict_run.clear();
                bytes = &bytes[total..];
                continue;
            }
            let at = self.valid;
            let Some(end) = at.checked_add(total) else {
                break;
            };
            if end > limit
                || self
                    .record_v5(
                        at,
                        end,
                        tag,
                        p,
                        proc_limit,
                        &mut scratch,
                        full_bytes,
                        slice_base,
                    )
                    .is_none()
            {
                break;
            }
            if checkpoint_end.is_some() {
                if tag == v5::V5_PROGRAM || tag == v5::V5_INSTANCE {
                    dict_run.push(at);
                } else {
                    dict_run.clear();
                }
            }
            self.valid = end;
            bytes = &bytes[total..];
        }
        start_len - bytes.len()
    }

    fn record_v5_idx_chunk(
        &mut self,
        p: &[u8],
        proc_limit: u64,
        limit: usize,
        dict_run: &[usize],
        inner_dict_chunks: &mut Vec<u32>,
    ) -> Option<()> {
        let (mut chunk, is_cont, pbytes, stamps) =
            v5::decode_v5_idx_chunk(p, self.day, self.boot, self.v5_frame_count)?;
        let (s0, s1) = match &stamps {
            v5::DecodedIdxStamps::Uniform(a, b) => (*a, *b),
            v5::DecodedIdxStamps::Detailed(v) => (*v.first()?, *v.last()?),
        };
        // A chunk starts where the records before its descriptor end, except
        // a chunk written frame by frame (degraded mode): program and instance
        // records written between its frames are listed before its descriptor
        // although they lie inside it, so it starts where one of them does.
        // Its first packet is then a frame, never a sealed chunk;
        // `load_v5_checkpoints` checks that in `.hist`.
        let offset = chunk.hist_offset as usize;
        let inner_dicts = offset != self.valid;
        if (inner_dicts && !dict_run.contains(&offset))
            || self.valid >= (chunk.hist_end as usize)
            || (chunk.hist_end as usize) > limit
            || self
                .v5_chunks
                .last()
                .is_some_and(|prev_c| prev_c.hist_end > chunk.hist_offset)
        {
            return None;
        }
        if (self.v5_frame_count as usize).checked_add(usize::from(chunk.count))? > MAX_FRAMES {
            self.limited = true;
            return None;
        }
        if self.last.is_some_and(|prev| s0.ts <= prev.ts) {
            return None;
        }
        let prev_proc_end = self.proc_end;
        let next_proc = prev_proc_end.checked_add(pbytes)?;
        if next_proc > proc_limit {
            return None;
        }
        let added_frames = u32::from(chunk.count);
        let chunk_hist_end = chunk.hist_end as usize;
        if is_cont {
            let prev_c = self.v5_chunks.last_mut()?;
            let old_count = prev_c.count;
            let new_count = old_count.checked_add(chunk.count)?;
            if new_count > v5::MAX_CHUNK_FRAMES {
                return None;
            }
            prev_c.hist_end = chunk.hist_end;
            prev_c.proc_end = next_proc;
            let expected_next_ms = prev_c
                .first_ms
                .checked_add(u32::from(old_count) * (FRAME_MS as u32));
            if prev_c.custom_ms.is_some()
                || chunk.custom_ms.is_some()
                || expected_next_ms != Some(chunk.first_ms)
            {
                let mut list = Vec::with_capacity(usize::from(new_count));
                list.extend((0..usize::from(old_count)).map(|k| prev_c.frame_ms(k)));
                list.extend((0..usize::from(chunk.count)).map(|k| chunk.frame_ms(k)));
                prev_c.custom_ms = Some(list);
            }
            prev_c.count = new_count;
        } else {
            if self.v5_chunks.len() >= MAX_FRAMES {
                self.limited = true;
                return None;
            }
            chunk.proc_offset = prev_proc_end;
            chunk.proc_end = next_proc;
            self.v5_chunks.push(chunk);
        }
        self.proc_end = next_proc;
        match stamps {
            v5::DecodedIdxStamps::Uniform(a, b) => {
                self.push_stamp(a);
                self.last = Some(b);
            }
            v5::DecodedIdxStamps::Detailed(list) => {
                for s in list {
                    self.push_stamp(s);
                }
            }
        }
        self.v5_chunk_prev_ts = s1.ts;
        self.v5_chunk_prev_awake = s1.awake;
        self.v5_frame_count += added_frames;
        self.valid = chunk_hist_end;
        if inner_dicts {
            inner_dict_chunks.push(offset as u32);
        }
        Some(())
    }

    /// Takes a frame recorded at `ts` as the day's next one.
    fn push_frame(&mut self, ts: i64, span: i64, awake: i64) {
        self.push_stamp(Stamp {
            ts,
            span,
            boot: self.boot,
            awake,
            stop: 0,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn record_v5(
        &mut self,
        at: usize,
        end: usize,
        tag: u8,
        p: &[u8],
        proc_limit: u64,
        scratch: &mut Vec<u8>,
        hist_bytes: &[u8],
        slice_base: usize,
    ) -> Option<()> {
        let total = end - at;
        match tag {
            v5::V5_CHANNEL | v5::V5_PROGRAM | v5::V5_INSTANCE | v5::V5_PRESENCE => {
                let frame = self.v5_frame_count as usize;
                return self.record_dictionary(tag, p, total, frame, scratch);
            }
            v5::V5_MARKER if p.len() == 25 => match p[0] {
                1 => self.boot = i64::from_le_bytes(field(p, 9)?),
                2 | 3 => {
                    if let Some(s) = &mut self.last {
                        s.stop = p[0];
                    }
                }
                _ => return None,
            },
            v5::V5_SYS_ROLL => {
                if !self.disordered
                    && let Some(r) = v5::parse_v5_sys_roll(p, self)
                {
                    self.summaries.push(r);
                }
            }
            v5::V5_SEALED_CHUNK => {
                if self.v5_frame_count as usize >= MAX_FRAMES || self.v5_chunks.len() >= MAX_FRAMES
                {
                    self.limited = true;
                    return None;
                }
                let (clocks, proc_blob_len, _) = v5::parse_v5_sealed_chunk_header(p)?;
                let &(first_ts, _, _) = clocks.first()?;
                let &(last_ts, last_awake, _) = clocks.last()?;
                if first_ts.div_euclid(DAY_MS) != self.day
                    || last_ts.div_euclid(DAY_MS) != self.day
                    || self.last.is_some_and(|s| first_ts <= s.ts)
                {
                    return None;
                }
                if (self.v5_frame_count as usize).saturating_add(clocks.len()) > MAX_FRAMES {
                    self.limited = true;
                    return None;
                }
                let next_proc = self.proc_end.checked_add(proc_blob_len as u64)?;
                if next_proc > proc_limit {
                    return None;
                }
                let p_off = self.proc_end;
                self.proc_end = next_proc;
                self.v5_chunk_prev_ts = last_ts;
                self.v5_chunk_prev_awake = last_awake;

                let first_ms = first_ts.rem_euclid(DAY_MS) as u32;
                let is_uniform = clocks.iter().enumerate().all(|(k, &(ts, _, sp))| {
                    sp == FRAME_MS
                        && ts.rem_euclid(DAY_MS) as u32 == first_ms + (k as u32) * (FRAME_MS as u32)
                });
                let custom_ms = (!is_uniform).then(|| {
                    clocks
                        .iter()
                        .map(|&(ts, _, _)| ts.rem_euclid(DAY_MS) as u32)
                        .collect()
                });
                for &(ts, awake, span) in &clocks {
                    self.push_frame(ts, span, awake);
                }
                let first_frame = self.v5_frame_count;
                self.v5_frame_count += clocks.len() as u32;
                self.v5_chunks.push(v5::V5ChunkRef {
                    hist_offset: at as u32,
                    hist_end: end as u32,
                    proc_offset: p_off,
                    proc_end: next_proc,
                    first_frame,
                    first_ms,
                    count: clocks.len() as u16,
                    custom_ms,
                    attestation: signing::ChunkAttestation::Legacy,
                    sig_hash: None,
                });
            }
            // The per-chunk signature packet (tag 12) attests the chunk right
            // before it. Its body is every byte from the chunk's first packet
            // up to (but not including) this signature packet — the writer
            // signed exactly that span of `hist_buf` — and its payload links
            // to the previous signed chunk's signature hash. Verify it and
            // record the result on the chunk descriptor; a missing packet
            // (older build) leaves the chunk `Legacy`.
            signing::V5_CHUNK_SIGNATURE => {
                if let Some(chunk_idx) = self.v5_chunks.len().checked_sub(1) {
                    // The link expected by this chunk: the previous signed
                    // chunk's signature hash, or zeros when no earlier chunk
                    // was signed.
                    let prev = self.v5_chunks[..chunk_idx]
                        .iter()
                        .rev()
                        .find_map(|c| c.sig_hash)
                        .unwrap_or(signing::ZERO_PREV);
                    // `hist_offset` / `at` are absolute file offsets, but
                    // `hist_bytes` is the packet slice the caller handed us
                    // (it may start past the file header or after a
                    // checkpoint prefix). Convert by subtracting `slice_base`;
                    // the body is the `at - hist_offset` bytes right before
                    // this signature packet. Out-of-range falls back to Legacy
                    // rather than panicking.
                    let start = self.v5_chunks[chunk_idx].hist_offset as usize;
                    let body_start = start.saturating_sub(slice_base);
                    let body_end = at.saturating_sub(slice_base);
                    let attestation = hist_bytes
                        .get(body_start..body_end)
                        .map(|body| signing::verify_chunk(body, p, Some(&prev)))
                        .unwrap_or(signing::ChunkAttestation::Legacy);
                    let chunk = &mut self.v5_chunks[chunk_idx];
                    chunk.attestation = attestation;
                    chunk.sig_hash = signing::signature_link(p);
                }
            }
            v5::V5_KEYFRAME => {
                if self.v5_frame_count as usize >= MAX_FRAMES || self.v5_chunks.len() >= MAX_FRAMES
                {
                    self.limited = true;
                    return None;
                }
                let (ts, awake, span, proc_len, _) =
                    v5::split_v5_hist_frame_payload(p, v5::V5_KEYFRAME, 0, 0)?;
                // Frames must move forward, so that chunks stay in time order
                // and none is empty.
                if ts.div_euclid(DAY_MS) != self.day || self.last.is_some_and(|s| ts <= s.ts) {
                    return None;
                }
                let next_proc = self.proc_end.checked_add(proc_len as u64)?;
                if next_proc > proc_limit {
                    return None;
                }
                let p_off = self.proc_end;
                self.proc_end = next_proc;
                self.v5_chunk_prev_ts = ts;
                self.v5_chunk_prev_awake = awake;
                let ms = ts.rem_euclid(DAY_MS) as u32;
                self.push_frame(ts, span, awake);
                self.v5_chunks.push(v5::V5ChunkRef {
                    hist_offset: at as u32,
                    hist_end: end as u32,
                    proc_offset: p_off,
                    proc_end: next_proc,
                    first_frame: self.v5_frame_count,
                    first_ms: ms,
                    count: 1,
                    custom_ms: (span != FRAME_MS).then(|| vec![ms]),
                    attestation: signing::ChunkAttestation::Legacy,
                    sig_hash: None,
                });
                self.v5_frame_count += 1;
            }
            v5::V5_DELTA_FRAME | v5::V5_STD_DELTA => {
                if self.v5_chunks.is_empty() {
                    return None;
                }
                let (ts, awake, span, proc_len, _) = v5::split_v5_hist_frame_payload(
                    p,
                    tag,
                    self.v5_chunk_prev_ts,
                    self.v5_chunk_prev_awake,
                )?;
                if ts.div_euclid(DAY_MS) != self.day || self.last.is_some_and(|s| ts <= s.ts) {
                    return None;
                }
                if self.v5_frame_count as usize >= MAX_FRAMES {
                    self.limited = true;
                    return None;
                }
                let next_proc = self.proc_end.checked_add(proc_len as u64)?;
                if next_proc > proc_limit {
                    return None;
                }
                let ms = ts.rem_euclid(DAY_MS) as u32;
                let c = self.v5_chunks.last_mut()?;
                if c.count >= v5::MAX_CHUNK_FRAMES {
                    return None;
                }
                self.proc_end = next_proc;
                self.v5_chunk_prev_ts = ts;
                self.v5_chunk_prev_awake = awake;
                c.hist_end = end as u32;
                c.proc_end = next_proc;
                let expected_uniform = c.first_ms + u32::from(c.count) * (FRAME_MS as u32);
                if c.custom_ms.is_none() && (ms != expected_uniform || span != FRAME_MS) {
                    let mut list: Vec<u32> = Vec::with_capacity(usize::from(c.count) + 8);
                    list.extend(
                        (0..u32::from(c.count)).map(|k| c.first_ms + k * (FRAME_MS as u32)),
                    );
                    list.push(ms);
                    c.custom_ms = Some(list);
                } else if let Some(existing) = &mut c.custom_ms {
                    existing.push(ms);
                }
                c.count += 1;
                self.push_frame(ts, span, awake);
                self.v5_frame_count += 1;
            }
            _ => return None,
        }
        Some(())
    }

    /// Reads the checkpoints in the day's `.idx` that agree with `.hist`
    /// (`main_len` bytes long), returning how many of its bytes they take,
    /// or 0 after resetting the index when one is damaged.
    pub(in crate::history) fn load_v5_checkpoints(&mut self, path: &Path, main_len: u64) -> usize {
        let Some(bytes) = File::open(path.with_extension("idx"))
            .ok()
            .and_then(|mut f| read_bounded(&mut f).ok())
        else {
            return 0;
        };
        if !bytes.starts_with(v5::V5_IDX_MAGIC) {
            return 0;
        }
        let mut slice = &bytes[5..];
        let mut valid_idx_bytes = 5usize;
        let mut bad = false;
        let mut inner_dict_chunks = Vec::new();
        // Chunks rebuilt from `.idx` descriptors carry no attestation status;
        // `verify_checkpointed_chunks` checks the ones added below against
        // their trailing signature packets in `.hist`.
        let first_new = self.v5_chunks.len();
        while let Some((tag, p, total)) = v5::next_v5_packet(slice) {
            let Some((header, body)) = p.split_first_chunk::<8>() else {
                break;
            };
            let base = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
            let end = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
            if !matches!(tag, 1 | 2) || base != self.valid || end <= base || end as u64 > main_len {
                break;
            }
            let decompressed;
            let records: &[u8] = if tag == 2 {
                let Some(buf) = lz::deflate_decompress_bounded(body, v5::MAX_IDX_BLOCK_BYTES)
                else {
                    bad = true;
                    break;
                };
                decompressed = buf;
                &decompressed
            } else {
                body
            };
            if self.scan_v5_records(records, u64::MAX, Some(end), &mut inner_dict_chunks)
                != records.len()
                || self.valid != end
            {
                bad = true;
                break;
            }
            slice = &slice[total..];
            valid_idx_bytes += total;
        }
        // A chunk that starts before the records listed ahead of its
        // descriptor must start with a frame packet in `.hist`.
        if !bad && !inner_dict_chunks.is_empty() {
            let starts_with_frame = |f: &mut File, offset: u32| {
                let mut head = [0u8; 1];
                f.seek(SeekFrom::Start(u64::from(offset))).is_ok()
                    && f.read_exact(&mut head).is_ok()
                    && matches!(
                        head[0] >> 4,
                        v5::V5_KEYFRAME | v5::V5_DELTA_FRAME | v5::V5_STD_DELTA
                    )
            };
            bad = !File::open(path).is_ok_and(|mut f| {
                inner_dict_chunks
                    .iter()
                    .all(|&offset| starts_with_frame(&mut f, offset))
            });
        }
        if bad {
            *self = Self {
                day: self.day,
                version: self.version,
                valid: 5,
                ..Default::default()
            };
            return 0;
        }
        self.verify_checkpointed_chunks(path, first_new);
        valid_idx_bytes
    }

    /// Verifies the trailing signature packets of the chunks rebuilt from `.idx`
    /// checkpoints against their `.hist` bodies. A checkpoint descriptor stores
    /// only offsets, so without this a chunk edited in place would read as
    /// `Legacy` (never flagged) whenever a valid `.idx` exists. The chain link
    /// is checked against the previous signed chunk's signature hash.
    fn verify_checkpointed_chunks(&mut self, path: &Path, first_new: usize) {
        if first_new >= self.v5_chunks.len() {
            return;
        }
        let Ok(mut f) = File::open(path) else {
            return;
        };
        // The link expected by the first chunk verified here: the signature
        // hash of the last signed chunk before it, or zeros if none.
        let mut prev = self.v5_chunks[..first_new]
            .iter()
            .rev()
            .find_map(|c| c.sig_hash)
            .unwrap_or(signing::ZERO_PREV);
        let mut buf = Vec::new();
        for i in first_new..self.v5_chunks.len() {
            let (start, hist_end) = (
                self.v5_chunks[i].hist_offset as usize,
                self.v5_chunks[i].hist_end as usize,
            );
            // Bound the scan by the next chunk's start, or by the `.hist`
            // prefix the checkpoints cover for the last chunk.
            let end = if i + 1 < self.v5_chunks.len() {
                self.v5_chunks[i + 1].hist_offset as usize
            } else {
                self.valid
            };
            if end <= start || end <= hist_end {
                continue;
            }
            buf.resize(end - start, 0);
            if f.seek(SeekFrom::Start(start as u64)).is_err() || f.read_exact(&mut buf).is_err() {
                continue;
            }
            // Packets after the chunk's own packets may be `sys_roll`, `post`
            // and trailing dictionaries; the signature packet follows them.
            let mut pos = hist_end - start;
            let mut attestation = signing::ChunkAttestation::Legacy;
            let mut sig_hash = None;
            while let Some((tag, p, total)) = v5::next_v5_packet(&buf[pos..]) {
                if tag == signing::V5_CHUNK_SIGNATURE {
                    attestation = signing::verify_chunk(&buf[..pos], p, Some(&prev));
                    sig_hash = signing::signature_link(p);
                    break;
                }
                // A new chunk (or a frame of a degraded chunk) starts here
                // without a signature packet: this chunk has none.
                if matches!(
                    tag,
                    v5::V5_SEALED_CHUNK | v5::V5_KEYFRAME | v5::V5_DELTA_FRAME | v5::V5_STD_DELTA
                ) {
                    break;
                }
                pos += total;
            }
            if let Some(h) = sig_hash {
                prev = h;
            }
            let chunk = &mut self.v5_chunks[i];
            chunk.attestation = attestation;
            chunk.sig_hash = sig_hash;
        }
    }
}
