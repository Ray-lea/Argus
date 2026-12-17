//! System frames of a sealed chunk, packed by channel before Deflate and unpacked again.

use super::*;

pub(super) const SEALED_COL_MARKER: u8 = 0xA5;

#[inline]
pub(super) fn slice_one_uvar<'a>(raw: &mut &'a [u8]) -> Option<&'a [u8]> {
    let start = *raw;
    let _ = get_uvar(raw)?;
    Some(&start[..start.len() - raw.len()])
}

#[inline]
pub(super) fn slice_one_sys_tok<'a>(raw: &mut &'a [u8]) -> Option<&'a [u8]> {
    let start = *raw;
    let code = get_uvar(raw)?;
    if code == 3 {
        let (_, r) = raw.split_at_checked(8)?;
        *raw = r;
    }
    Some(&start[..start.len() - raw.len()])
}

#[inline]
pub(super) fn slice_one_bitmask<'a>(
    raw: &mut &'a [u8],
    n_bits: usize,
    scratch: &mut Vec<u8>,
) -> Option<&'a [u8]> {
    let start = *raw;
    get_bitmask(raw, n_bits, scratch)?;
    Some(&start[..start.len() - raw.len()])
}

#[inline]
pub(super) fn push_opt_sys_tok_2p(
    opt: Option<&[u8]>,
    tags: &mut Vec<u8>,
    lows: &mut Vec<u8>,
    extras: &mut Vec<u8>,
) {
    match opt {
        None => tags.push(0),
        Some(tok) if tok.len() == 1 && tok[0] < 128 => tags.push(1 + tok[0]),
        Some(tok) if tok.len() == 2 && (tok[0] & 0x80 != 0) && (1..=126).contains(&tok[1]) => {
            tags.push(128 + tok[1]);
            lows.push(tok[0] & 0x7f);
        }
        Some(tok) => {
            tags.push(255);
            extras.extend_from_slice(tok);
        }
    }
}

#[inline]
fn pop_opt_sys_tok_2p(
    tag: u8,
    lows: &mut &[u8],
    extras: &mut &[u8],
    dst: &mut Vec<u8>,
) -> Option<bool> {
    match tag {
        0 => Some(false),
        1..=128 => {
            dst.push(tag - 1);
            Some(true)
        }
        129..=254 => {
            let (&lo, r) = lows.split_first()?;
            *lows = r;
            if lo >= 0x80 {
                return None;
            }
            dst.push(lo | 0x80);
            dst.push(tag - 128);
            Some(true)
        }
        255 => {
            let tok = slice_one_sys_tok(extras)?;
            dst.extend_from_slice(tok);
            Some(true)
        }
    }
}

#[inline]
pub(super) fn pop_uvar_2p(
    tag: u8,
    lows: &mut &[u8],
    extras: &mut &[u8],
    dst: &mut Vec<u8>,
) -> Option<()> {
    match tag {
        0..=127 => {
            dst.push(tag);
            Some(())
        }
        128..=254 => {
            let (&lo, r) = lows.split_first()?;
            *lows = r;
            if lo >= 0x80 {
                return None;
            }
            dst.push(lo | 0x80);
            dst.push(tag - 127);
            Some(())
        }
        255 => {
            let tok = slice_one_uvar(extras)?;
            dst.extend_from_slice(tok);
            Some(())
        }
    }
}

/// The system frames of a chunk channel by channel (`SEALED_COL_MARKER` layout), or
/// `None` when a frame does not parse. Each frame is read twice in place, through a
/// cursor that moves over its tokens in channel order: nothing per cell is held.
pub(in crate::history) fn pack_sys_frames_columnar<S: AsRef<[u8]>>(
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
    // Each frame's change mask, one after another from `mask_at[k]`, and its tokens.
    let mut masks = Vec::new();
    let mut mask_at = vec![0usize; m];
    let mut toks: Vec<&[u8]> = Vec::with_capacity(m);

    for (k, sr_ref) in sys_frames.iter().enumerate() {
        let sr = sr_ref.as_ref();
        mask_at[k] = masks.len();
        if sr.is_empty() {
            is_empty[k] = true;
            toks.push(&[]);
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
        masks.extend_from_slice(&mask_scratch);
        toks.push(r);
        for c in 0..n {
            if mask_scratch[c / 8] & (1 << (c % 8)) != 0 {
                slice_one_sys_tok(&mut r)?;
            }
        }
        if !r.is_empty() {
            return None;
        }
    }
    drop(mask_scratch);
    let changed = |k: usize, c: usize| {
        !is_empty[k] && c < n_per_frame[k] && masks[mask_at[k] + c / 8] & (1 << (c % 8)) != 0
    };

    let mut out = Vec::with_capacity(64 + m.div_ceil(8) + 2 * max_n.div_ceil(8) + 2 * m);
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
        if changed(0, c) {
            f0_mask[c / 8] |= 1 << (c % 8);
        }
        if (1..m).any(|k| changed(k, c)) {
            vary_mask[c / 8] |= 1 << (c % 8);
        }
    }
    put_bitmask(&mut out, &f0_mask, max_n);
    put_bitmask(&mut out, &vary_mask, max_n);

    let mut tags = Vec::with_capacity(max_n * m / 2);
    let mut lows = Vec::with_capacity(max_n * m / 4);
    let mut extras = Vec::new();

    // Channels rise, and each frame lists its changed channels in rising order: the
    // next token at a frame's cursor is the one of the channel being written.
    for c in 0..max_n {
        if f0_mask[c / 8] & (1 << (c % 8)) != 0 {
            let tok = slice_one_sys_tok(&mut toks[0])?;
            push_opt_sys_tok_2p(Some(tok), &mut tags, &mut lows, &mut extras);
        }
    }
    for c in 0..max_n {
        if vary_mask[c / 8] & (1 << (c % 8)) == 0 {
            continue;
        }
        for k in 1..m {
            if !is_empty[k] && c < n_per_frame[k] {
                let tok = if changed(k, c) {
                    Some(slice_one_sys_tok(&mut toks[k])?)
                } else {
                    None
                };
                push_opt_sys_tok_2p(tok, &mut tags, &mut lows, &mut extras);
            }
        }
    }
    drop(toks);
    drop(masks);

    put_uvar(&mut out, tags.len() as u64);
    put_uvar(&mut out, lows.len() as u64);
    out.reserve_exact(tags.len() + lows.len() + extras.len());
    out.extend_from_slice(&tags);
    out.extend_from_slice(&lows);
    out.extend_from_slice(&extras);
    (out.len() <= lz::MAX_CHUNK_RAW_BYTES).then_some(out)
}

/// Appends the frames one after another, each after its length: the row-major layout
/// of a sealed chunk's blocks (behind a `0`), and what unpacking them gives back.
pub(super) fn put_len_prefixed<S: AsRef<[u8]>>(out: &mut Vec<u8>, frames: &[S]) {
    for f in frames {
        put_uvar(out, f.as_ref().len() as u64);
        out.extend_from_slice(f.as_ref());
    }
}

/// `SealedSysScratch::n_per_frame` of a frame without a system record.
const SYS_FRAME_EMPTY: u32 = u32::MAX;

/// Buffers for reading the system block of sealed chunks, kept across the
/// chunks of one query. The column layout is transposed back to frames
/// through one token arena instead of a vector per cell: a 15-minute chunk
/// has some ten thousand cells.
#[derive(Clone, Default)]
pub(in crate::history) struct SealedSysScratch {
    pub(super) decomp: Vec<u8>,
    /// Channels of each frame, or `SYS_FRAME_EMPTY`.
    n_per_frame: Vec<u32>,
    /// Per cell `c * m + k`: `start << 8 | len` of its token in `arena`, or
    /// `0` when channel `c` is unchanged in frame `k`.
    cells: Vec<u32>,
    arena: Vec<u8>,
    /// Frame being gathered: its change mask and its tokens in channel order.
    pub(super) mask: Vec<u8>,
    pub(super) toks: Vec<u8>,
}

/// Inflates a sealed chunk's system block into `s`. `Some(Some(offset))`:
/// a row-major block whose frames start at `offset` in `s.decomp`;
/// `Some(None)`: the column layout, parsed into `s.n_per_frame` and `s.cells`.
pub(super) fn load_sealed_sys(
    deflate_bytes: &[u8],
    m: usize,
    s: &mut SealedSysScratch,
) -> Option<Option<usize>> {
    if m == 0 || m > usize::from(MAX_CHUNK_FRAMES) {
        return None;
    }
    if !lz::deflate_decompress_into_bounded(deflate_bytes, lz::MAX_CHUNK_RAW_BYTES, &mut s.decomp) {
        return None;
    }
    let SealedSysScratch {
        decomp,
        n_per_frame,
        cells,
        arena,
        ..
    } = s;
    if decomp.first().copied() != Some(SEALED_COL_MARKER) {
        return Some(Some(usize::from(
            decomp.first().copied() == Some(0) && m > 1,
        )));
    }
    let mut raw = &decomp[1..];
    let max_n = usize::try_from(get_uvar(&mut raw)?).ok()?;
    if max_n > MAX_CHANNELS {
        return None;
    }
    let mut empty_mask = Vec::new();
    get_bitmask(&mut raw, m, &mut empty_mask)?;
    let (&uniform_b, rest) = raw.split_first()?;
    raw = rest;
    if uniform_b > 1 {
        return None;
    }
    n_per_frame.clear();
    for k in 0..m {
        n_per_frame.push(if empty_mask[k / 8] & (1 << (k % 8)) != 0 {
            SYS_FRAME_EMPTY
        } else if uniform_b == 1 {
            max_n as u32
        } else {
            let n = usize::try_from(get_uvar(&mut raw)?).ok()?;
            if n > max_n {
                return None;
            }
            n as u32
        });
    }
    let mut f0_mask = Vec::new();
    let mut vary_mask = Vec::new();
    get_bitmask(&mut raw, max_n, &mut f0_mask)?;
    get_bitmask(&mut raw, max_n, &mut vary_mask)?;

    let tags_len = usize::try_from(get_uvar(&mut raw)?).ok()?;
    let lows_len = usize::try_from(get_uvar(&mut raw)?).ok()?;
    let (mut tags, rest) = raw.split_at_checked(tags_len)?;
    let (mut lows, mut extras) = rest.split_at_checked(lows_len)?;

    cells.clear();
    cells.resize(max_n * m, 0);
    arena.clear();
    // Tokens are at most 18 bytes and the arena holds no more than the
    // inflated block (`MAX_CHUNK_RAW_BYTES`, under 2^24), so both fit.
    let mut pop_cell = |tag: u8, lows: &mut &[u8], extras: &mut &[u8]| -> Option<u32> {
        let start = arena.len();
        if !pop_opt_sys_tok_2p(tag, lows, extras, arena)? {
            return Some(0);
        }
        let len = u32::try_from(arena.len() - start)
            .ok()
            .filter(|&l| l < 256)?;
        let start = u32::try_from(start).ok().filter(|&s| s < 1 << 24)?;
        Some(start << 8 | len)
    };
    for c in 0..max_n {
        if f0_mask[c / 8] & (1 << (c % 8)) != 0 {
            if n_per_frame[0] == SYS_FRAME_EMPTY || c >= n_per_frame[0] as usize {
                return None;
            }
            let (&tag, r) = tags.split_first()?;
            tags = r;
            if tag == 0 {
                return None;
            }
            cells[c * m] = pop_cell(tag, &mut lows, &mut extras)?;
        }
    }
    for c in 0..max_n {
        if vary_mask[c / 8] & (1 << (c % 8)) == 0 {
            continue;
        }
        for k in 1..m {
            let n = n_per_frame[k];
            if n != SYS_FRAME_EMPTY && c < n as usize {
                let (&tag, r) = tags.split_first()?;
                tags = r;
                cells[c * m + k] = pop_cell(tag, &mut lows, &mut extras)?;
            }
        }
    }
    if !tags.is_empty() || !lows.is_empty() || !extras.is_empty() {
        return None;
    }
    Some(None)
}

/// Gathers frame `k` of a column-layout block loaded by `load_sealed_sys`
/// into `s.mask` and `s.toks`. Returns its channel count, or `None` for a
/// frame without a system record.
pub(super) fn gather_sealed_sys_frame(
    s: &mut SealedSysScratch,
    m: usize,
    k: usize,
) -> Option<usize> {
    let n = *s.n_per_frame.get(k)?;
    if n == SYS_FRAME_EMPTY {
        return None;
    }
    let n = n as usize;
    s.mask.clear();
    s.mask.resize(n.div_ceil(8), 0);
    s.toks.clear();
    for c in 0..n {
        let cell = s.cells[c * m + k];
        if cell != 0 {
            s.mask[c / 8] |= 1 << (c % 8);
            let start = (cell >> 8) as usize;
            s.toks
                .extend_from_slice(&s.arena[start..start + (cell & 0xff) as usize]);
        }
    }
    Some(n)
}

/// The row-major frames of a sealed system block (`[uvar(len), raw]...`), as
/// the writer had them before packing.
pub(super) fn unpack_v5_sealed_sys_concat(deflate_bytes: &[u8], m: usize) -> Option<Vec<u8>> {
    let mut s = SealedSysScratch::default();
    if let Some(offset) = load_sealed_sys(deflate_bytes, m, &mut s)? {
        s.decomp.drain(..offset);
        return Some(s.decomp);
    }
    let mut concat = Vec::with_capacity(s.decomp.len() + m * 8);
    let mut frame_buf = Vec::new();
    for k in 0..m {
        let Some(n) = gather_sealed_sys_frame(&mut s, m, k) else {
            concat.push(0);
            continue;
        };
        frame_buf.clear();
        put_uvar(&mut frame_buf, n as u64);
        put_bitmask(&mut frame_buf, &s.mask, n);
        frame_buf.extend_from_slice(&s.toks);
        put_uvar(&mut concat, frame_buf.len() as u64);
        concat.extend_from_slice(&frame_buf);
    }
    Some(concat)
}

/// The system frames of a sealed chunk as its payload stores them before Deflate:
/// columnar, or one after another when they cannot be.
pub(in crate::history) fn pack_v5_sealed_sys<S: AsRef<[u8]>>(sys_frames: &[S]) -> Vec<u8> {
    let packed_sys = pack_sys_frames_columnar(sys_frames).unwrap_or_else(|| {
        let total_sys: usize = sys_frames.iter().map(|f| f.as_ref().len() + 2).sum();
        let mut sys_concat = Vec::with_capacity(1 + total_sys);
        sys_concat.push(0);
        put_len_prefixed(&mut sys_concat, sys_frames);
        sys_concat
    });
    #[cfg(debug_assertions)]
    {
        let mut expected = Vec::new();
        put_len_prefixed(&mut expected, sys_frames);
        let got =
            unpack_v5_sealed_sys_concat(&deflate_compress_vec(&packed_sys, 1), sys_frames.len())
                .expect("sealed sys columnar round-trip");
        debug_assert_eq!(got, expected);
    }
    packed_sys
}
