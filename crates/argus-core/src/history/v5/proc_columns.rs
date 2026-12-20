//! Reading the process blob of a sealed chunk: its planes, and a frame source that steps
//! through them column by column.

use super::*;

/// Buffers for reading the process blobs of sealed chunks, kept across the
/// chunks of one query.
#[derive(Clone, Default)]
pub(in crate::history) struct SealedProcScratch {
    pub(super) decomp: Vec<u8>,
    /// The chunk's row-major frames (`[uvar(len), raw]...`).
    concat: Vec<u8>,
    planes: ProcPlanes,
    /// `ProcColumns` cursors: next field mask of each instance, and next
    /// byte of each instance in each field plane (laid out as
    /// `ProcPlanes::field_pos`).
    fmask_cur: Vec<usize>,
    field_cur: Vec<usize>,
    /// Instance numbers (`split_proc_planes`): by id for ids below
    /// `MAX_INSTANCES` (`u32::MAX`: none yet), in `proc_order` for others.
    order_of: Vec<u32>,
    proc_order: FastMap<u32, usize>,
    /// The ids numbered, in order.
    order_ids: Vec<u32>,
    cur_roster: Vec<u32>,
    roster: RosterScratch,
    row_mask: Vec<u8>,
}

impl SealedProcScratch {
    /// The frame flags and the columns of the record `load_sealed_proc`
    /// found to be columnar.
    pub(super) fn columns(&mut self) -> (&[u8], ProcColumns<'_>) {
        let flags = &self.decomp[self.planes.pflags.clone()];
        let cols = ProcColumns::new(
            &self.decomp,
            &self.planes,
            &mut self.fmask_cur,
            &mut self.field_cur,
        );
        (flags, cols)
    }
}

/// Where the planes of an inflated columnar process record lie, and where
/// each instance's run starts in the planes that are grouped by instance.
#[derive(Clone, Default)]
struct ProcPlanes {
    pflags: Range<usize>,
    prog: Range<usize>,
    roster: Range<usize>,
    rmask: Range<usize>,
    fmasks: Range<usize>,
    /// cpu, mem, io, net, disk mode, counts head, power, GPU mask: one
    /// byte per changed field, in field-mask bit order.
    fields: [Range<usize>; 8],
    drw: Range<usize>,
    gpu: Range<usize>,
    lows: Range<usize>,
    extras: Range<usize>,
    counts: Range<usize>,
    shares: Range<usize>,
    /// Instances with changed rows, numbered in order of first change.
    num_p: usize,
    /// Instance `p`'s field masks: `fmasks[fmask_pos[p]..fmask_pos[p + 1]]`.
    fmask_pos: Vec<usize>,
    /// Instance `p`'s bytes in field plane `f` start at
    /// `field_pos[f * (num_p + 1) + p]` and end where `p + 1`'s start.
    field_pos: Vec<usize>,
    /// The instance number of each changed row, in frame and roster order.
    row_ords: Vec<u32>,
}

/// Reads ranges off an inflated record.
struct PlaneCursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl PlaneCursor<'_> {
    fn take(&mut self, n: usize) -> Option<Range<usize>> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len())?;
        let r = self.pos..end;
        self.pos = end;
        Some(r)
    }
    fn uvar(&mut self) -> Option<u64> {
        let mut rest = self.buf.get(self.pos..)?;
        let v = get_uvar(&mut rest)?;
        self.pos = self.buf.len() - rest.len();
        Some(v)
    }
    fn take_len(&mut self) -> Option<Range<usize>> {
        let n = usize::try_from(self.uvar()?).ok()?;
        self.take(n)
    }
}

/// The row-major frames of a sealed process blob, as the writer had them
/// before packing. Planes that cannot give a frame in full end the frames
/// before it, and bytes left in them leave the last frame unreadable, as
/// reading the columns in place finds them.
pub(super) fn unpack_v5_sealed_proc_concat(blob: &[u8], m: usize) -> Option<Vec<u8>> {
    let mut s = SealedProcScratch::default();
    unpack_sealed_proc_into(blob, m, &mut s)?;
    Some(s.concat)
}

/// How a sealed process blob inflated into `SealedProcScratch::decomp` is laid out.
pub(super) enum SealedProcLayout {
    /// Row-major frames from this offset on.
    RowMajor(usize),
    /// Columnar, with `SealedProcScratch::planes` filled in.
    Columns,
}

/// The process frames of a sealed chunk being visited: row-major frames
/// (`[uvar(len), raw]...`), or the frame flags and the columns. One lives
/// on the stack per chunk visit.
#[allow(clippy::large_enum_variant)]
pub(super) enum SealedProcFrames<'a> {
    RowMajor(&'a [u8]),
    Columns(&'a [u8], ProcColumns<'a>),
}

/// Checks and inflates a sealed process blob of `m` frames into `s.decomp`;
/// for a columnar record, also finds its planes.
pub(super) fn load_sealed_proc(
    blob: &[u8],
    m: usize,
    s: &mut SealedProcScratch,
) -> Option<SealedProcLayout> {
    if m == 0 || m > usize::from(MAX_CHUNK_FRAMES) {
        return None;
    }
    let zb = verify_v5_sealed_proc_blob(blob)?;
    if !lz::deflate_decompress_into_bounded(zb, lz::MAX_CHUNK_RAW_BYTES, &mut s.decomp) {
        return None;
    }
    if s.decomp.first().copied() != Some(SEALED_COL_MARKER) {
        let skip = usize::from(s.decomp.first().copied() == Some(0));
        return Some(SealedProcLayout::RowMajor(skip));
    }
    split_proc_planes(s, m)?;
    Some(SealedProcLayout::Columns)
}

/// Finds the planes of the columnar record in `s.decomp`. Replays the roster
/// and row-mask planes to number the instances and count their changed rows.
fn split_proc_planes(s: &mut SealedProcScratch, m: usize) -> Option<()> {
    let SealedProcScratch {
        decomp,
        planes,
        order_of,
        proc_order,
        order_ids,
        cur_roster,
        roster: roster_scratch,
        row_mask,
        ..
    } = s;
    // Forget the previous chunk's numbers, also after a call that failed.
    for &pid in order_ids.iter() {
        if let Some(o) = order_of.get_mut(pid as usize) {
            *o = u32::MAX;
        }
    }
    order_ids.clear();
    proc_order.clear();
    let decomp = decomp.as_slice();
    let mut c = PlaneCursor {
        buf: decomp,
        pos: 1,
    };
    planes.pflags = c.take(m)?;
    planes.prog = c.take_len()?;
    planes.roster = c.take_len()?;
    planes.rmask = c.take_len()?;
    let num_p = usize::try_from(c.uvar()?).ok()?;
    if num_p > MAX_INSTANCES {
        return None;
    }
    planes.num_p = num_p;

    let mut r_cur = &decomp[planes.roster.clone()];
    let mut m_cur = &decomp[planes.rmask.clone()];
    cur_roster.clear();
    planes.row_ords.clear();
    // Changed rows per instance, then (below) where each instance's run starts.
    let fmask_pos = &mut planes.fmask_pos;
    fmask_pos.clear();
    fmask_pos.resize(num_p + 1, 0);
    for &pflags in &decomp[planes.pflags.clone()] {
        if pflags & 0x80 != 0 {
            return None;
        }
        if pflags & 4 == 0 {
            cur_roster.clear();
            continue;
        }
        step_roster(
            &mut r_cur,
            pflags & 2 != 0,
            cur_roster,
            roster_scratch,
            usize::MAX,
        )?;
        get_bitmask(&mut m_cur, cur_roster.len(), row_mask)?;
        for (idx_in_f, &pid) in cur_roster.iter().enumerate() {
            if row_mask[idx_in_f / 8] & (1 << (idx_in_f % 8)) == 0 {
                continue;
            }
            // Numbered in order of first change.
            let next_o = order_ids.len();
            let p_ord = if (pid as usize) < MAX_INSTANCES {
                let i = pid as usize;
                if i >= order_of.len() {
                    order_of.resize(i + 1, u32::MAX);
                }
                if order_of[i] == u32::MAX {
                    order_of[i] = next_o as u32;
                    order_ids.push(pid);
                }
                order_of[i] as usize
            } else {
                let o = *proc_order.entry(pid).or_insert(next_o);
                if o == next_o {
                    order_ids.push(pid);
                }
                o
            };
            if p_ord >= num_p {
                return None;
            }
            fmask_pos[p_ord + 1] += 1;
            planes.row_ords.push(p_ord as u32);
        }
    }
    if !r_cur.is_empty() || !m_cur.is_empty() || order_ids.len() != num_p {
        return None;
    }
    for p in 0..num_p {
        fmask_pos[p + 1] += fmask_pos[p];
    }

    planes.fmasks = c.take(fmask_pos[num_p])?;
    let fmasks = &decomp[planes.fmasks.clone()];
    let stride = num_p + 1;
    let field_pos = &mut planes.field_pos;
    field_pos.clear();
    field_pos.resize(8 * stride, 0);
    let mut field_len = [0usize; 8];
    for p in 0..num_p {
        let mut cnt = [0usize; 8];
        for &fm in &fmasks[fmask_pos[p]..fmask_pos[p + 1]] {
            for (f, n) in cnt.iter_mut().enumerate() {
                *n += usize::from((fm >> f) & 1);
            }
        }
        for f in 0..8 {
            field_pos[f * stride + p] = field_len[f];
            field_len[f] += cnt[f];
        }
    }
    for f in 0..8 {
        field_pos[f * stride + num_p] = field_len[f];
        planes.fields[f] = c.take(field_len[f])?;
    }
    planes.drw = c.take_len()?;
    planes.gpu = c.take_len()?;
    planes.lows = c.take_len()?;
    planes.extras = c.take_len()?;
    planes.counts = c.take_len()?;
    planes.shares = c.pos..decomp.len();
    Some(())
}

/// `unpack_v5_sealed_proc_concat` into `s.concat`.
fn unpack_sealed_proc_into(blob: &[u8], m: usize, s: &mut SealedProcScratch) -> Option<()> {
    let layout = load_sealed_proc(blob, m, s)?;
    let SealedProcScratch {
        decomp,
        concat,
        planes,
        cur_roster,
        roster: roster_scratch,
        row_mask,
        ..
    } = s;
    concat.clear();
    if let SealedProcLayout::RowMajor(skip) = layout {
        concat.extend_from_slice(&decomp[skip..]);
        return Some(());
    }
    // A plane that runs short, or a token that cannot be read, shows at one frame. The
    // frames rebuilt before it stay, and it and the frames after it get no record: the
    // row-major reader stops at it as `ProcColumns` does in place.
    let _ = rebuild_row_major(
        decomp.as_slice(),
        planes,
        m,
        concat,
        cur_roster,
        roster_scratch,
        row_mask,
    );
    Some(())
}

/// Rebuilds the row-major frames of a columnar record into `concat`. `None` when a frame
/// cannot be rebuilt in full, with `concat` holding the frames before it.
fn rebuild_row_major(
    decomp: &[u8],
    planes: &ProcPlanes,
    m: usize,
    concat: &mut Vec<u8>,
    cur_roster: &mut Vec<u32>,
    roster_scratch: &mut RosterScratch,
    row_mask: &mut Vec<u8>,
) -> Option<()> {
    let num_p = planes.num_p;
    let stride = num_p + 1;
    let fmask_all = &decomp[planes.fmasks.clone()];
    let fmask_pos = planes.fmask_pos.as_slice();
    let field_pos = planes.field_pos.as_slice();
    let plane_slices: [&[u8]; 8] = std::array::from_fn(|f| &decomp[planes.fields[f].clone()]);
    let mut drw_tags = &decomp[planes.drw.clone()];
    let mut gpu_tags = &decomp[planes.gpu.clone()];
    let mut lows = &decomp[planes.lows.clone()];
    let mut extras = &decomp[planes.extras.clone()];
    let mut counts_extra = &decomp[planes.counts.clone()];
    let mut shares_extra = &decomp[planes.shares.clone()];

    // Rebuild the row-major frames (`[uvar(plen), praw]...`).
    let mut p_cur = &decomp[planes.prog.clone()];
    let mut r_cur2 = &decomp[planes.roster.clone()];
    let mut m_cur2 = &decomp[planes.rmask.clone()];
    let mut row_ords = planes.row_ords.as_slice();
    let mut cur_prog_len = 0usize;
    cur_roster.clear();

    let mut fm_cur = fmask_pos[..num_p].to_vec();
    let mut pl_cur = field_pos.to_vec();

    concat.reserve(decomp.len() + m * 4);
    let mut frame_buf = Vec::with_capacity(512);
    let mut last_frame_at = 0;

    for &pflags in &decomp[planes.pflags.clone()] {
        last_frame_at = concat.len();
        frame_buf.clear();
        frame_buf.push(pflags);
        let pslice = step_prog_for_mux(
            &mut p_cur,
            pflags & 1 != 0,
            pflags & 64 != 0,
            &mut cur_prog_len,
        )?;
        frame_buf.extend_from_slice(pslice);

        if pflags & 4 == 0 {
            cur_roster.clear();
            put_uvar(concat, frame_buf.len() as u64);
            concat.extend_from_slice(&frame_buf);
            continue;
        }
        let rslice = step_roster(
            &mut r_cur2,
            pflags & 2 != 0,
            cur_roster,
            roster_scratch,
            usize::MAX,
        )?;
        frame_buf.extend_from_slice(rslice);
        let mslice = slice_one_bitmask(&mut m_cur2, cur_roster.len(), row_mask)?;
        frame_buf.extend_from_slice(mslice);

        for idx_in_f in 0..cur_roster.len() {
            if row_mask[idx_in_f / 8] & (1 << (idx_in_f % 8)) == 0 {
                continue;
            }
            let (&p_ord, rest) = row_ords.split_first()?;
            row_ords = rest;
            let p_ord = p_ord as usize;
            let fi = fm_cur[p_ord];
            if fi >= fmask_pos[p_ord + 1] {
                return None;
            }
            fm_cur[p_ord] = fi + 1;
            let fmask = fmask_all[fi];
            frame_buf.push(fmask);

            let mut pop_p = |f: usize, p: usize| -> Option<u8> {
                let k = f * stride + p;
                let idx = pl_cur[k];
                if idx >= field_pos[k + 1] {
                    return None;
                }
                pl_cur[k] = idx + 1;
                Some(plane_slices[f][idx])
            };

            if fmask & 1 != 0 {
                let tag = pop_p(0, p_ord)?;
                pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
            }
            if fmask & 2 != 0 {
                let tag = pop_p(1, p_ord)?;
                pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
            }
            if fmask & 16 != 0 {
                let dmode = pop_p(4, p_ord)?;
                frame_buf.push(dmode);
                if (dmode & 3) == 3 {
                    let (&tag, r) = drw_tags.split_first()?;
                    drw_tags = r;
                    pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
                }
                if ((dmode >> 2) & 3) == 3 {
                    let (&tag, r) = drw_tags.split_first()?;
                    drw_tags = r;
                    pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
                }
            }
            if fmask & 4 != 0 {
                let tag = pop_p(2, p_ord)?;
                pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
            }
            if fmask & 8 != 0 {
                let tag = pop_p(3, p_ord)?;
                pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
            }
            if fmask & 32 != 0 {
                let chead = pop_p(5, p_ord)?;
                frame_buf.push(chead);
                if chead == 253 || chead == 255 {
                    let t1 = slice_one_uvar(&mut counts_extra)?;
                    let t2 = slice_one_uvar(&mut counts_extra)?;
                    frame_buf.extend_from_slice(t1);
                    frame_buf.extend_from_slice(t2);
                }
            }
            if fmask & 64 != 0 {
                let tag = pop_p(6, p_ord)?;
                pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
            }
            if fmask & 128 != 0 {
                let gmask = pop_p(7, p_ord)?;
                frame_buf.push(gmask);
                if gmask & 1 != 0 {
                    let (&tag, r) = gpu_tags.split_first()?;
                    gpu_tags = r;
                    pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
                }
                if gmask & 2 != 0 {
                    let (&gtag, r) = gpu_tags.split_first()?;
                    gpu_tags = r;
                    frame_buf.push(gtag);
                    if gtag == 2 {
                        let (&tag, r2) = gpu_tags.split_first()?;
                        gpu_tags = r2;
                        pop_uvar_2p(tag, &mut lows, &mut extras, &mut frame_buf)?;
                    }
                }
                if gmask & 4 != 0 {
                    let (&shead, r) = shares_extra.split_first()?;
                    shares_extra = r;
                    frame_buf.push(shead);
                    if shead != 0 {
                        let slen = usize::from(shead >> 1);
                        let n_uv = if shead & 1 != 0 { slen * 2 } else { slen };
                        for _ in 0..n_uv {
                            let tok = slice_one_uvar(&mut shares_extra)?;
                            frame_buf.extend_from_slice(tok);
                        }
                    }
                }
            }
        }
        put_uvar(concat, frame_buf.len() as u64);
        concat.extend_from_slice(&frame_buf);
    }

    if !p_cur.is_empty()
        || !drw_tags.is_empty()
        || !gpu_tags.is_empty()
        || !lows.is_empty()
        || !extras.is_empty()
        || !counts_extra.is_empty()
        || !shares_extra.is_empty()
    {
        // The planes have no frame boundaries: bytes left in them show after the last frame,
        // and `ProcColumns::frame_done` rejects that frame alone. Its record here gets a byte
        // too many, which the row-major reader rejects the same way, so that both readers
        // keep the frames before it.
        concat.truncate(last_frame_at);
        frame_buf.push(0);
        put_uvar(concat, frame_buf.len() as u64);
        concat.extend_from_slice(&frame_buf);
    }
    Some(())
}

/// The value of a field token (`pop_uvar_2p`'s `tag`): the tag itself, a
/// two-byte uvar completed from `lows`, or a uvar from `extras`.
#[inline]
fn tag_code(tag: u8, lows: &mut &[u8], extras: &mut &[u8]) -> Option<u64> {
    match tag {
        0..=127 => Some(u64::from(tag)),
        128..=254 => {
            let (&lo, r) = lows.split_first()?;
            *lows = r;
            if lo >= 0x80 {
                return None;
            }
            Some(u64::from(lo) | (u64::from(tag - 127) << 7))
        }
        255 => get_uvar(extras),
    }
}

/// The columnar process record of a sealed chunk, read frame by frame in
/// place: the tokens `unpack_sealed_proc_into` would put into each row-major
/// frame, taken from their planes in the same order.
pub(super) struct ProcColumns<'a> {
    prog: &'a [u8],
    roster: &'a [u8],
    rmask: &'a [u8],
    fmasks: &'a [u8],
    fields: [&'a [u8]; 8],
    drw: &'a [u8],
    gpu: &'a [u8],
    lows: &'a [u8],
    extras: &'a [u8],
    counts: &'a [u8],
    shares: &'a [u8],
    row_ords: &'a [u32],
    fmask_pos: &'a [usize],
    field_pos: &'a [usize],
    fmask_cur: &'a mut [usize],
    field_cur: &'a mut [usize],
    stride: usize,
    /// The instance whose row is being read.
    cur: usize,
    /// Frames not read to the end yet.
    frames_left: usize,
}

impl<'a> ProcColumns<'a> {
    /// Columns over `decomp`, whose planes `load_sealed_proc` found.
    fn new(
        decomp: &'a [u8],
        planes: &'a ProcPlanes,
        fmask_cur: &'a mut Vec<usize>,
        field_cur: &'a mut Vec<usize>,
    ) -> Self {
        fmask_cur.clear();
        fmask_cur.extend_from_slice(&planes.fmask_pos);
        field_cur.clear();
        field_cur.extend_from_slice(&planes.field_pos);
        fn plane<'a>(decomp: &'a [u8], r: &Range<usize>) -> &'a [u8] {
            &decomp[r.clone()]
        }
        let at = |r: &Range<usize>| plane(decomp, r);
        Self {
            prog: at(&planes.prog),
            roster: at(&planes.roster),
            rmask: at(&planes.rmask),
            fmasks: at(&planes.fmasks),
            fields: std::array::from_fn(|f| at(&planes.fields[f])),
            drw: at(&planes.drw),
            gpu: at(&planes.gpu),
            lows: at(&planes.lows),
            extras: at(&planes.extras),
            counts: at(&planes.counts),
            shares: at(&planes.shares),
            row_ords: &planes.row_ords,
            fmask_pos: &planes.fmask_pos,
            field_pos: &planes.field_pos,
            fmask_cur,
            field_cur,
            stride: planes.num_p + 1,
            cur: 0,
            frames_left: planes.pflags.len(),
        }
    }

    #[inline]
    fn code(&mut self, tag: u8) -> Option<u64> {
        tag_code(tag, &mut self.lows, &mut self.extras)
    }

    #[inline]
    fn next_byte(plane: &mut &[u8]) -> Option<u8> {
        let (&b, rest) = plane.split_first()?;
        *plane = rest;
        Some(b)
    }
}

impl<'a> ProcFrameSource<'a> for ProcColumns<'a> {
    fn programs(&mut self) -> &mut &'a [u8] {
        &mut self.prog
    }
    fn roster(&mut self) -> &mut &'a [u8] {
        &mut self.roster
    }
    fn row_mask(&mut self) -> &mut &'a [u8] {
        &mut self.rmask
    }
    #[inline]
    fn row(&mut self, _id: u32) -> Option<u8> {
        let (&p, rest) = self.row_ords.split_first()?;
        self.row_ords = rest;
        let p = p as usize;
        self.cur = p;
        let i = *self.fmask_cur.get(p)?;
        if i >= self.fmask_pos[p + 1] {
            return None;
        }
        self.fmask_cur[p] = i + 1;
        self.fmasks.get(i).copied()
    }
    #[inline]
    fn field_byte(&mut self, field: usize) -> Option<u8> {
        let k = field * self.stride + self.cur;
        let i = self.field_cur[k];
        if i >= self.field_pos[k + 1] {
            return None;
        }
        self.field_cur[k] = i + 1;
        self.fields[field].get(i).copied()
    }
    #[inline]
    fn field_code(&mut self, field: usize) -> Option<u64> {
        let tag = self.field_byte(field)?;
        self.code(tag)
    }
    fn disk_code(&mut self) -> Option<u64> {
        let tag = Self::next_byte(&mut self.drw)?;
        self.code(tag)
    }
    fn gpu_code(&mut self) -> Option<u64> {
        let tag = Self::next_byte(&mut self.gpu)?;
        self.code(tag)
    }
    fn gpu_byte(&mut self) -> Option<u8> {
        Self::next_byte(&mut self.gpu)
    }
    fn counts(&mut self, prev: (Option<u32>, Option<u32>)) -> Option<(Option<u32>, Option<u32>)> {
        let head = self.field_byte(5)?;
        // The same bytes the row-major frame holds: the head, then for 253
        // and 255 two varints.
        let mut buf = [0u8; 21];
        buf[0] = head;
        let mut len = 1;
        if head == 253 || head == 255 {
            for _ in 0..2 {
                let tok = slice_one_uvar(&mut self.counts)?;
                buf[len..len + tok.len()].copy_from_slice(tok);
                len += tok.len();
            }
        }
        let mut raw = &buf[..len];
        let out = get_counts_delta(&mut raw, prev)?;
        raw.is_empty().then_some(out)
    }
    fn share_head(&mut self) -> Option<u8> {
        Self::next_byte(&mut self.shares)
    }
    fn share_code(&mut self) -> Option<u64> {
        get_uvar(&mut self.shares)
    }
    /// The planes have no frame boundaries: bytes left in them (only a writer bug leaves
    /// any) show after the last frame, which is then rejected, as a row-major frame with
    /// bytes left in its record is. The field planes are used up by construction.
    fn frame_done(&mut self) -> bool {
        self.frames_left = self.frames_left.saturating_sub(1);
        if self.frames_left > 0 {
            return true;
        }
        let planes = [
            self.prog,
            self.roster,
            self.rmask,
            self.drw,
            self.gpu,
            self.lows,
            self.extras,
            self.counts,
            self.shares,
        ];
        planes.iter().all(|p| p.is_empty()) && self.row_ords.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    /// One sealed chunk as `.hist` and `.proc` hold it.
    struct SealedChunk {
        clocks: Vec<(i64, i64, i64)>,
        deflate_sys: Vec<u8>,
    }

    impl SealedChunk {
        /// The chunk's `.hist` packet and `.proc` blob for the process record `packed`.
        fn files(&self, packed: &[u8]) -> (Vec<u8>, Vec<u8>) {
            let mut blob = Vec::new();
            stream_v5_sealed_proc_blob(packed, 6, |piece| {
                blob.extend_from_slice(piece);
                Ok(())
            })
            .unwrap();
            let mut payload = Vec::new();
            put_v5_sealed_hist_head(&self.clocks, blob.len(), &mut payload);
            payload.extend_from_slice(&self.deflate_sys);
            let mut hist = Vec::new();
            write_v5_packet(&mut hist, V5_SEALED_CHUNK, &payload);
            (hist, blob)
        }
    }

    /// The process rows of each frame (instance, CPU and memory), as the table reads them
    /// from the chunk.
    fn rows_per_frame(
        idx: &Index,
        hist: &[u8],
        blob: &[u8],
        m: usize,
    ) -> Vec<Vec<(usize, u64, u64)>> {
        let mut frames = Vec::new();
        visit_v5_chunk_proc_frames(
            hist,
            Some(blob),
            idx,
            &mut ChunkPredictor::default(),
            &mut CausalLzDecoder::default(),
            &mut Vec::new(),
            0..m,
            |_, _, rows| {
                frames.push(
                    rows.iter()
                        .map(|(i, r)| (*i, r.cpu.to_bits(), r.mem))
                        .collect(),
                )
            },
        )
        .unwrap();
        frames
    }

    /// A day recorded in sealed columnar chunks, and the first of them: where its `.hist`
    /// packet and `.proc` blob lie, its column record and the frames it was packed from.
    struct RecordedDay {
        path: std::path::PathBuf,
        idx: Arc<Index>,
        hist: Vec<u8>,
        procs: Vec<u8>,
        /// The chunk's packet: `hist[hist_at..][..hist_len]`.
        hist_at: usize,
        hist_len: usize,
        /// The chunk's blob: `procs[proc_at..][..blob_len]`.
        proc_at: usize,
        blob_len: usize,
        chunk: SealedChunk,
        columns: Vec<u8>,
        /// The frames row-major (`[uvar(len), raw]...`).
        concat: Vec<u8>,
    }

    /// Records two chunks and a half of six processes from the start of `day`.
    fn record_sealed_day(dir: &std::path::Path, day: i64) -> RecordedDay {
        let mut rec = HistoryRecorder::new(dir.to_path_buf());
        for f in 0..(2 * usize::from(MAX_CHUNK_FRAMES) + 30) {
            let procs = (0..6u32)
                .map(|i| {
                    let cpu = ((f as u32 + i) % 7) as f32;
                    proc(400 + i * 4, "Contoso.exe", cpu, u64::from(8 + i) << 20)
                })
                .collect();
            rec.record(&snapshot(day * DAY_MS + f as i64 * FRAME_MS, 10., procs));
        }
        drop(rec);
        let path = crate::history::files::day_path(dir, day);
        let idx = crate::history::index::index(&path).unwrap();
        let hist = std::fs::read(&path).unwrap();
        let procs = std::fs::read(path.with_extension("proc")).unwrap();

        let (chunk, payload, hist_len) = idx
            .v5_chunks
            .iter()
            .find_map(|c| match next_v5_packet(&hist[c.hist_offset as usize..]) {
                Some((V5_SEALED_CHUNK, payload, total)) => Some((c, payload, total)),
                _ => None,
            })
            .expect("the day has a sealed chunk");
        let (hist_at, proc_at) = (chunk.hist_offset as usize, chunk.proc_offset as usize);
        let (clocks, blob_len, deflate_sys) = parse_v5_sealed_chunk_header(payload).unwrap();
        let m = clocks.len();
        let blob = &procs[proc_at..][..blob_len];
        let mut columns = Vec::new();
        let zb = verify_v5_sealed_proc_blob(blob).unwrap();
        assert!(lz::deflate_decompress_into_bounded(
            zb,
            lz::MAX_CHUNK_RAW_BYTES,
            &mut columns
        ));
        assert_eq!(columns[0], SEALED_COL_MARKER);
        let concat = unpack_v5_sealed_proc_concat(blob, m).unwrap();
        let chunk = SealedChunk {
            clocks,
            deflate_sys: deflate_sys.to_vec(),
        };
        RecordedDay {
            path,
            idx,
            hist_at,
            hist_len,
            proc_at,
            blob_len,
            chunk,
            columns,
            concat,
            hist,
            procs,
        }
    }

    /// Bytes left in the planes of a columnar process record (a writer bug; the blob's
    /// checksum still matches) are rejected where they show, at the last frame: the table
    /// gets that frame without rows, as it does from a row-major record whose last frame
    /// has the same bytes left.
    #[test]
    fn leftover_plane_bytes_reject_the_last_frame_like_row_major() {
        let dir = temp_dir("proc-columns-leftover");
        let RecordedDay {
            idx,
            chunk,
            mut columns,
            concat,
            ..
        } = record_sealed_day(&dir, 20_795);
        let m = chunk.clocks.len();

        let (h, p) = chunk.files(&columns);
        let intact = rows_per_frame(&idx, &h, &p, m);
        assert_eq!(intact.len(), m);
        assert!(intact.iter().all(|rows| !rows.is_empty()));

        // The same frames row-major, with one byte left behind the last frame's record.
        let mut row_major = vec![0];
        let mut rest = concat.as_slice();
        for k in 0..m {
            let len = usize::try_from(get_uvar(&mut rest).unwrap()).unwrap();
            let (raw, r) = rest.split_at(len);
            rest = r;
            let extra = usize::from(k + 1 == m);
            put_uvar(&mut row_major, (len + extra) as u64);
            row_major.extend_from_slice(raw);
            row_major.resize(row_major.len() + extra, 0);
        }
        let (h, p) = chunk.files(&row_major);
        let row_major_rows = rows_per_frame(&idx, &h, &p, m);

        // One byte left in the last plane of the columns.
        columns.push(0);
        let (h, p) = chunk.files(&columns);
        let column_rows = rows_per_frame(&idx, &h, &p, m);

        assert!(column_rows[m - 1].is_empty());
        assert!(column_rows[..m - 1] == intact[..m - 1]);
        assert!(column_rows == row_major_rows);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A frame's process rows: instance, CPU (bits) and memory.
    type Rows = Vec<(usize, u64, u64)>;

    /// The process rows of each frame as the frame streamer reads them from the chunk, and
    /// whether it read each frame's record.
    fn streamed_rows(idx: &Index, hist: &[u8], blob: &[u8], m: usize) -> (Vec<Rows>, Vec<bool>) {
        let (mut streamed, mut read) = (Vec::new(), Vec::new());
        stream_v5_chunk_frames(
            hist,
            Some(blob),
            idx,
            0..m,
            false,
            true,
            |_, _, _, rows, _, _, proc_ok| {
                streamed.push(
                    rows.iter()
                        .map(|(i, r)| (*i, r.cpu.to_bits(), r.mem))
                        .collect::<Vec<_>>(),
                );
                read.push(proc_ok);
                true
            },
        )
        .unwrap();
        (streamed, read)
    }

    /// Puts the chunk `(hist, blob)` in place of the day's first sealed chunk, and gives for
    /// each of its `frames` the pids that `frame` finds at its time and those that `table`
    /// finds over its five seconds, sorted.
    fn pids_through_the_queries(
        dir: &std::path::Path,
        day: &RecordedDay,
        hist: &[u8],
        blob: &[u8],
        frames: &[usize],
    ) -> Vec<(Vec<u32>, Vec<u32>)> {
        // The checkpoints hold the old blob length, and the summaries would answer for
        // whole quarters without the frames: both go.
        let splice = |file: &[u8], at: usize, len: usize, with: &[u8]| {
            [&file[..at], with, &file[at + len..]].concat()
        };
        let new_hist = splice(&day.hist, day.hist_at, day.hist_len, hist);
        let procs = splice(&day.procs, day.proc_at, day.blob_len, blob);
        std::fs::write(&day.path, new_hist).unwrap();
        std::fs::write(day.path.with_extension("proc"), procs).unwrap();
        for ext in ["idx", "roll"] {
            let _ = std::fs::remove_file(day.path.with_extension(ext));
        }
        crate::history::forget(dir);
        (frames.iter())
            .map(|&k| {
                let ts = day.chunk.clocks[k].0;
                let f = crate::history::frame(dir, ts).unwrap();
                assert_eq!(f.ts, ts);
                let mut in_frame: Vec<u32> = f.processes.iter().map(|p| p.pid).collect();
                let table = crate::history::table(dir, ts, ts + FRAME_MS, "cpu", 1);
                let mut in_table: Vec<u32> = table.processes.iter().map(|p| p.pid).collect();
                in_frame.sort_unstable();
                in_table.sort_unstable();
                (in_frame, in_table)
            })
            .collect()
    }

    /// The frame streamer (a frame of the day, the merge) rebuilds the row-major frames from
    /// the columns instead of reading them in place. Bytes left in a plane must cost it the
    /// frame they cost the table, and no more, so that the table and the frames of the same
    /// damaged day agree.
    #[test]
    fn leftover_plane_bytes_cost_the_frame_streamer_the_same_frame() {
        let dir = temp_dir("proc-columns-leftover-streamed");
        let day = record_sealed_day(&dir, 20_796);
        let m = day.chunk.clocks.len();
        let mut columns = day.columns.clone();
        columns.push(0);
        let (h, p) = day.chunk.files(&columns);

        let visited = rows_per_frame(&day.idx, &h, &p, m);
        let (streamed, read) = streamed_rows(&day.idx, &h, &p, m);
        assert!(visited[m - 1].is_empty() && visited[..m - 1].iter().all(|r| !r.is_empty()));

        // The same through the queries.
        let around = [0, m / 2, m - 1];
        let queried = pids_through_the_queries(&dir, &day, &h, &p, &around);
        for (k, (in_frame, in_table)) in around.into_iter().zip(queried) {
            assert_eq!(in_frame, in_table, "frame {k} of {m}");
            assert_eq!(in_frame.is_empty(), k == m - 1, "frame {k} of {m}");
        }

        assert_eq!(
            read.iter().filter(|&&ok| ok).count(),
            m - 1,
            "the streamer must read the records of the frames before the last"
        );
        assert!(streamed == visited);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plane that runs short within the chunk (a writer bug; the checksum still matches)
    /// breaks the frame that needs the missing byte, and the table keeps the frames before
    /// it. The frame streamer must keep the same frames, not lose the chunk. A field plane
    /// cannot run short in a record that loads (its length follows from the field masks),
    /// so its case is a token in it that asks for a byte the planes do not hold.
    #[test]
    fn a_plane_short_mid_chunk_costs_the_frame_streamer_the_frames_it_costs_the_table() {
        let dir = temp_dir("proc-columns-short-plane");
        let day = record_sealed_day(&dir, 20_797);
        let m = day.chunk.clocks.len();
        let (h, p) = day.chunk.files(&day.columns);
        let intact = rows_per_frame(&day.idx, &h, &p, m);
        let mut s = SealedProcScratch {
            decomp: day.columns.clone(),
            ..Default::default()
        };
        split_proc_planes(&mut s, m).unwrap();
        let planes = &s.planes;

        // `lows` (two-byte tokens of every frame here) cut to half, with its length prefix.
        let lows = planes.lows.clone();
        assert!(lows.len() > 100, "lows {lows:?}");
        let mut old_prefix = Vec::new();
        put_uvar(&mut old_prefix, lows.len() as u64);
        let mut short_lows = day.columns[..lows.start - old_prefix.len()].to_vec();
        put_uvar(&mut short_lows, (lows.len() / 2) as u64);
        short_lows.extend_from_slice(&day.columns[lows.start..][..lows.len() / 2]);
        short_lows.extend_from_slice(&day.columns[lows.end..]);

        // The first instance's CPU token of the middle frame (it has one in every frame)
        // made to take a uvar from `extras`, which holds none here.
        assert!(planes.extras.is_empty());
        assert_eq!(planes.field_pos[1] - planes.field_pos[0], m);
        let mut asks_extras = day.columns.clone();
        asks_extras[planes.fields[0].start + m / 2] = 255;

        for (case, columns) in [
            ("short lows", short_lows),
            ("token past extras", asks_extras),
        ] {
            let (h, p) = day.chunk.files(&columns);
            let visited = rows_per_frame(&day.idx, &h, &p, m);
            let broken = visited.iter().position(|rows| rows.is_empty()).unwrap();
            assert!(
                0 < broken && broken < m - 1,
                "{case}: broken at {broken} of {m}"
            );
            assert!(visited[..broken] == intact[..broken], "{case}");
            assert!(visited[broken..].iter().all(|r| r.is_empty()), "{case}");

            let around = [broken - 1, broken, m - 1];
            let queried = pids_through_the_queries(&dir, &day, &h, &p, &around);
            for (k, (in_frame, in_table)) in around.into_iter().zip(queried) {
                assert_eq!(in_frame, in_table, "{case}: frame {k} of {m}");
                assert_eq!(in_frame.is_empty(), k >= broken, "{case}: frame {k} of {m}");
            }

            let (streamed, read) = streamed_rows(&day.idx, &h, &p, m);
            assert_eq!(
                read.iter().filter(|&&ok| ok).count(),
                broken,
                "{case}: the streamer must read the records of the frames before the break"
            );
            assert!(streamed == visited, "{case}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
