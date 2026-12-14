//! Pure-Rust causal LZ77 + static Huffman frame codec and bounded block compressor.
//!
//! Each `ARGH\x05` / `ARGT\x01` live chunk appends 5-second frames to a causal
//! sliding window (`CausalLzEncoder`) where every frame only references strictly
//! earlier committed bytes (`0..base`) and picks the smallest of:
//! - `0`: empty / unchanged frame (`1` byte `0x00`),
//! - `1`: verbatim raw frame (`head = (raw_len << 2) | 1`),
//! - `2`: causal LZ77 (`MIN_MATCH = 3`) with raw literal runs,
//! - `3`: causal LZ77 (`MIN_MATCH = 3`) with table-free 4-tier static canonical
//!   Huffman literal coding (`0x00` = 3 bits, `0x01..=0x10` = 7 bits,
//!   `0x11..=0x50` / `0xd1..=0xff` = 8 bits, `0x51..=0xd0` = 9 bits).
//!
//! Sealed chunks, dictionaries, `.idx`, `.roll` and `v6` minute blocks are raw Deflate
//! (`miniz_oxide`), inflated with a bound on the output.

use super::quant::{get_uvar, put_uvar, uvar_len};

/// Most uncompressed bytes a reader decodes from one chunk, so that a damaged length
/// cannot make it allocate without bound.
pub(super) const MAX_CHUNK_RAW_BYTES: usize = 8 * 1024 * 1024;
/// Most raw bytes (system and process frames together) the writer puts into one open
/// chunk, leaving `3 MiB` for the columnar framing so sealed planes stay well within
/// `MAX_CHUNK_RAW_BYTES`.
pub(super) const WRITER_CHUNK_RAW_BUDGET: usize = 5 * 1024 * 1024;
/// Most `.tail` bytes read, and most bytes its frames unpack to.
pub(super) const MAX_TAIL_FILE_BYTES: usize = 2 * MAX_CHUNK_RAW_BYTES;
pub(super) const MAX_TAIL_UNPACK_BYTES: usize = 2 * MAX_CHUNK_RAW_BYTES;

const HASH_BITS: usize = 13;
const HASH_SIZE: usize = 1 << HASH_BITS;
const MIN_MATCH: usize = 3;

#[inline]
fn hash3(bytes: &[u8]) -> usize {
    let v = u32::from(bytes[0]) | (u32::from(bytes[1]) << 8) | (u32::from(bytes[2]) << 16);
    ((v.wrapping_mul(0x1e35_a7bd)) >> (32 - HASH_BITS)) as usize
}

/// Bit-level MSB-first writer for table-free static prefix literal coding.
#[derive(Default)]
struct BitWriter {
    buf: Vec<u8>,
    acc: u64,
    bits: u32,
}

impl BitWriter {
    fn clear(&mut self) {
        self.buf.clear();
        self.acc = 0;
        self.bits = 0;
    }

    #[inline]
    fn put_bits(&mut self, code: u32, n: u32) {
        self.acc = (self.acc << n) | u64::from(code);
        self.bits += n;
        while self.bits >= 8 {
            self.bits -= 8;
            self.buf.push((self.acc >> self.bits) as u8);
        }
    }

    #[inline]
    fn put_sym(&mut self, sym: u8) {
        match sym {
            0x00 => self.put_bits(0b000, 3),
            0x01..=0x10 => self.put_bits(0b001_0000 | u32::from(sym - 0x01), 7),
            0x11..=0x50 => self.put_bits(0b01_000000 | u32::from(sym - 0x11), 8),
            0x51..=0xd0 => self.put_bits(0b10_0000000 | u32::from(sym - 0x51), 9),
            0xd1..=0xf0 => self.put_bits(0b110_00000 | u32::from(sym - 0xd1), 8),
            0xf1..=0xff => self.put_bits(0b1110_0000 | u32::from(sym - 0xf1), 8),
        }
    }

    fn finish(&mut self) -> &[u8] {
        if self.bits > 0 {
            let pad = 8 - self.bits;
            self.buf
                .push(((self.acc << pad) | ((1u64 << pad) - 1)) as u8);
            self.acc = 0;
            self.bits = 0;
        }
        &self.buf
    }
}

struct BitReader<'a> {
    src: &'a [u8],
    pos: usize,
    acc: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            acc: 0,
            bits: 0,
        }
    }

    #[inline]
    fn refill(&mut self) {
        while self.bits <= 56 && self.pos < self.src.len() {
            self.acc = (self.acc << 8) | u64::from(self.src[self.pos]);
            self.pos += 1;
            self.bits += 8;
        }
    }

    #[inline]
    fn peek9(&mut self) -> Option<(u32, u32)> {
        self.refill();
        if self.bits >= 9 {
            Some((((self.acc >> (self.bits - 9)) & 0x1ff) as u32, 9))
        } else if self.bits > 0 {
            let shift = 9 - self.bits;
            let padded =
                (((self.acc & ((1u64 << self.bits) - 1)) << shift) | ((1u64 << shift) - 1)) as u32;
            Some((padded, self.bits))
        } else {
            None
        }
    }

    #[inline]
    fn get_sym(&mut self) -> Option<u8> {
        let (p9, avail) = self.peek9()?;
        if (p9 >> 6) == 0b000 {
            if avail < 3 {
                return None;
            }
            self.bits -= 3;
            Some(0x00)
        } else if (p9 >> 6) == 0b001 {
            if avail < 7 {
                return None;
            }
            self.bits -= 7;
            Some(0x01 + (((p9 >> 2) & 0x0f) as u8))
        } else if (p9 >> 7) == 0b01 {
            if avail < 8 {
                return None;
            }
            self.bits -= 8;
            Some(0x11 + (((p9 >> 1) & 0x3f) as u8))
        } else if (p9 >> 7) == 0b10 {
            if avail < 9 {
                return None;
            }
            self.bits -= 9;
            Some(0x51 + ((p9 & 0x7f) as u8))
        } else if (p9 >> 6) == 0b110 {
            if avail < 8 {
                return None;
            }
            self.bits -= 8;
            Some(0xd1 + (((p9 >> 1) & 0x1f) as u8))
        } else if (p9 >> 5) == 0b1110 {
            if avail < 8 {
                return None;
            }
            let u4 = ((p9 >> 1) & 0x0f) as u8;
            if u4 > 14 {
                return None;
            }
            self.bits -= 8;
            Some(0xf1 + u4)
        } else {
            None
        }
    }

    fn is_at_end(&self) -> bool {
        if self.pos != self.src.len() || self.bits >= 8 {
            return false;
        }
        if self.bits == 0 {
            return true;
        }
        let mask = (1u64 << self.bits) - 1;
        (self.acc & mask) == mask
    }
}

pub(super) struct CausalLzEncoder {
    history: Vec<u8>,
    /// The frame as mode 2 (commands with literals) and the commands and literal bits of
    /// mode 3, built together.
    lz_raw_buf: Vec<u8>,
    lz_huff_cmd: Vec<u8>,
    bw: BitWriter,
    table: Option<Box<[u32; HASH_SIZE]>>,
    window_limit: usize,
}

impl Default for CausalLzEncoder {
    fn default() -> Self {
        Self::with_window_log(15)
    }
}

impl CausalLzEncoder {
    pub(super) fn with_window_log(window_log: u32) -> Self {
        let wlog = window_log.clamp(11, 17);
        Self {
            history: Vec::new(),
            lz_raw_buf: Vec::new(),
            lz_huff_cmd: Vec::new(),
            bw: BitWriter::default(),
            table: None,
            window_limit: 1usize << wlog,
        }
    }

    pub(super) fn clear_and_free(&mut self) {
        self.history = Vec::new();
        self.lz_raw_buf = Vec::new();
        self.lz_huff_cmd = Vec::new();
        self.bw.buf = Vec::new();
        self.table = None;
    }

    pub(super) fn reset(&mut self) {
        self.history.clear();
        let keep_cap = (self.window_limit * 2 + 2048).max(6144);
        if self.history.capacity() > keep_cap * 2 {
            self.history.shrink_to(keep_cap);
        }
        self.lz_raw_buf.clear();
        if self.lz_raw_buf.capacity() > 8 * 1024 {
            self.lz_raw_buf.shrink_to(1024);
        }
        self.lz_huff_cmd.clear();
        if self.lz_huff_cmd.capacity() > 8 * 1024 {
            self.lz_huff_cmd.shrink_to(1024);
        }
        self.bw.clear();
        if let Some(tbl) = self.table.as_mut() {
            tbl.fill(u32::MAX);
        }
    }

    pub(super) fn encode_frame(&mut self, frame_raw: &[u8], out: &mut Vec<u8>) {
        if frame_raw.is_empty() {
            out.push(0);
            return;
        }
        let table = self
            .table
            .get_or_insert_with(|| Box::new([u32::MAX; HASH_SIZE]));
        if self.history.len() > self.window_limit * 2 {
            let shift = self.history.len() - self.window_limit;
            self.history.copy_within(shift.., 0);
            self.history.truncate(self.window_limit);
            let shift_u32 = shift as u32;
            for slot in table.iter_mut() {
                if *slot != u32::MAX {
                    *slot = slot.checked_sub(shift_u32).unwrap_or(u32::MAX);
                }
            }
        }
        let base = self.history.len();
        let need = base + frame_raw.len();
        if self.history.capacity() < need {
            let target_cap = (need + self.window_limit).max(self.window_limit * 2 + 1024);
            self.history.reserve_exact(target_cap - base);
        }
        self.history.extend_from_slice(frame_raw);
        let end = self.history.len();
        let buf = self.history.as_slice();
        let max_dist = self.window_limit;

        self.lz_raw_buf.clear();
        self.lz_huff_cmd.clear();
        self.bw.clear();

        let mut anchor = base;
        let mut ip = base;

        while ip + MIN_MATCH <= end {
            let h = hash3(&buf[ip..]);
            let cand = table[h] as usize;
            table[h] = ip as u32;

            if cand < ip && ip - cand <= max_dist && buf[cand..cand + 3] == buf[ip..ip + 3] {
                let mut mlen = 3;
                while ip + mlen < end && buf[cand + mlen] == buf[ip + mlen] {
                    mlen += 1;
                }
                let dist = ip - cand;
                if mlen >= 4 || dist < 128 {
                    let match_extra = mlen - MIN_MATCH;
                    put_literal_run(
                        &mut self.lz_raw_buf,
                        &mut self.lz_huff_cmd,
                        &mut self.bw,
                        &buf[anchor..ip],
                        match_extra,
                    );
                    put_uvar(&mut self.lz_raw_buf, dist as u64);
                    put_uvar(&mut self.lz_huff_cmd, dist as u64);
                    if match_extra >= 15 {
                        put_uvar(&mut self.lz_raw_buf, (match_extra - 15) as u64);
                        put_uvar(&mut self.lz_huff_cmd, (match_extra - 15) as u64);
                    }

                    let step_index = mlen.min(16);
                    for k in 1..step_index {
                        if ip + k + MIN_MATCH <= end {
                            table[hash3(&buf[ip + k..])] = (ip + k) as u32;
                        }
                    }
                    ip += mlen;
                    anchor = ip;
                    continue;
                }
            }
            ip += 1;
        }

        if anchor < end {
            put_literal_run(
                &mut self.lz_raw_buf,
                &mut self.lz_huff_cmd,
                &mut self.bw,
                &buf[anchor..end],
                0,
            );
        }
        let huff_bytes = self.bw.finish();
        let cmd_len = self.lz_huff_cmd.len() as u64;
        let mode3_len = uvar_len(cmd_len) + self.lz_huff_cmd.len() + huff_bytes.len();
        let mode2_len = self.lz_raw_buf.len();
        let mode1_len = frame_raw.len();

        let raw_len_u64 = frame_raw.len() as u64;
        if mode3_len < mode2_len && mode3_len < mode1_len {
            put_uvar(out, (raw_len_u64 << 2) | 3);
            put_uvar(out, cmd_len);
            out.extend_from_slice(&self.lz_huff_cmd);
            out.extend_from_slice(huff_bytes);
        } else if mode2_len < mode1_len {
            put_uvar(out, (raw_len_u64 << 2) | 2);
            out.extend_from_slice(&self.lz_raw_buf);
        } else {
            put_uvar(out, (raw_len_u64 << 2) | 1);
            out.extend_from_slice(frame_raw);
        }
        for b in [
            &mut self.lz_raw_buf,
            &mut self.lz_huff_cmd,
            &mut self.bw.buf,
        ] {
            if b.capacity() > 16 * 1024 {
                b.clear();
                b.shrink_to(2048);
            }
        }
    }
}

/// Appends a sequence's head and the literals before its match (or the frame's end) to
/// the commands of mode 2, which carry the literals, and of mode 3, whose literals go to
/// the Huffman bits instead.
#[inline]
fn put_literal_run(
    raw: &mut Vec<u8>,
    cmd: &mut Vec<u8>,
    bits: &mut BitWriter,
    lits: &[u8],
    match_extra: usize,
) {
    let head = ((lits.len().min(15) as u8) << 4) | (match_extra.min(15) as u8);
    raw.push(head);
    cmd.push(head);
    if lits.len() >= 15 {
        put_uvar(raw, (lits.len() - 15) as u64);
        put_uvar(cmd, (lits.len() - 15) as u64);
    }
    raw.extend_from_slice(lits);
    for &b in lits {
        bits.put_sym(b);
    }
}

/// Decodes the frames of `CausalLzEncoder` in order. `Default` keeps the largest window
/// (`2^17`), which reads frames encoded with any smaller one.
#[derive(Default)]
pub(super) struct CausalLzDecoder {
    history: Vec<u8>,
    window_limit: usize,
}

impl CausalLzDecoder {
    pub(super) fn with_window_log(window_log: u32) -> Self {
        let wlog = window_log.clamp(11, 17);
        Self {
            history: Vec::new(),
            window_limit: 1usize << wlog,
        }
    }

    #[inline]
    pub(super) fn heap_cost(&self) -> usize {
        self.history.capacity()
    }

    pub(super) fn reset(&mut self) {
        self.history.clear();
        if self.history.capacity() > 16 * 1024 {
            self.history.shrink_to(4096);
        }
    }

    pub(super) fn decode_frame<'a>(&'a mut self, mut compressed: &[u8]) -> Option<&'a [u8]> {
        let head = get_uvar(&mut compressed)?;
        if head == 0 {
            return compressed.is_empty().then_some(&[]);
        }
        let mode = (head & 3) as u8;
        let raw_len = usize::try_from(head >> 2).ok()?;
        if raw_len == 0 || raw_len > MAX_CHUNK_RAW_BYTES {
            return None;
        }
        // Keep the window at `window_limit` bytes, so `history` never holds a whole chunk,
        // and give back what an oversized keyframe made it allocate.
        let limit = if self.window_limit == 0 {
            1usize << 17
        } else {
            self.window_limit
        };
        if self.history.len() > limit * 2 {
            let shift = self.history.len() - limit;
            self.history.copy_within(shift.., 0);
            self.history.truncate(limit);
        }
        let base = self.history.len();
        let target = base.checked_add(raw_len)?;
        if target > MAX_CHUNK_RAW_BYTES {
            return None;
        }
        let steady_cap = (target + limit).max(limit * 2 + 2048);
        if self.history.capacity() < target {
            let add = steady_cap - self.history.len();
            if self.history.try_reserve_exact(add).is_err() {
                return None;
            }
        } else if self.history.capacity() > steady_cap * 2 && self.history.capacity() > 16 * 1024 {
            self.history.shrink_to(steady_cap);
        }

        match mode {
            1 => {
                if compressed.len() != raw_len {
                    return None;
                }
                self.history.extend_from_slice(compressed);
                Some(&self.history[base..target])
            }
            2 => {
                let ok = decode_lz_sequences(&mut self.history, target, compressed, None);
                if ok.is_none() {
                    self.history.truncate(base);
                    return None;
                }
                Some(&self.history[base..target])
            }
            3 => {
                let cmd_len = usize::try_from(get_uvar(&mut compressed)?).ok()?;
                let (cmd_slice, huff_slice) = compressed.split_at_checked(cmd_len)?;
                let mut br = BitReader::new(huff_slice);
                let ok = decode_lz_sequences(&mut self.history, target, cmd_slice, Some(&mut br));
                if ok.is_none() || !br.is_at_end() {
                    self.history.truncate(base);
                    return None;
                }
                Some(&self.history[base..target])
            }
            _ => None,
        }
    }
}

fn decode_lz_sequences(
    history: &mut Vec<u8>,
    target: usize,
    mut cmd: &[u8],
    mut huff: Option<&mut BitReader<'_>>,
) -> Option<()> {
    while history.len() < target {
        let (&head, rest) = cmd.split_first()?;
        cmd = rest;
        let mut lit_len = usize::from(head >> 4);
        let mut match_extra = usize::from(head & 0x0f);
        if lit_len == 15 {
            lit_len = lit_len.checked_add(usize::try_from(get_uvar(&mut cmd)?).ok()?)?;
        }
        if history.len().checked_add(lit_len)? > target {
            return None;
        }
        if let Some(br) = huff.as_mut() {
            for _ in 0..lit_len {
                history.push(br.get_sym()?);
            }
        } else {
            let (lits, rest2) = cmd.split_at_checked(lit_len)?;
            cmd = rest2;
            history.extend_from_slice(lits);
        }
        if history.len() == target {
            if match_extra != 0 {
                return None;
            }
            break;
        }
        let dist = usize::try_from(get_uvar(&mut cmd)?).ok()?;
        if dist == 0 || dist > history.len() {
            return None;
        }
        if match_extra == 15 {
            match_extra = match_extra.checked_add(usize::try_from(get_uvar(&mut cmd)?).ok()?)?;
        }
        let mlen = MIN_MATCH.checked_add(match_extra)?;
        if history.len().checked_add(mlen)? > target {
            return None;
        }
        let src_start = history.len() - dist;
        if dist >= mlen {
            history.extend_from_within(src_start..src_start + mlen);
        } else {
            for i in 0..mlen {
                let b = history[src_start + i];
                history.push(b);
            }
        }
    }
    cmd.is_empty().then_some(())
}

/// The `miniz_oxide` compressor flags for a history compression level.
fn deflate_flags_for_level(level: i32) -> u32 {
    use miniz_oxide::deflate::core::create_comp_flags_from_zip_params;
    let deflate_level: u8 = if level >= 15 {
        9
    } else if level <= 3 {
        5
    } else if level >= 9 {
        8
    } else {
        u8::try_from(level).unwrap_or(6)
    };
    create_comp_flags_from_zip_params(deflate_level.into(), 0, 0)
}

/// Appends the raw Deflate of `src` to `out`.
pub(super) fn deflate_compress_into(src: &[u8], level: i32, out: &mut Vec<u8>) {
    let appended = deflate_compress_to_sink(src, level, |piece| {
        out.extend_from_slice(piece);
        Ok(())
    });
    appended.expect("a Vec takes every piece");
}

/// The same bytes as `deflate_compress_into`, handed to `sink` block by block from the
/// compressor's own output buffer instead of being collected in a `Vec`. Returns how
/// many bytes went to `sink`, or the first error it returned (it is not called again).
pub(super) fn deflate_compress_to_sink(
    src: &[u8],
    level: i32,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> std::io::Result<u64> {
    use miniz_oxide::deflate::core::{
        CompressorOxide, TDEFLFlush, TDEFLStatus, compress_to_output,
    };

    let mut compressor = CompressorOxide::new(deflate_flags_for_level(level));
    let mut written = 0u64;
    let mut failed = None;
    let (status, _) =
        compress_to_output(
            &mut compressor,
            src,
            TDEFLFlush::Finish,
            |piece| match sink(piece) {
                Ok(()) => {
                    written += piece.len() as u64;
                    true
                }
                Err(e) => {
                    failed = Some(e);
                    false
                }
            },
        );
    if let Some(e) = failed {
        return Err(e);
    }
    match status {
        TDEFLStatus::Done => Ok(written),
        _ => unreachable!("miniz_oxide deflate failed"),
    }
}

/// Raw Deflate of input that arrives in pieces, appended to `out` as the compressor emits
/// it. The bytes are those of `deflate_compress_into` on the pieces put together, so the
/// input never has to be held whole.
pub(super) struct DeflateFeed<'a> {
    compressor: miniz_oxide::deflate::core::CompressorOxide,
    out: &'a mut Vec<u8>,
}

impl<'a> DeflateFeed<'a> {
    pub(super) fn new(level: i32, out: &'a mut Vec<u8>) -> Self {
        Self {
            compressor: miniz_oxide::deflate::core::CompressorOxide::new(deflate_flags_for_level(
                level,
            )),
            out,
        }
    }

    pub(super) fn feed(&mut self, src: &[u8]) {
        self.run(src, miniz_oxide::deflate::core::TDEFLFlush::None);
    }

    pub(super) fn finish(mut self) {
        self.run(&[], miniz_oxide::deflate::core::TDEFLFlush::Finish);
    }

    fn run(&mut self, src: &[u8], flush: miniz_oxide::deflate::core::TDEFLFlush) {
        use miniz_oxide::deflate::core::{TDEFLFlush, TDEFLStatus, compress_to_output};
        let out = &mut *self.out;
        // Pieces are whole Deflate blocks, so few: growing by each keeps `out` exact.
        let (status, used) = compress_to_output(&mut self.compressor, src, flush, |piece| {
            out.reserve_exact(piece.len());
            out.extend_from_slice(piece);
            true
        });
        match status {
            TDEFLStatus::Done if flush == TDEFLFlush::Finish => {}
            TDEFLStatus::Okay if flush == TDEFLFlush::None && used == src.len() => {}
            _ => unreachable!("miniz_oxide deflate failed"),
        }
    }
}

pub(super) fn deflate_compress_vec(src: &[u8], level: i32) -> Vec<u8> {
    let mut out = Vec::new();
    deflate_compress_into(src, level, &mut out);
    out
}

/// Inflates the raw Deflate `src` into `ret` (cleared first), reusing its buffer. `false`
/// (and `ret` empty) if the stream is damaged, inflates to more than `max_out` bytes or has
/// bytes after its end.
pub(super) fn deflate_decompress_into_bounded(
    mut src: &[u8],
    max_out: usize,
    ret: &mut Vec<u8>,
) -> bool {
    use miniz_oxide::inflate::TINFLStatus;
    use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

    ret.clear();
    if src.is_empty() {
        return false;
    }
    let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
    let init_len = src
        .len()
        .saturating_mul(2)
        .clamp(64, 16 * 1024)
        .min(max_out);
    if ret.capacity() < init_len && ret.try_reserve_exact(init_len - ret.len()).is_err() {
        return false;
    }
    ret.resize(init_len, 0);
    let mut decomp = DecompressorOxide::new();
    let mut out_pos = 0usize;
    loop {
        let (status, in_consumed, out_consumed) = decompress(&mut decomp, src, ret, out_pos, flags);
        out_pos += out_consumed;
        match status {
            TINFLStatus::Done => {
                if in_consumed != src.len() {
                    ret.clear();
                    return false;
                }
                ret.truncate(out_pos);
                return true;
            }
            TINFLStatus::HasMoreOutput => {
                if in_consumed > src.len() || ret.len() >= max_out {
                    ret.clear();
                    return false;
                }
                src = &src[in_consumed..];
                let next_len = ret.len().saturating_mul(2).max(64).min(max_out);
                let add = next_len - ret.len();
                if ret.capacity() < next_len && ret.try_reserve(add).is_err() {
                    ret.clear();
                    return false;
                }
                ret.resize(next_len, 0);
            }
            _ => {
                ret.clear();
                return false;
            }
        }
    }
}

/// `deflate_decompress_into_bounded` into a new buffer.
pub(super) fn deflate_decompress_bounded(src: &[u8], max_out: usize) -> Option<Vec<u8>> {
    let mut ret = Vec::new();
    deflate_decompress_into_bounded(src, max_out, &mut ret).then_some(ret)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causal_lz_frames_survive_empty_frames_truncation_and_bounded_bulk() {
        let mut enc = CausalLzEncoder::with_window_log(15);
        let mut packets = Vec::new();
        let mut originals = Vec::new();
        for i in 0..80usize {
            let mut raw = Vec::new();
            if i % 9 != 3 {
                let len = if i % 7 == 0 { 320 } else { 48 };
                for j in 0..len {
                    raw.push(if j % 3 == 0 {
                        0
                    } else {
                        ((i % 6) * 5 + (j % 9)) as u8
                    });
                }
            }
            let mut pkt = Vec::new();
            enc.encode_frame(&raw, &mut pkt);
            if raw.is_empty() {
                assert_eq!(pkt, [0]);
            }
            packets.push(pkt);
            originals.push(raw);
        }

        let mut dec = CausalLzDecoder::default();
        let total_raw_bytes: usize = originals.iter().map(Vec::len).sum();
        let total_comp_bytes: usize = packets.iter().map(Vec::len).sum();
        assert!(
            total_comp_bytes * 2 < total_raw_bytes,
            "expected >2x streaming causal compression on small frames, got {total_comp_bytes} vs {total_raw_bytes}"
        );
        for (i, pkt) in packets.iter().enumerate() {
            let got = dec.decode_frame(pkt).unwrap();
            assert_eq!(got, originals[i].as_slice());
        }

        dec.reset();
        for (i, pkt) in packets[..79].iter().enumerate() {
            let got = dec.decode_frame(pkt).unwrap();
            assert_eq!(got, originals[i].as_slice());
        }
        let last = &packets[79];
        assert!(dec.decode_frame(&last[..last.len() / 2]).is_none());

        let big = vec![42u8; 40_000];
        let z = deflate_compress_vec(&big, 3);
        assert!(deflate_decompress_bounded(&z, 39_999).is_none());
        assert_eq!(deflate_decompress_bounded(&z, 40_000).unwrap(), big);

        // Verify all 256 byte values round-trip through static Huffman + LZ77.
        enc.reset();
        dec.reset();
        let all_bytes: Vec<u8> = (0..=255u8).collect();
        let mut pkt_all = Vec::new();
        enc.encode_frame(&all_bytes, &mut pkt_all);
        assert_eq!(dec.decode_frame(&pkt_all).unwrap(), all_bytes.as_slice());

        // Verify 56-byte non-periodic frames with high zeros compress via static Huffman (`mode 3`).
        enc.reset();
        dec.reset();
        let mut fresh_raw = 0usize;
        let mut fresh_comp = 0usize;
        for f in 0..180usize {
            let mut raw = Vec::with_capacity(56);
            for j in 0..56usize {
                raw.push(if j % 2 == 0 {
                    0
                } else if j % 4 == 1 {
                    ((f + j) % 16) as u8
                } else {
                    (0x80 + ((f * 13 + j * 29) & 0x7f)) as u8
                });
            }
            let mut pkt = Vec::new();
            enc.encode_frame(&raw, &mut pkt);
            fresh_raw += raw.len();
            fresh_comp += pkt.len();
            assert_eq!(dec.decode_frame(&pkt).unwrap(), raw.as_slice());
        }
        assert!(
            fresh_comp < fresh_raw * 85 / 100,
            "static Huffman failed to compress small non-periodic frames: {fresh_comp} vs {fresh_raw}"
        );
    }
}
