//! The `.idx` checkpoint sidecar (`ARGI\x01`): where each chunk of the day starts and the
//! predictor state a reader needs to open it without replaying the day.

use super::*;

/// Compact descriptor for one 15-minute (`1..=MAX_CHUNK_FRAMES`) causal chunk in `Index`.
#[derive(Clone, Debug)]
pub(in crate::history) struct V5ChunkRef {
    /// Byte offset of `V5_KEYFRAME` in `.hist`.
    pub(in crate::history) hist_offset: u32,
    /// Exclusive byte offset of the last frame in this chunk in `.hist`
    /// (may span across interleaved dictionary packets).
    pub(in crate::history) hist_end: u32,
    /// Byte offset of frame 0's `proc_lz` slice in `.proc`.
    pub(in crate::history) proc_offset: u64,
    /// Exclusive byte offset of the last frame's `proc_lz` slice in `.proc`.
    pub(in crate::history) proc_end: u64,
    /// Index of this chunk's first frame in the day (`0..frames_count`).
    pub(in crate::history) first_frame: u32,
    /// Day-relative ms (`0..DAY_MS`) of frame 0.
    pub(in crate::history) first_ms: u32,
    /// Number of strictly monotonic frames in this chunk (`1..=MAX_CHUNK_FRAMES`).
    pub(in crate::history) count: u16,
    /// When `None`, frame `k` is at `first_ms + k * 5000`.
    /// Otherwise holds exact `day_ms` for each of the `count` frames (`O(1)` push during scan).
    pub(in crate::history) custom_ms: Option<Vec<u32>>,
    /// Whether the chunk's trailing signature packet verified against its
    /// body bytes. `Legacy` chunks (older builds, no signature) render
    /// normally; `Untrusted` chunks are flagged on the timeline.
    pub(in crate::history) attestation: super::signing::ChunkAttestation,
    /// The chain link carried by this chunk's signature packet (its stored
    /// body hash), which the next signed chunk's `prev` must match. `None`
    /// when the chunk has no signature packet (or it was malformed). Not
    /// stored in `.idx`.
    pub(in crate::history) sig_hash: Option<[u8; 32]>,
}

impl V5ChunkRef {
    #[inline]
    pub(in crate::history) fn frame_ms(&self, local: usize) -> u32 {
        match &self.custom_ms {
            Some(list) => list[local],
            None => self.first_ms + (local as u32) * (FRAME_MS as u32),
        }
    }

    #[inline]
    pub(in crate::history) fn last_ms(&self) -> u32 {
        self.frame_ms(usize::from(self.count) - 1)
    }

    pub(in crate::history) fn heap_cost(&self) -> usize {
        self.custom_ms.as_ref().map_or(0, |b| b.capacity() * 4)
    }

    pub(in crate::history) fn shrink(&mut self) {
        if let Some(v) = &mut self.custom_ms {
            v.shrink_to_fit();
        }
    }
}

/// The live chunk a checkpoint block is still collecting: its descriptor, whether it
/// continues a chunk an earlier block holds, its `.proc` bytes, its clocks, and the
/// dictionary packets that came after its last frame.
type OpenIdxChunk = (V5ChunkRef, bool, u64, Vec<(i64, i64, i64)>, Vec<u8>);

/// Below this many `.hist` bytes `capture_slice` writes no block on its own: a reader
/// scans so short a file whole.
pub(in crate::history) const V5_LAZY_IDX_BYTES: usize = 128 * 1024;

/// Writes the `.idx` checkpoints of a `.hist` as it grows. Each block covers a range of
/// `.hist` bytes and holds its packets with every chunk of frames replaced by a short
/// descriptor (`V5_IDX_CHUNK`), so a reader can rebuild the index without the frames.
pub(in crate::history) struct V5Checkpoints {
    pub(in crate::history) written: u64,
    pub(super) out: Option<File>,
    /// `.hist` bytes the written blocks cover, and the end of those captured since.
    pub(super) base: usize,
    pub(super) end: usize,
    /// The block being collected.
    pub(super) pending: Vec<u8>,
    pub(super) open_chunk: Option<OpenIdxChunk>,
    /// Clock of the last frame captured, while the next frame may continue its chunk.
    pub(super) cont_stamp: Option<Stamp>,
    pub(in crate::history) path: PathBuf,
}

impl V5Checkpoints {
    pub(in crate::history) fn open_with_verified_prefix(
        path: PathBuf,
        main: &[u8],
        valid_idx_bytes: usize,
        covered_hist: usize,
    ) -> io::Result<Self> {
        let out = if valid_idx_bytes < 5 {
            let _ = maintenance::remove_if_exists(&path);
            None
        } else {
            let mut file = open_writable(&path)?;
            file.set_len(valid_idx_bytes as u64)?;
            file.seek(SeekFrom::End(0))?;
            Some(file)
        };
        let base = if valid_idx_bytes < 5 { 5 } else { covered_hist };
        let mut cp = Self {
            written: 0,
            out,
            base,
            end: base,
            pending: Vec::new(),
            open_chunk: None,
            cont_stamp: None,
            path,
        };
        if base < main.len() {
            cp.capture_slice(&main[base..], false)?;
        }
        Ok(cp)
    }

    pub(in crate::history) fn encode_chunk_descriptor(
        c: &V5ChunkRef,
        is_cont: bool,
        process_bytes_delta: u64,
        clocks: &[(i64, i64, i64)],
    ) -> Vec<u8> {
        let &(ts0, aw0, sp0) = clocks.first().expect("non-empty chunk clocks");
        let &(ts1, aw1, sp1) = clocks.last().expect("non-empty chunk clocks");
        let mut p = Vec::with_capacity(
            48 + if c.custom_ms.is_some() {
                clocks.len() * 4
            } else {
                0
            },
        );
        p.extend_from_slice(&c.hist_offset.to_le_bytes());
        p.extend_from_slice(&c.hist_end.to_le_bytes());
        put_uvar(&mut p, u64::from(c.first_ms));
        put_uvar(&mut p, u64::from(c.count));
        put_uvar(&mut p, process_bytes_delta);
        for (ts, aw, sp) in [(ts0, aw0, sp0), (ts1, aw1, sp1)] {
            p.extend_from_slice(&ts.to_le_bytes());
            p.extend_from_slice(&aw.to_le_bytes());
            put_uvar(&mut p, sp as u64);
        }
        let flags = u8::from(c.custom_ms.is_some()) | (u8::from(is_cont) << 1);
        p.push(flags);
        if c.custom_ms.is_some() {
            let mut prev_ts = ts0;
            let mut prev_aw = aw0;
            for &(ts, aw, sp) in clocks.iter().skip(1) {
                put_svar(&mut p, ts - prev_ts);
                put_svar(&mut p, aw - prev_aw);
                put_uvar(&mut p, (FRAME_MS - sp) as u64);
                prev_ts = ts;
                prev_aw = aw;
            }
        }
        p
    }

    /// Opens a descriptor for the frame packet at `.hist` bytes `at`, as split by
    /// `split_v5_hist_frame_payload`.
    fn open_chunk_at(
        &mut self,
        at: Range<usize>,
        (ts, awake, span, proc_len, _): (i64, i64, i64, usize, &[u8]),
        is_cont: bool,
    ) {
        let ms = ts.rem_euclid(DAY_MS) as u32;
        let chunk = V5ChunkRef {
            hist_offset: at.start as u32,
            hist_end: at.end as u32,
            proc_offset: 0,
            proc_end: proc_len as u64,
            first_frame: 0,
            first_ms: ms,
            count: 1,
            custom_ms: (span != FRAME_MS).then(|| vec![ms]),
            attestation: super::signing::ChunkAttestation::Legacy,
            sig_hash: None,
        };
        let clocks = vec![(ts, awake, span)];
        self.open_chunk = Some((chunk, is_cont, proc_len as u64, clocks, Vec::new()));
        self.cont_stamp = Some(Stamp {
            ts,
            awake,
            span,
            ..Default::default()
        });
    }

    fn flush_open_chunk(&mut self) {
        if let Some((c, is_cont, pbytes, clocks, mut trailing_dicts)) = self.open_chunk.take() {
            let body = Self::encode_chunk_descriptor(&c, is_cont, pbytes, &clocks);
            write_v5_packet(&mut self.pending, V5_IDX_CHUNK, &body);
            if !trailing_dicts.is_empty() {
                self.pending.append(&mut trailing_dicts);
            }
        }
    }

    /// Closes the open descriptor before a new chunk, and the block too once it covers
    /// `256 KiB`, so that blocks end between chunks.
    fn start_chunk(&mut self, auto_flush: bool) -> io::Result<()> {
        self.flush_open_chunk();
        if auto_flush && self.end - self.base >= 256 * 1024 {
            self.commit()?;
        }
        Ok(())
    }

    pub(in crate::history) fn capture_slice(
        &mut self,
        mut slice: &[u8],
        auto_flush: bool,
    ) -> io::Result<()> {
        let mut has_roll = false;

        while !slice.is_empty() {
            let Some((tag, payload, total)) = next_v5_packet(slice) else {
                return Err(invalid());
            };
            let pkt_offset = self.end;
            let pkt_end = self
                .end
                .checked_add(total)
                .filter(|&v| v <= MAX_FILE_BYTES)
                .ok_or_else(invalid)?;

            match tag {
                V5_KEYFRAME => {
                    self.start_chunk(auto_flush)?;
                    let frame = split_v5_hist_frame_payload(payload, V5_KEYFRAME, 0, 0)
                        .ok_or_else(invalid)?;
                    if self.cont_stamp.is_some_and(|prev| frame.0 <= prev.ts) {
                        return Err(invalid());
                    }
                    self.open_chunk_at(pkt_offset..pkt_end, frame, false);
                }
                V5_DELTA_FRAME | V5_STD_DELTA => {
                    if let Some((c, _, pbytes, clocks, trailing_dicts)) = &mut self.open_chunk {
                        let &(prev_ts, prev_awake, _) = clocks.last().unwrap();
                        let (ts, awake, span, proc_len, _) =
                            split_v5_hist_frame_payload(payload, tag, prev_ts, prev_awake)
                                .ok_or_else(invalid)?;
                        if ts <= prev_ts || c.count >= MAX_CHUNK_FRAMES {
                            return Err(invalid());
                        }
                        if !trailing_dicts.is_empty() {
                            self.pending.append(trailing_dicts);
                        }
                        c.hist_end = pkt_end as u32;
                        *pbytes += proc_len as u64;
                        let ms = ts.rem_euclid(DAY_MS) as u32;
                        let expected_uniform = c.first_ms + u32::from(c.count) * (FRAME_MS as u32);
                        if c.custom_ms.is_none() && (ms != expected_uniform || span != FRAME_MS) {
                            let mut list: Vec<u32> = (0..u32::from(c.count))
                                .map(|k| c.first_ms + k * (FRAME_MS as u32))
                                .collect();
                            list.push(ms);
                            c.custom_ms = Some(list);
                        } else if let Some(existing) = &mut c.custom_ms {
                            existing.push(ms);
                        }
                        c.count += 1;
                        clocks.push((ts, awake, span));
                        self.cont_stamp = Some(Stamp {
                            ts,
                            awake,
                            span,
                            ..Default::default()
                        });
                    } else if let Some(prev) = self.cont_stamp {
                        // A delta frame after a packet that closed the descriptor (a channel
                        // or presence packet, a summary, the end of a block) continues the
                        // chunk the last descriptor ended.
                        let frame = split_v5_hist_frame_payload(payload, tag, prev.ts, prev.awake)
                            .ok_or_else(invalid)?;
                        if frame.0 <= prev.ts {
                            return Err(invalid());
                        }
                        self.open_chunk_at(pkt_offset..pkt_end, frame, true);
                    } else {
                        return Err(invalid());
                    }
                }
                V5_SEALED_CHUNK => {
                    self.start_chunk(auto_flush)?;
                    let (clocks, proc_blob_len, _) =
                        parse_v5_sealed_chunk_header(payload).ok_or_else(invalid)?;
                    let &(first_ts, _, _) = clocks.first().ok_or_else(invalid)?;
                    if self.cont_stamp.is_some_and(|prev| first_ts <= prev.ts) {
                        return Err(invalid());
                    }
                    let &(last_ts, last_awake, last_span) = clocks.last().unwrap();
                    let first_ms = first_ts.rem_euclid(DAY_MS) as u32;
                    let is_uniform = clocks.iter().enumerate().all(|(k, &(ts, _, sp))| {
                        sp == FRAME_MS
                            && ts.rem_euclid(DAY_MS) as u32
                                == first_ms + (k as u32) * (FRAME_MS as u32)
                    });
                    let custom_ms = (!is_uniform).then(|| {
                        clocks
                            .iter()
                            .map(|&(ts, _, _)| ts.rem_euclid(DAY_MS) as u32)
                            .collect()
                    });
                    let s1 = Stamp {
                        ts: last_ts,
                        awake: last_awake,
                        span: last_span,
                        ..Default::default()
                    };
                    let c = V5ChunkRef {
                        hist_offset: pkt_offset as u32,
                        hist_end: pkt_end as u32,
                        proc_offset: 0,
                        proc_end: proc_blob_len as u64,
                        first_frame: 0,
                        first_ms,
                        count: clocks.len() as u16,
                        custom_ms,
                        attestation: super::signing::ChunkAttestation::Legacy,
                        sig_hash: None,
                    };
                    let body =
                        Self::encode_chunk_descriptor(&c, false, proc_blob_len as u64, &clocks);
                    write_v5_packet(&mut self.pending, V5_IDX_CHUNK, &body);
                    self.cont_stamp = Some(s1);
                }
                // Dictionary packets are copied byte for byte, so a reader of the block
                // finds the offsets and process bytes a scan of the `.hist` would. Programs
                // and instances that appear between the frames of a live chunk keep the chunk
                // open: they go before its descriptor if another frame follows, after it if
                // none does.
                V5_PROGRAM | V5_INSTANCE => {
                    if let Some((_, _, _, _, trailing_dicts)) = &mut self.open_chunk {
                        trailing_dicts.extend_from_slice(&slice[..total]);
                    } else {
                        self.pending.extend_from_slice(&slice[..total]);
                    }
                }
                // These close the descriptor but not the chunk: a delta frame may follow a
                // summary, so `cont_stamp` stays.
                V5_CHANNEL | V5_PRESENCE | V5_SYS_ROLL => {
                    self.flush_open_chunk();
                    self.pending.extend_from_slice(&slice[..total]);
                    has_roll |= tag == V5_SYS_ROLL;
                }
                _ => {
                    self.flush_open_chunk();
                    self.cont_stamp = None;
                    self.pending.extend_from_slice(&slice[..total]);
                }
            }
            self.end = pkt_end;
            slice = &slice[total..];
        }
        if auto_flush
            && self.end >= V5_LAZY_IDX_BYTES
            && ((has_roll && self.end - self.base >= 64 * 1024)
                || self.end - self.base >= 256 * 1024)
        {
            self.commit()?;
        }
        Ok(())
    }

    pub(in crate::history) fn commit(&mut self) -> io::Result<()> {
        self.flush_open_chunk();
        if self.base == self.end {
            return Ok(());
        }
        let mut tag = 1u8;
        let mut payload = Vec::with_capacity(8 + self.pending.len());
        payload.extend_from_slice(&(self.base as u32).to_le_bytes());
        payload.extend_from_slice(&(self.end as u32).to_le_bytes());
        if self.pending.len() >= 32 && self.pending.len() <= MAX_IDX_BLOCK_BYTES {
            let level = if self.pending.len() < 1024 { 3 } else { 7 };
            let z = deflate_compress_vec(&self.pending, level);
            if z.len() < self.pending.len() {
                tag = 2;
                payload.extend_from_slice(&z);
            }
        }
        if tag == 1 {
            payload.extend_from_slice(&self.pending);
        }
        self.pending.clear();
        // Give back the room a large block needed.
        if self.pending.capacity() > 32 * 1024 {
            self.pending.shrink_to(4096);
        }
        let mut pkt = Vec::with_capacity(payload.len() + 10);
        write_v5_packet(&mut pkt, tag, &payload);
        if self.out.is_none() {
            let mut file = open_writable(&self.path)?;
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(V5_IDX_MAGIC)?;
            self.written += V5_IDX_MAGIC.len() as u64;
            self.out = Some(file);
        }
        let file = self.out.as_mut().unwrap();
        file.write_all(&pkt)?;
        self.written += pkt.len() as u64;
        self.base = self.end;
        Ok(())
    }
}

pub(in crate::history) enum DecodedIdxStamps {
    Uniform(Stamp, Stamp),
    Detailed(Vec<Stamp>),
}

pub(in crate::history) fn decode_v5_idx_chunk(
    mut p: &[u8],
    day: i64,
    boot: i64,
    first_frame: u32,
) -> Option<(V5ChunkRef, bool, u64, DecodedIdxStamps)> {
    let (hdr, rest) = p.split_at_checked(8)?;
    p = rest;
    let hist_offset = u32::from_le_bytes(hdr[0..4].try_into().ok()?);
    let hist_end = u32::from_le_bytes(hdr[4..8].try_into().ok()?);
    if hist_end <= hist_offset {
        return None;
    }
    let first_ms = u32::try_from(get_uvar(&mut p)?).ok()?;
    let count = u16::try_from(get_uvar(&mut p)?).ok()?;
    let pbytes = get_uvar(&mut p)?;
    if count == 0 || count > MAX_CHUNK_FRAMES || i64::from(first_ms) >= DAY_MS {
        return None;
    }
    let read_stamp = |raw: &mut &[u8]| -> Option<Stamp> {
        let (b, r) = raw.split_at_checked(16)?;
        *raw = r;
        let ts = i64::from_le_bytes(b[0..8].try_into().ok()?);
        let awake = i64::from_le_bytes(b[8..16].try_into().ok()?);
        let span = i64::try_from(get_uvar(raw)?).ok()?;
        if ts.div_euclid(DAY_MS) != day || !(1..=FRAME_MS).contains(&span) {
            return None;
        }
        Some(Stamp {
            ts,
            awake,
            span,
            boot,
            stop: 0,
        })
    };
    let s0 = read_stamp(&mut p)?;
    let s1 = read_stamp(&mut p)?;
    if s0.ts.rem_euclid(DAY_MS) as u32 != first_ms || s1.ts < s0.ts {
        return None;
    }
    let (&flags, rest) = p.split_first()?;
    p = rest;
    if flags & !3 != 0 {
        return None;
    }
    let is_cont = flags & 2 != 0;
    let (custom_ms, stamps) = if flags & 1 == 0 {
        let last_uniform = first_ms.checked_add(u32::from(count - 1) * (FRAME_MS as u32))?;
        if s0.span != FRAME_MS
            || s1.span != FRAME_MS
            || i64::from(last_uniform) >= DAY_MS
            || s1.ts.rem_euclid(DAY_MS) as u32 != last_uniform
        {
            return None;
        }
        (None, DecodedIdxStamps::Uniform(s0, s1))
    } else {
        let cap = usize::from(count);
        let mut list = Vec::with_capacity(cap);
        let mut detailed = Vec::with_capacity(cap);
        list.push(first_ms);
        detailed.push(s0);
        let mut prev_ts = s0.ts;
        let mut prev_aw = s0.awake;
        for _ in 1..count {
            let dt = get_svar(&mut p)?;
            let daw = get_svar(&mut p)?;
            let sp_rem = i64::try_from(get_uvar(&mut p)?).ok()?;
            let sp = FRAME_MS.checked_sub(sp_rem)?;
            if dt <= 0 || !(1..=FRAME_MS).contains(&sp) {
                return None;
            }
            let ts = prev_ts.checked_add(dt)?;
            let aw = prev_aw.checked_add(daw)?;
            if ts.div_euclid(DAY_MS) != day {
                return None;
            }
            list.push(ts.rem_euclid(DAY_MS) as u32);
            detailed.push(Stamp {
                ts,
                awake: aw,
                span: sp,
                boot,
                stop: 0,
            });
            prev_ts = ts;
            prev_aw = aw;
        }
        let last = detailed.last()?;
        if last.ts != s1.ts || last.awake != s1.awake || last.span != s1.span {
            return None;
        }
        (Some(list), DecodedIdxStamps::Detailed(detailed))
    };
    if !p.is_empty() {
        return None;
    }
    Some((
        V5ChunkRef {
            hist_offset,
            hist_end,
            proc_offset: 0,
            proc_end: pbytes,
            first_frame,
            first_ms,
            count,
            custom_ms,
            attestation: super::signing::ChunkAttestation::Legacy,
            sig_hash: None,
        },
        is_cont,
        pbytes,
        stamps,
    ))
}
