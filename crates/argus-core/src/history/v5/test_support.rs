//! Reference encoders and inspection hooks used only by tests.

use super::*;

/// The sealed process blob `stream_v5_sealed_proc_blob` hands over, collected in one
/// buffer: tests hold the two equal. Returns the time it took.
pub(in crate::history) fn finish_v5_sealed_proc_blob(
    packed: Vec<u8>,
    level: i32,
    out: &mut Vec<u8>,
) -> u64 {
    let t1 = DiagClock::start();
    out.clear();
    lz::deflate_compress_into(&packed, level, out);
    drop(packed);
    let crc = crc32c(out);
    out.extend_from_slice(&crc.to_le_bytes());
    t1.ns()
}

/// The payload of `write_v5_sealed_chunk_packet`, built in a buffer of its own: tests hold
/// the packet built in place equal to it. Returns the times packing and compressing took.
pub(in crate::history) fn encode_v5_sealed_hist_payload<S: AsRef<[u8]>>(
    clocks: &[(i64, i64, i64)],
    proc_blob_len: usize,
    sys_frames: &[S],
    level: i32,
    out: &mut Vec<u8>,
) -> (u64, u64) {
    debug_assert!(!clocks.is_empty() && clocks.len() == sys_frames.len());
    let t0 = DiagClock::start();
    out.clear();
    put_v5_sealed_hist_head(clocks, proc_blob_len, out);
    let packed_sys = pack_v5_sealed_sys(sys_frames);
    let pack_ns = t0.ns();

    let t1 = DiagClock::start();
    lz::deflate_compress_into(&packed_sys, level, out);
    drop(packed_sys);
    let compress_ns = t1.ns();
    (pack_ns, compress_ns)
}

impl ChunkPredictor {
    pub(in crate::history) fn proc_slot_capacity(&self) -> usize {
        self.proc_slots.capacity()
    }
}

impl V5TailIncremental {
    pub(in crate::history) fn shares_index(&self, cached_idx: &Arc<Index>) -> bool {
        Arc::ptr_eq(&self.running_idx, cached_idx)
    }
}

impl V5Checkpoints {
    pub(in crate::history) fn pending_capacity(&self) -> usize {
        self.pending.capacity()
    }

    /// Opens the checkpoints of `main` from what `path` holds: the blocks that still match
    /// the `.hist` are kept, and the rest of it is captured again.
    pub(in crate::history) fn open_incremental(path: PathBuf, main: &[u8]) -> io::Result<Self> {
        let mut file = open_writable(&path)?;
        let existing = read_bounded(&mut file).unwrap_or_default();
        let mut valid_idx_bytes = 0usize;
        let mut covered_hist = 5usize;

        if existing.starts_with(V5_IDX_MAGIC) {
            valid_idx_bytes = 5;
            let mut at = 5usize;
            while let Some((tag, payload, total)) = next_v5_packet(&existing[at..]) {
                if !matches!(tag, 1 | 2) || payload.len() < 8 {
                    break;
                }
                let lo = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
                let hi = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
                if lo != covered_hist || hi <= lo || hi > main.len() {
                    break;
                }
                let decompressed;
                let mut inner: &[u8] = if tag == 2 {
                    let Some(buf) = deflate_decompress_bounded(&payload[8..], MAX_IDX_BLOCK_BYTES)
                    else {
                        break;
                    };
                    decompressed = buf;
                    &decompressed
                } else {
                    &payload[8..]
                };
                let mut ok = true;
                while !inner.is_empty() {
                    let Some((_, _, step)) = next_v5_packet(inner) else {
                        ok = false;
                        break;
                    };
                    inner = &inner[step..];
                }
                if !ok {
                    break;
                }
                covered_hist = hi;
                at += total;
                valid_idx_bytes = at;
            }
        }

        if valid_idx_bytes == 0 {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(V5_IDX_MAGIC)?;
        } else if valid_idx_bytes < existing.len() {
            file.set_len(valid_idx_bytes as u64)?;
        }
        file.seek(SeekFrom::End(0))?;

        let mut cp = Self {
            written: 0,
            out: Some(file),
            base: covered_hist,
            end: covered_hist,
            pending: Vec::new(),
            open_chunk: None,
            cont_stamp: None,
            path,
        };
        if covered_hist < main.len() {
            cp.capture_slice(&main[covered_hist..], false)?;
        }
        Ok(cp)
    }
}

/// The system frame packer as it was before it went without the cell grid; tests hold
/// the two equal.
pub(in crate::history) fn pack_sys_frames_columnar_by_grid<S: AsRef<[u8]>>(
    sys_frames: &[S],
) -> Option<Vec<u8>> {
    let m = sys_frames.len();
    if m == 0 || m > usize::from(MAX_CHUNK_FRAMES) {
        return None;
    }
    let mut is_empty = vec![false; m];
    let mut n_per_frame = vec![0usize; m];
    let mut max_n = 0usize;
    let mut mask_scratch = Vec::new();
    let mut parsed_frame_tokens: Vec<Vec<(usize, &[u8])>> = Vec::with_capacity(m);

    for (k, sr_ref) in sys_frames.iter().enumerate() {
        let sr = sr_ref.as_ref();
        if sr.is_empty() {
            is_empty[k] = true;
            parsed_frame_tokens.push(Vec::new());
            continue;
        }
        let mut r = sr;
        let n = usize::try_from(get_uvar(&mut r)?).ok()?;
        if n > MAX_CHANNELS {
            return None;
        }
        n_per_frame[k] = n;
        max_n = max_n.max(n);
        get_bitmask(&mut r, n, &mut mask_scratch)?;
        let mut list = Vec::new();
        for c in 0..n {
            if mask_scratch[c / 8] & (1 << (c % 8)) != 0 {
                let tok = slice_one_sys_tok(&mut r)?;
                list.push((c, tok));
            }
        }
        if !r.is_empty() {
            return None;
        }
        parsed_frame_tokens.push(list);
    }

    let mut grid: Vec<Option<&[u8]>> = vec![None; max_n * m];
    for (k, list) in parsed_frame_tokens.into_iter().enumerate() {
        for (c, tok) in list {
            grid[c * m + k] = Some(tok);
        }
    }

    let mut out = Vec::with_capacity(64 + max_n * m);
    out.push(SEALED_COL_MARKER);
    put_uvar(&mut out, max_n as u64);

    let mut empty_mask = vec![0u8; m.div_ceil(8)];
    for (k, &emp) in is_empty.iter().enumerate() {
        if emp {
            empty_mask[k / 8] |= 1 << (k % 8);
        }
    }
    put_bitmask(&mut out, &empty_mask, m);

    let uniform_n = is_empty
        .iter()
        .enumerate()
        .all(|(k, &emp)| emp || n_per_frame[k] == max_n);
    out.push(u8::from(uniform_n));
    if !uniform_n {
        for (k, &emp) in is_empty.iter().enumerate() {
            if !emp {
                put_uvar(&mut out, n_per_frame[k] as u64);
            }
        }
    }

    let mut f0_mask = vec![0u8; max_n.div_ceil(8)];
    let mut vary_mask = vec![0u8; max_n.div_ceil(8)];
    for c in 0..max_n {
        if grid[c * m].is_some() {
            f0_mask[c / 8] |= 1 << (c % 8);
        }
        if (1..m).any(|k| grid[c * m + k].is_some()) {
            vary_mask[c / 8] |= 1 << (c % 8);
        }
    }
    put_bitmask(&mut out, &f0_mask, max_n);
    put_bitmask(&mut out, &vary_mask, max_n);

    let mut tags = Vec::with_capacity(max_n * m / 2);
    let mut lows = Vec::with_capacity(max_n * m / 4);
    let mut extras = Vec::new();

    for c in 0..max_n {
        if f0_mask[c / 8] & (1 << (c % 8)) != 0 {
            push_opt_sys_tok_2p(grid[c * m], &mut tags, &mut lows, &mut extras);
        }
    }
    for c in 0..max_n {
        if vary_mask[c / 8] & (1 << (c % 8)) == 0 {
            continue;
        }
        for k in 1..m {
            if !is_empty[k] && c < n_per_frame[k] {
                push_opt_sys_tok_2p(grid[c * m + k], &mut tags, &mut lows, &mut extras);
            }
        }
    }

    put_uvar(&mut out, tags.len() as u64);
    put_uvar(&mut out, lows.len() as u64);
    out.extend_from_slice(&tags);
    out.extend_from_slice(&lows);
    out.extend_from_slice(&extras);
    (out.len() <= lz::MAX_CHUNK_RAW_BYTES).then_some(out)
}
