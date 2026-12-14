//! Process frames of a sealed chunk: packed into columnar planes, compressed into the
//! `.proc` blob and checked.

use super::*;

/// Buffers for `step_roster`, reused from frame to frame.
#[derive(Clone, Default)]
pub(super) struct RosterScratch {
    keep_mask: Vec<u8>,
    added: Vec<u32>,
    next: Vec<u32>,
}

/// Applies one frame's roster record to `cur_roster` and returns the bytes it
/// took. Instance ids must be below `max_ids`.
pub(super) fn step_roster<'a>(
    raw: &mut &'a [u8],
    roster_same: bool,
    cur_roster: &mut Vec<u32>,
    scratch: &mut RosterScratch,
    max_ids: usize,
) -> Option<&'a [u8]> {
    if roster_same {
        return (!cur_roster.is_empty()).then_some(&[] as &[u8]);
    }
    let start = *raw;
    let RosterScratch {
        keep_mask,
        added,
        next: new_roster,
    } = scratch;
    new_roster.clear();
    if !cur_roster.is_empty() {
        let old_len = cur_roster.len();
        get_bitmask(raw, old_len, keep_mask)?;
        let added_count = usize::try_from(get_uvar(raw)?).ok()?;
        if added_count > MAX_FRAME_ROWS {
            return None;
        }
        added.clear();
        read_roster_ids(raw, added_count, max_ids, added)?;
        let mut kept_iter = cur_roster
            .iter()
            .enumerate()
            .filter_map(|(i, &id)| (keep_mask[i / 8] & (1 << (i % 8)) != 0).then_some(id))
            .peekable();
        let mut add_iter = added.iter().copied().peekable();
        while kept_iter.peek().is_some() || add_iter.peek().is_some() {
            let next_id = match (kept_iter.peek().copied(), add_iter.peek().copied()) {
                (Some(a), Some(b)) => {
                    if a == b {
                        return None;
                    } else if a < b {
                        kept_iter.next().unwrap()
                    } else {
                        add_iter.next().unwrap()
                    }
                }
                (Some(_), None) => kept_iter.next().unwrap(),
                (None, Some(_)) => add_iter.next().unwrap(),
                (None, None) => unreachable!(),
            };
            new_roster.push(next_id);
            if new_roster.len() > MAX_FRAME_ROWS {
                return None;
            }
        }
    } else {
        let count = usize::try_from(get_uvar(raw)?).ok()?;
        if count == 0 || count > MAX_FRAME_ROWS {
            return None;
        }
        new_roster.reserve(count);
        read_roster_ids(raw, count, max_ids, new_roster)?;
    }
    if new_roster.is_empty() {
        return None;
    }
    std::mem::swap(cur_roster, new_roster);
    Some(&start[..start.len() - raw.len()])
}

/// Reads `count` ascending instance ids, stored as the first and then each gap less one,
/// onto `out`; `None` if one is not below `max_ids`.
#[inline]
fn read_roster_ids(
    raw: &mut &[u8],
    count: usize,
    max_ids: usize,
    out: &mut Vec<u32>,
) -> Option<()> {
    let mut prev_id = 0u32;
    for k in 0..count {
        let d = u32::try_from(get_uvar(raw)?).ok()?;
        let id = if k == 0 {
            d
        } else {
            prev_id.checked_add(d)?.checked_add(1)?
        };
        if id as usize >= max_ids {
            return None;
        }
        out.push(id);
        prev_id = id;
    }
    Some(())
}

pub(super) fn step_prog_for_mux<'a>(
    raw: &mut &'a [u8],
    prog_total_changed: bool,
    prog_list_changed: bool,
    cur_prog_len: &mut usize,
) -> Option<&'a [u8]> {
    let start = *raw;
    if prog_total_changed {
        let _ = get_svar(raw)?;
    }
    if prog_list_changed {
        let (&phead, rest) = raw.split_first()?;
        *raw = rest;
        if phead & 0x80 != 0 {
            let n = usize::from(phead & 0x7f);
            if n == 0 || n > PROGRAMS_KEPT || n != *cur_prog_len {
                return None;
            }
            let smask = if n > 8 {
                let (b, r) = raw.split_at_checked(2)?;
                *raw = r;
                u16::from_le_bytes([b[0], b[1]])
            } else {
                let (&b, r) = raw.split_first()?;
                *raw = r;
                u16::from(b)
            };
            for slot in 0..n {
                if smask & (1u16 << slot) == 0 {
                    continue;
                }
                let code = get_uvar(raw)?;
                if code & 1 == 1 {
                    let _ = get_uvar(raw)?;
                }
            }
        } else {
            let n = usize::from(phead);
            if n > PROGRAMS_KEPT {
                return None;
            }
            *cur_prog_len = n;
            for _ in 0..n {
                let code = get_uvar(raw)?;
                if code & 1 == 1 {
                    let _ = get_uvar(raw)?;
                }
            }
        }
    }
    Some(&start[..start.len() - raw.len()])
}

/// A varint field in a sealed record takes one tag byte in its own plane: a one-byte
/// varint is the tag itself, a two-byte one below `2^14` is tagged `127 + high byte` with
/// its low 7 bits in the low plane, and any other is tagged `255` with its bytes in the
/// extra plane. Counts the low and extra bytes of `tok`.
#[inline]
fn count_uvar_2p(tok: &[u8], low_len: &mut usize, extra_len: &mut usize) {
    if tok.len() == 1 && tok[0] < 128 {
    } else if tok.len() == 2 && (tok[0] & 0x80 != 0) && (1..=127).contains(&tok[1]) {
        *low_len += 1;
    } else {
        *extra_len += tok.len();
    }
}

/// Writes `tok` as `count_uvar_2p` counts it.
#[inline]
fn write_uvar_2p_into(
    tok: &[u8],
    out: &mut [u8],
    tag_pos: &mut usize,
    low_pos: &mut usize,
    extra_pos: &mut usize,
) {
    if tok.len() == 1 && tok[0] < 128 {
        out[*tag_pos] = tok[0];
        *tag_pos += 1;
    } else if tok.len() == 2 && (tok[0] & 0x80 != 0) && (1..=127).contains(&tok[1]) {
        out[*tag_pos] = 127 + tok[1];
        *tag_pos += 1;
        out[*low_pos] = tok[0] & 0x7f;
        *low_pos += 1;
    } else {
        out[*tag_pos] = 255;
        *tag_pos += 1;
        put_bytes(out, extra_pos, tok);
    }
}

#[inline]
fn put_bytes(out: &mut [u8], pos: &mut usize, bytes: &[u8]) {
    out[*pos..*pos + bytes.len()].copy_from_slice(bytes);
    *pos += bytes.len();
}

#[inline]
fn take_byte(raw: &mut &[u8]) -> Option<u8> {
    let (&b, rest) = raw.split_first()?;
    *raw = rest;
    Some(b)
}

/// Where `walk_proc_frame` hands the parts of a process frame. Packing walks the frames
/// twice with the same code: `PlaneLens` measures every plane, `PlaneWriter` then fills
/// them in.
trait PlaneSink {
    fn flags_and_programs(&mut self, pflags: u8, prog: &[u8]);
    fn roster_and_mask(&mut self, roster: &[u8], rmask: &[u8]);
    /// Starts the changed row of instance `id`.
    fn row(&mut self, id: u32) -> Option<()>;
    /// A byte of the row's group `g`: field mask (`0`), disk mode (`5`), counts head (`6`)
    /// or GPU mask (`8`).
    fn byte(&mut self, g: usize, b: u8);
    /// A varint of the row's field group `g` (`1..=4`, `7`).
    fn field(&mut self, g: usize, tok: &[u8]);
    fn disk(&mut self, tok: &[u8]);
    fn gpu_byte(&mut self, b: u8);
    fn gpu(&mut self, tok: &[u8]);
    fn counts_extra(&mut self, tok: &[u8]);
    fn shares(&mut self, bytes: &[u8]);
}

/// What walking a chunk's process frames carries from frame to frame.
#[derive(Default)]
struct FrameWalk {
    prog_len: usize,
    roster: Vec<u32>,
    scratch: RosterScratch,
    row_mask: Vec<u8>,
}

/// Hands one row-major process frame to `sink` part by part; `None` if it does not parse.
#[inline]
fn walk_proc_frame(mut r: &[u8], walk: &mut FrameWalk, sink: &mut impl PlaneSink) -> Option<()> {
    let pflags = take_byte(&mut r)?;
    if pflags & 0x80 != 0 {
        return None;
    }
    let prog = step_prog_for_mux(
        &mut r,
        pflags & 1 != 0,
        pflags & 64 != 0,
        &mut walk.prog_len,
    )?;
    sink.flags_and_programs(pflags, prog);
    if pflags & 4 == 0 {
        walk.roster.clear();
        return r.is_empty().then_some(());
    }
    let roster = step_roster(
        &mut r,
        pflags & 2 != 0,
        &mut walk.roster,
        &mut walk.scratch,
        usize::MAX,
    )?;
    let rmask = slice_one_bitmask(&mut r, walk.roster.len(), &mut walk.row_mask)?;
    sink.roster_and_mask(roster, rmask);

    for (i, &id) in walk.roster.iter().enumerate() {
        if walk.row_mask[i / 8] & (1 << (i % 8)) == 0 {
            continue;
        }
        sink.row(id)?;
        let fmask = take_byte(&mut r)?;
        sink.byte(0, fmask);
        if fmask & 1 != 0 {
            sink.field(1, slice_one_uvar(&mut r)?);
        }
        if fmask & 2 != 0 {
            sink.field(2, slice_one_uvar(&mut r)?);
        }
        if fmask & 16 != 0 {
            let dmode = take_byte(&mut r)?;
            sink.byte(5, dmode);
            if (dmode & 3) == 3 {
                sink.disk(slice_one_uvar(&mut r)?);
            }
            if ((dmode >> 2) & 3) == 3 {
                sink.disk(slice_one_uvar(&mut r)?);
            }
        }
        if fmask & 4 != 0 {
            sink.field(3, slice_one_uvar(&mut r)?);
        }
        if fmask & 8 != 0 {
            sink.field(4, slice_one_uvar(&mut r)?);
        }
        if fmask & 32 != 0 {
            let chead = take_byte(&mut r)?;
            sink.byte(6, chead);
            if chead == 253 || chead == 255 {
                sink.counts_extra(slice_one_uvar(&mut r)?);
                sink.counts_extra(slice_one_uvar(&mut r)?);
            }
        }
        if fmask & 64 != 0 {
            sink.field(7, slice_one_uvar(&mut r)?);
        }
        if fmask & 128 != 0 {
            let gmask = take_byte(&mut r)?;
            sink.byte(8, gmask);
            if gmask & 1 != 0 {
                sink.gpu(slice_one_uvar(&mut r)?);
            }
            if gmask & 2 != 0 {
                let gtag = take_byte(&mut r)?;
                sink.gpu_byte(gtag);
                if gtag == 2 {
                    sink.gpu(slice_one_uvar(&mut r)?);
                }
            }
            if gmask & 4 != 0 {
                let shead = take_byte(&mut r)?;
                sink.shares(&[shead]);
                let slen = usize::from(shead >> 1);
                for _ in 0..if shead & 1 != 0 { slen * 2 } else { slen } {
                    sink.shares(slice_one_uvar(&mut r)?);
                }
            }
        }
    }
    r.is_empty().then_some(())
}

/// First pass: the length of every plane, and how many bytes each instance has in each
/// group plane (`by_p`, instances numbered in order of first change).
#[derive(Default)]
struct PlaneLens {
    order: FastMap<u32, u16>,
    by_p: Vec<[u16; 9]>,
    cur: usize,
    prog: usize,
    roster: usize,
    rmask: usize,
    drw: usize,
    gpu: usize,
    low: usize,
    extra: usize,
    cextra: usize,
    sextra: usize,
}

impl PlaneSink for PlaneLens {
    fn flags_and_programs(&mut self, _pflags: u8, prog: &[u8]) {
        self.prog += prog.len();
    }
    fn roster_and_mask(&mut self, roster: &[u8], rmask: &[u8]) {
        self.roster += roster.len();
        self.rmask += rmask.len();
    }
    fn row(&mut self, id: u32) -> Option<()> {
        self.cur = match self.order.get(&id) {
            Some(&o) => usize::from(o),
            None => {
                let o = u16::try_from(self.by_p.len()).ok()?;
                self.order.insert(id, o);
                if self.by_p.len() == self.by_p.capacity() {
                    self.by_p.reserve_exact(64);
                }
                self.by_p.push([0; 9]);
                usize::from(o)
            }
        };
        Some(())
    }
    fn byte(&mut self, g: usize, _b: u8) {
        self.by_p[self.cur][g] += 1;
    }
    fn field(&mut self, g: usize, tok: &[u8]) {
        self.by_p[self.cur][g] += 1;
        count_uvar_2p(tok, &mut self.low, &mut self.extra);
    }
    fn disk(&mut self, tok: &[u8]) {
        self.drw += 1;
        count_uvar_2p(tok, &mut self.low, &mut self.extra);
    }
    fn gpu_byte(&mut self, _b: u8) {
        self.gpu += 1;
    }
    fn gpu(&mut self, tok: &[u8]) {
        self.gpu += 1;
        count_uvar_2p(tok, &mut self.low, &mut self.extra);
    }
    fn counts_extra(&mut self, tok: &[u8]) {
        self.cextra += tok.len();
    }
    fn shares(&mut self, bytes: &[u8]) {
        self.sextra += bytes.len();
    }
}

/// Second pass: the next write position in every plane of the record.
struct PlaneWriter<'a> {
    out: &'a mut [u8],
    order: &'a FastMap<u32, u16>,
    by_p: Vec<[u32; 9]>,
    cur: usize,
    pflags: usize,
    prog: usize,
    roster: usize,
    rmask: usize,
    drw: usize,
    gpu: usize,
    low: usize,
    extra: usize,
    cextra: usize,
    sextra: usize,
}

impl PlaneSink for PlaneWriter<'_> {
    fn flags_and_programs(&mut self, pflags: u8, prog: &[u8]) {
        self.out[self.pflags] = pflags;
        self.pflags += 1;
        put_bytes(self.out, &mut self.prog, prog);
    }
    fn roster_and_mask(&mut self, roster: &[u8], rmask: &[u8]) {
        put_bytes(self.out, &mut self.roster, roster);
        put_bytes(self.out, &mut self.rmask, rmask);
    }
    fn row(&mut self, id: u32) -> Option<()> {
        self.cur = usize::from(*self.order.get(&id)?);
        Some(())
    }
    fn byte(&mut self, g: usize, b: u8) {
        let pos = &mut self.by_p[self.cur][g];
        self.out[*pos as usize] = b;
        *pos += 1;
    }
    fn field(&mut self, g: usize, tok: &[u8]) {
        let mut pos = self.by_p[self.cur][g] as usize;
        write_uvar_2p_into(tok, self.out, &mut pos, &mut self.low, &mut self.extra);
        self.by_p[self.cur][g] = pos as u32;
    }
    fn disk(&mut self, tok: &[u8]) {
        write_uvar_2p_into(tok, self.out, &mut self.drw, &mut self.low, &mut self.extra);
    }
    fn gpu_byte(&mut self, b: u8) {
        self.out[self.gpu] = b;
        self.gpu += 1;
    }
    fn gpu(&mut self, tok: &[u8]) {
        write_uvar_2p_into(tok, self.out, &mut self.gpu, &mut self.low, &mut self.extra);
    }
    fn counts_extra(&mut self, tok: &[u8]) {
        put_bytes(self.out, &mut self.cextra, tok);
    }
    fn shares(&mut self, bytes: &[u8]) {
        put_bytes(self.out, &mut self.sextra, bytes);
    }
}

/// Packs the `m` row-major process frames `for_each_frame` hands over into the columnar
/// record of a sealed chunk, or `None` when they do not parse or do not fit. It goes over
/// the frames twice: first to measure every plane, then to scatter the fields into one
/// buffer of the exact size, so no plane needs a buffer of its own.
fn pack_proc_frames_single_alloc(
    m: usize,
    mut for_each_frame: impl FnMut(&mut dyn FnMut(&[u8]) -> Option<()>) -> Option<()>,
) -> Option<Vec<u8>> {
    if m == 0 || m > usize::from(MAX_CHUNK_FRAMES) {
        return None;
    }
    let mut walk = FrameWalk::default();
    let mut lens = PlaneLens::default();
    let mut seen_frames = 0usize;
    for_each_frame(&mut |r: &[u8]| {
        seen_frames += 1;
        walk_proc_frame(r, &mut walk, &mut lens)
    })?;
    if seen_frames != m {
        return None;
    }

    // Marker, frame flags, then each plane after its length, except that the group planes
    // (each instance's run in turn) follow the number of instances and the share plane
    // takes the rest.
    let num_p = lens.by_p.len();
    let total_by_p: usize = lens.by_p.iter().flatten().map(|&n| usize::from(n)).sum();
    let sized = [
        lens.prog,
        lens.roster,
        lens.rmask,
        lens.drw,
        lens.gpu,
        lens.low,
        lens.extra,
        lens.cextra,
    ];
    let exact_len = 1
        + m
        + sized.iter().map(|&n| uvar_len(n as u64) + n).sum::<usize>()
        + uvar_len(num_p as u64)
        + total_by_p
        + lens.sextra;
    if exact_len > lz::MAX_CHUNK_RAW_BYTES {
        return None;
    }
    let mut out = vec![0u8; exact_len];
    out[0] = SEALED_COL_MARKER;
    let mut at = 1 + m;
    let mut plane = |head: usize, len: usize| {
        write_uvar_into(&mut out, &mut at, head);
        at += len;
        at - len
    };
    let prog = plane(lens.prog, lens.prog);
    let roster = plane(lens.roster, lens.roster);
    let rmask = plane(lens.rmask, lens.rmask);
    let mut running = plane(num_p, total_by_p) as u32;
    let drw = plane(lens.drw, lens.drw);
    let gpu = plane(lens.gpu, lens.gpu);
    let low = plane(lens.low, lens.low);
    let extra = plane(lens.extra, lens.extra);
    let cextra = plane(lens.cextra, lens.cextra);
    debug_assert_eq!(at + lens.sextra, exact_len);

    let PlaneLens { order, by_p, .. } = lens;
    let mut write_pos = vec![[0u32; 9]; num_p];
    for g in 0..9 {
        for p in 0..num_p {
            write_pos[p][g] = running;
            running += u32::from(by_p[p][g]);
        }
    }
    drop(by_p);

    let mut writer = PlaneWriter {
        out: &mut out,
        order: &order,
        by_p: write_pos,
        cur: 0,
        pflags: 1,
        prog,
        roster,
        rmask,
        drw,
        gpu,
        low,
        extra,
        cextra,
        sextra: at,
    };
    walk.prog_len = 0;
    walk.roster.clear();
    for_each_frame(&mut |r: &[u8]| walk_proc_frame(r, &mut walk, &mut writer))?;
    Some(out)
}

#[inline]
fn write_uvar_into(out: &mut [u8], pos: &mut usize, mut v: usize) {
    while v >= 128 {
        out[*pos] = (v as u8) | 0x80;
        *pos += 1;
        v >>= 7;
    }
    out[*pos] = v as u8;
    *pos += 1;
}

/// What `pack_v5_lz_chunk_arenas` makes of a chunk: the system frames one after another,
/// where each ends in that arena, the packed process frames and the time it took.
pub(in crate::history) type PackedLzChunkArenas = (Vec<u8>, Vec<u32>, Vec<u8>, u64);

/// Decodes the writer's `m` combined frames (`[uvar(sys_len), sys_raw, proc_raw]`, each
/// compressed with the causal LZ coder) and packs their process frames as a sealed chunk
/// stores them, with the decoder's window kept small. The arenas are freed once that
/// succeeds; on `None` they are left for `visit_v5_lz_chunk_frames`.
pub(in crate::history) fn pack_v5_lz_chunk_arenas(
    m: usize,
    sys_raw_hint: usize,
    lz_arena: &mut Vec<u8>,
    lz_offs: &mut Vec<u32>,
) -> Option<PackedLzChunkArenas> {
    let t0 = DiagClock::start();
    if m == 0 || lz_offs.len() != m + 1 {
        return None;
    }
    let mut sys_arena = Vec::with_capacity(sys_raw_hint);
    let mut sys_offs = Vec::with_capacity(m + 1);
    sys_offs.push(0);
    let mut pass = 0u8;
    let mut dec = CausalLzDecoder::with_window_log(11);

    let packed_opt = pack_proc_frames_single_alloc(m, |visit| {
        dec.reset();
        let collect_sys = pass == 0;
        pass += 1;
        each_lz_chunk_frame(m, lz_arena, lz_offs, &mut dec, |s_raw, p_raw| {
            if collect_sys {
                sys_arena.extend_from_slice(s_raw);
                sys_offs.push(sys_arena.len() as u32);
            }
            visit(p_raw)
        })
    });
    drop(dec);

    let packed_proc = match packed_opt {
        Some(packed) => packed,
        None => {
            // Not columnar: the frames one after another, `[0, (uvar(len), raw)...]`.
            sys_arena.clear();
            sys_offs.truncate(1);
            let mut concat = vec![0];
            let ok = visit_v5_lz_chunk_frames(m, lz_arena, lz_offs, |_, s_raw, p_raw| {
                sys_arena.extend_from_slice(s_raw);
                sys_offs.push(sys_arena.len() as u32);
                put_uvar(&mut concat, p_raw.len() as u64);
                concat.extend_from_slice(p_raw);
            });
            if !ok {
                return None;
            }
            concat
        }
    };
    *lz_arena = Vec::new();
    *lz_offs = Vec::new();
    Some((sys_arena, sys_offs, packed_proc, t0.ns()))
}

/// Decodes the writer's `m` combined frames one by one, for a chunk written as live frames
/// rather than sealed. `false`: a frame does not decode.
pub(in crate::history) fn visit_v5_lz_chunk_frames(
    m: usize,
    lz_arena: &[u8],
    lz_offs: &[u32],
    mut on_frame: impl FnMut(usize, &[u8], &[u8]),
) -> bool {
    let mut k = 0;
    lz_offs.len() == m + 1
        && each_lz_chunk_frame(
            m,
            lz_arena,
            lz_offs,
            &mut CausalLzDecoder::with_window_log(11),
            |s_raw, p_raw| {
                on_frame(k, s_raw, p_raw);
                k += 1;
                Some(())
            },
        )
        .is_some()
}

/// Decodes the writer's `m` combined frames with `dec` and hands each one's system and
/// process parts to `on_frame`; `None` if a frame does not decode or `on_frame` says so.
fn each_lz_chunk_frame(
    m: usize,
    lz_arena: &[u8],
    lz_offs: &[u32],
    dec: &mut CausalLzDecoder,
    mut on_frame: impl FnMut(&[u8], &[u8]) -> Option<()>,
) -> Option<()> {
    for k in 0..m {
        let a = *lz_offs.get(k)? as usize;
        let b = *lz_offs.get(k + 1)? as usize;
        let mut comb = dec.decode_frame(lz_arena.get(a..b)?)?;
        let slen = usize::try_from(get_uvar(&mut comb)?).ok()?;
        let (s_raw, p_raw) = comb.split_at_checked(slen)?;
        on_frame(s_raw, p_raw)?;
    }
    Some(())
}

/// The process frames of a sealed chunk as its `.proc` blob stores them before Deflate:
/// columnar, or one after another when they cannot be.
pub(super) fn pack_v5_sealed_proc<S: AsRef<[u8]>>(proc_frames: &[S]) -> Vec<u8> {
    let packed = pack_proc_frames_single_alloc(proc_frames.len(), |visit| {
        proc_frames.iter().try_for_each(|f| visit(f.as_ref()))
    })
    .unwrap_or_else(|| {
        let total_raw: usize = proc_frames.iter().map(|f| f.as_ref().len() + 3).sum();
        let mut concat = Vec::with_capacity(1 + total_raw);
        concat.push(0);
        put_len_prefixed(&mut concat, proc_frames);
        concat
    });
    #[cfg(debug_assertions)]
    {
        let mut blob = Vec::new();
        let _ = stream_v5_sealed_proc_blob(&packed, 1, |piece| {
            blob.extend_from_slice(piece);
            Ok(())
        });
        let mut expected = Vec::new();
        put_len_prefixed(&mut expected, proc_frames);
        let got = unpack_v5_sealed_proc_concat(&blob, proc_frames.len());
        debug_assert_eq!(got, Some(expected), "sealed process frames round-trip");
    }
    packed
}

/// Compresses process frames packed for a sealed chunk into the `.proc` blob, Deflate
/// closed by a CRC-32C, and hands it to `sink` piece by piece, so the sealing worker
/// writes it to `.proc` without collecting it. Returns its length, or the first error
/// `sink` returned.
pub(in crate::history) fn stream_v5_sealed_proc_blob(
    packed: &[u8],
    level: i32,
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<u64> {
    let mut crc = Crc32c::new();
    let body = deflate_compress_to_sink(packed, level, |piece| {
        crc.update(piece);
        sink(piece)
    })?;
    sink(&crc.finish().to_le_bytes())?;
    Ok(body + 4)
}

/// The Deflate stream of a sealed process blob, if its checksum matches.
pub(in crate::history) fn verify_v5_sealed_proc_blob(slice: &[u8]) -> Option<&[u8]> {
    if slice.len() < 5 {
        return None;
    }
    let (body, tail) = slice.split_at(slice.len() - 4);
    let expected = u32::from_le_bytes(tail.try_into().ok()?);
    (crc32c(body) == expected).then_some(body)
}
