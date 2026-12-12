//! Visiting the frames of a chunk without building them all at once.

use super::*;

pub(in crate::history) struct V5DecodedFrame {
    pub(in crate::history) ts: i64,
    pub(in crate::history) span: i64,
    pub(in crate::history) values: Vec<f64>,
    pub(in crate::history) processes: Vec<(usize, Metrics)>,
    pub(in crate::history) programs: Vec<(u16, u16)>,
    pub(in crate::history) program_count: u32,
}

/// A frame packet of a live chunk, split by `split_v5_hist_frame_payload`.
struct LiveFrame<'a> {
    ts: i64,
    awake: i64,
    span: i64,
    proc_len: usize,
    sys_lz: &'a [u8],
}

/// The frame packets of a live chunk, checked as every reader checks them: a keyframe
/// first, then delta frames with advancing clocks, at most `MAX_CHUNK_FRAMES`. Other
/// packets between them are skipped. A `None` item (a damaged packet, a frame out of
/// place) ends the chunk.
struct LiveFrames<'a> {
    rest: &'a [u8],
    count: usize,
    prev_ts: i64,
    prev_awake: i64,
}

impl<'a> LiveFrames<'a> {
    fn new(hist_chunk_bytes: &'a [u8]) -> Self {
        Self {
            rest: hist_chunk_bytes,
            count: 0,
            prev_ts: 0,
            prev_awake: 0,
        }
    }
}

impl<'a> Iterator for LiveFrames<'a> {
    type Item = Option<LiveFrame<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.rest.is_empty() {
                return None;
            }
            let Some((tag, payload, total)) = next_v5_packet(self.rest) else {
                return Some(None);
            };
            self.rest = &self.rest[total..];
            if !matches!(tag, V5_KEYFRAME | V5_DELTA_FRAME | V5_STD_DELTA) {
                continue;
            }
            let first = self.count == 0;
            if first != (tag == V5_KEYFRAME) || self.count >= usize::from(MAX_CHUNK_FRAMES) {
                return Some(None);
            }
            let Some((ts, awake, span, proc_len, sys_lz)) =
                split_v5_hist_frame_payload(payload, tag, self.prev_ts, self.prev_awake)
            else {
                return Some(None);
            };
            if !first && ts <= self.prev_ts {
                return Some(None);
            }
            self.count += 1;
            self.prev_ts = ts;
            self.prev_awake = awake;
            return Some(Some(LiveFrame {
                ts,
                awake,
                span,
                proc_len,
                sys_lz,
            }));
        }
    }
}

/// The header of the chunk at the start of `hist_chunk_bytes` if it is sealed.
#[allow(clippy::type_complexity)]
fn sealed_chunk_header(
    hist_chunk_bytes: &[u8],
) -> Option<Option<(Vec<(i64, i64, i64)>, usize, &[u8])>> {
    match next_v5_packet(hist_chunk_bytes) {
        Some((V5_SEALED_CHUNK, payload, _)) => parse_v5_sealed_chunk_header(payload).map(Some),
        _ => Some(None),
    }
}

/// Decodes the frames in `want_range` of one chunk and hands each to `on_frame`, one at a
/// time through the same buffers, until it returns `false`. A frame whose process record
/// cannot be read comes with its `proc_ok` flag cleared, and so do the frames after it.
#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn stream_v5_chunk_frames(
    hist_chunk_bytes: &[u8],
    proc_chunk_bytes: Option<&[u8]>,
    idx: &Index,
    want_range: std::ops::Range<usize>,
    want_system: bool,
    want_processes: bool,
    mut on_frame: impl FnMut(i64, i64, &[f64], &[(usize, Metrics)], &[(u16, u16)], u32, bool) -> bool,
) -> Option<()> {
    if want_range.is_empty() || want_range.end > usize::from(MAX_CHUNK_FRAMES) {
        return want_range.is_empty().then_some(());
    }
    let plan = want_system.then(|| ChannelPlan::build(&idx.catalog));
    let mut pred = ChunkPredictor::default();
    let mut rows_out = Vec::new();
    let (ids, programs) = (idx.ids.len(), idx.programs.len());
    // Hands a frame to `on_frame`, with its programs only if its process record was read.
    let mut emit = |pred: &ChunkPredictor, rows: &[(usize, Metrics)], ts, span, proc_ok| {
        let sys: &[f64] = if want_system { &pred.sys } else { &[] };
        let progs: &[(u16, u16)] = if proc_ok { &pred.programs } else { &[] };
        let count = if proc_ok { pred.program_count } else { 0 };
        on_frame(ts, span, sys, rows, progs, count, proc_ok)
    };

    if let Some((clocks, proc_blob_len, deflate_sys)) = sealed_chunk_header(hist_chunk_bytes)? {
        let sys_concat = if want_system {
            Some(unpack_v5_sealed_sys_concat(deflate_sys, clocks.len())?)
        } else {
            None
        };
        let proc_concat = if want_processes {
            proc_chunk_bytes
                .and_then(|pb| pb.get(..proc_blob_len))
                .and_then(|bs| unpack_v5_sealed_proc_concat(bs, clocks.len()))
        } else {
            None
        };
        let mut sys_cursor: &[u8] = sys_concat.as_deref().unwrap_or(&[]);
        let mut proc_cursor: &[u8] = proc_concat.as_deref().unwrap_or(&[]);
        let mut proc_broken = want_processes && proc_concat.is_none();
        for (frame_idx, &(ts, awake, span)) in clocks.iter().enumerate() {
            pred.prev_ts = ts;
            pred.prev_awake = awake;
            let want_emit = want_range.contains(&frame_idx);
            if let Some(plan) = plan.as_ref() {
                decode_sys_raw_in_place(take_len_prefixed(&mut sys_cursor)?, plan, &mut pred)?;
            }
            let mut proc_ok = !want_processes;
            rows_out.clear();
            if want_processes && !proc_broken {
                let rows = want_emit.then_some(&mut rows_out);
                proc_ok = take_len_prefixed(&mut proc_cursor)
                    .and_then(|praw| step_proc_raw(praw, &mut pred, ids, programs, rows))
                    .is_some();
                if !proc_ok {
                    proc_broken = true;
                    rows_out.clear();
                }
            }
            if want_emit && !emit(&pred, &rows_out, ts, span, proc_ok) {
                break;
            }
            if frame_idx + 1 >= want_range.end {
                break;
            }
        }
        return Some(());
    }

    let mut sys_dec = CausalLzDecoder::default();
    let mut proc_dec = CausalLzDecoder::default();
    let mut proc_cursor = 0usize;
    let mut proc_broken = false;
    for (frame_idx, frame) in LiveFrames::new(hist_chunk_bytes).enumerate() {
        let frame = frame?;
        pred.prev_ts = frame.ts;
        pred.prev_awake = frame.awake;
        let want_emit = want_range.contains(&frame_idx);
        if let Some(plan) = plan.as_ref() {
            let sys_raw = sys_dec.decode_frame(frame.sys_lz)?;
            decode_sys_raw_in_place(sys_raw, plan, &mut pred)?;
        }
        let mut proc_ok = !want_processes;
        rows_out.clear();
        if want_processes && !proc_broken {
            let rows = want_emit.then_some(&mut rows_out);
            proc_ok = proc_chunk_bytes
                .and_then(|pb| pb.get(proc_cursor..proc_cursor.checked_add(frame.proc_len)?))
                .and_then(verify_v5_proc_slice)
                .and_then(|proc_lz| proc_dec.decode_frame(proc_lz))
                .and_then(|proc_raw| step_proc_raw(proc_raw, &mut pred, ids, programs, rows))
                .is_some();
            if !proc_ok {
                proc_broken = true;
                rows_out.clear();
            }
        }
        proc_cursor = proc_cursor.saturating_add(frame.proc_len);
        if want_emit && !emit(&pred, &rows_out, frame.ts, frame.span, proc_ok) {
            break;
        }
        if frame_idx + 1 >= want_range.end {
            break;
        }
    }
    Some(())
}

/// Takes one `[uvar(len), bytes]` record off `cursor`.
fn take_len_prefixed<'a>(cursor: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = usize::try_from(get_uvar(cursor)?).ok()?;
    let (record, rest) = cursor.split_at_checked(len)?;
    *cursor = rest;
    Some(record)
}

/// Decodes a single frame `local_idx` inside one `V5ChunkRef`.
pub(in crate::history) fn decode_v5_single_frame(
    hist_chunk_bytes: &[u8],
    proc_chunk_bytes: Option<&[u8]>,
    idx: &Index,
    local_idx: usize,
    want_system: bool,
    want_processes: bool,
) -> Option<V5DecodedFrame> {
    if local_idx >= usize::from(MAX_CHUNK_FRAMES) {
        return None;
    }
    let mut found = None;
    stream_v5_chunk_frames(
        hist_chunk_bytes,
        proc_chunk_bytes,
        idx,
        local_idx..local_idx + 1,
        want_system,
        want_processes,
        |ts, span, sys, rows, progs, pcount, _proc_ok| {
            found = Some(V5DecodedFrame {
                ts,
                span,
                values: sys.to_vec(),
                processes: rows.to_vec(),
                programs: progs.to_vec(),
                program_count: pcount,
            });
            false
        },
    )?;
    found
}

/// The sealed-chunk part of `visit_v5_chunk_sys_frames`.
fn visit_sealed_sys_frames(
    clocks: &[(i64, i64, i64)],
    deflate_sys: &[u8],
    plan: &ChannelPlan,
    pred: &mut ChunkPredictor,
    s: &mut SealedSysScratch,
    want_range: &std::ops::Range<usize>,
    visit: &mut impl FnMut(i64, &[f64]),
) -> Option<()> {
    let m = clocks.len();
    if let Some(offset) = load_sealed_sys(deflate_sys, m, s)? {
        let mut sys_cursor = &s.decomp[offset..];
        for (frame_idx, &(ts, awake, _span)) in clocks.iter().enumerate() {
            pred.prev_ts = ts;
            pred.prev_awake = awake;
            let values = decode_sys_raw_in_place(take_len_prefixed(&mut sys_cursor)?, plan, pred)?;
            if want_range.contains(&frame_idx) {
                visit(ts, values);
            }
            if frame_idx + 1 >= want_range.end {
                break;
            }
        }
        return Some(());
    }
    for (frame_idx, &(ts, awake, _span)) in clocks.iter().enumerate() {
        pred.prev_ts = ts;
        pred.prev_awake = awake;
        let values = match gather_sealed_sys_frame(s, m, frame_idx) {
            Some(n) => decode_sys_masked_in_place(n, &s.mask, &s.toks, plan, pred)?,
            None => decode_sys_raw_in_place(&[], plan, pred)?,
        };
        if want_range.contains(&frame_idx) {
            visit(ts, values);
        }
        if frame_idx + 1 >= want_range.end {
            break;
        }
    }
    Some(())
}

/// Visits the system values of the frames in `want_range` of one chunk, decoded in place
/// in `pred`.
pub(in crate::history) fn visit_v5_chunk_sys_frames(
    hist_chunk_bytes: &[u8],
    plan: &ChannelPlan,
    pred: &mut ChunkPredictor,
    sys_dec: &mut CausalLzDecoder,
    want_range: std::ops::Range<usize>,
    mut visit: impl FnMut(i64, &[f64]),
) -> Option<()> {
    if want_range.is_empty() || want_range.end > usize::from(MAX_CHUNK_FRAMES) {
        return want_range.is_empty().then_some(());
    }
    pred.reset();
    if let Some((clocks, _, deflate_sys)) = sealed_chunk_header(hist_chunk_bytes)? {
        let mut scratch = std::mem::take(&mut pred.sealed_sys);
        let visited = visit_sealed_sys_frames(
            &clocks,
            deflate_sys,
            plan,
            pred,
            &mut scratch,
            &want_range,
            &mut visit,
        );
        pred.sealed_sys = scratch;
        return visited;
    }
    sys_dec.reset();
    for (frame_idx, frame) in LiveFrames::new(hist_chunk_bytes).enumerate() {
        let frame = frame?;
        pred.prev_ts = frame.ts;
        pred.prev_awake = frame.awake;
        let sys_raw = sys_dec.decode_frame(frame.sys_lz)?;
        let values = decode_sys_raw_in_place(sys_raw, plan, pred)?;
        if want_range.contains(&frame_idx) {
            visit(frame.ts, values);
        }
        if frame_idx + 1 >= want_range.end {
            break;
        }
    }
    Some(())
}

/// Visits the process rows of the frames in `want_range` of one chunk, read through
/// `rows_buf`. When `.proc` is missing, or breaks off within the chunk, the frames from
/// there on are still visited, with no rows: the time they cover stays recorded, as for
/// days of older formats.
#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn visit_v5_chunk_proc_frames(
    hist_chunk_bytes: &[u8],
    proc_chunk_bytes: Option<&[u8]>,
    idx: &Index,
    pred: &mut ChunkPredictor,
    proc_dec: &mut CausalLzDecoder,
    rows_buf: &mut Vec<(usize, Metrics)>,
    want_range: std::ops::Range<usize>,
    mut visit: impl FnMut(i64, i64, &[(usize, Metrics)]),
) -> Option<()> {
    if want_range.is_empty() || want_range.end > usize::from(MAX_CHUNK_FRAMES) {
        return want_range.is_empty().then_some(());
    }
    pred.reset();
    let (ids, programs) = (idx.ids.len(), idx.programs.len());
    if let Some((clocks, proc_blob_len, _)) = sealed_chunk_header(hist_chunk_bytes)? {
        let mut scratch = std::mem::take(&mut pred.sealed_proc);
        let layout = proc_chunk_bytes
            .and_then(|pb| pb.get(..proc_blob_len))
            .and_then(|bs| load_sealed_proc(bs, clocks.len(), &mut scratch));
        let mut proc_broken = layout.is_none();
        // Columnar records are read in place, without rebuilding row-major
        // frames. Inconsistent planes behind a valid CRC (a writer bug) then
        // break the chunk's process rows from the frame where they show.
        let mut frames = match layout {
            Some(SealedProcLayout::RowMajor(skip)) => {
                SealedProcFrames::RowMajor(&scratch.decomp[skip..])
            }
            Some(SealedProcLayout::Columns) => {
                let (flags, cols) = scratch.columns();
                SealedProcFrames::Columns(flags, cols)
            }
            None => SealedProcFrames::RowMajor(&[]),
        };
        for (frame_idx, &(ts, awake, span)) in clocks.iter().enumerate() {
            pred.prev_ts = ts;
            pred.prev_awake = awake;
            let want_emit = want_range.contains(&frame_idx);
            if !proc_broken {
                let rows = want_emit.then_some(&mut *rows_buf);
                let ok = match &mut frames {
                    SealedProcFrames::RowMajor(cursor) => take_len_prefixed(cursor)
                        .and_then(|praw| step_proc_raw(praw, pred, ids, programs, rows)),
                    SealedProcFrames::Columns(flags, cols) => {
                        flags.get(frame_idx).and_then(|&pflags| {
                            step_proc_frame(pflags, cols, pred, ids, programs, rows)
                        })
                    }
                }
                .is_some();
                if !ok {
                    proc_broken = true;
                    rows_buf.clear();
                }
            }
            if want_emit {
                let emitted: &[(usize, Metrics)] = if proc_broken { &[] } else { rows_buf };
                visit(ts, span, emitted);
            }
            if frame_idx + 1 >= want_range.end {
                break;
            }
        }
        pred.sealed_proc = scratch;
        return Some(());
    }
    proc_dec.reset();
    let mut proc_cursor = 0usize;
    let mut proc_broken = proc_chunk_bytes.is_none();
    for (frame_idx, frame) in LiveFrames::new(hist_chunk_bytes).enumerate() {
        let frame = frame?;
        pred.prev_ts = frame.ts;
        pred.prev_awake = frame.awake;
        let want_emit = want_range.contains(&frame_idx);
        if !proc_broken {
            let ok = proc_chunk_bytes
                .and_then(|pb| pb.get(proc_cursor..proc_cursor.checked_add(frame.proc_len)?))
                .and_then(verify_v5_proc_slice)
                .and_then(|proc_lz| proc_dec.decode_frame(proc_lz))
                .and_then(|proc_raw| {
                    step_proc_raw(proc_raw, pred, ids, programs, want_emit.then_some(rows_buf))
                })
                .is_some();
            if !ok {
                proc_broken = true;
                rows_buf.clear();
            }
        }
        proc_cursor = proc_cursor.saturating_add(frame.proc_len);
        if want_emit {
            let emitted: &[(usize, Metrics)] = if proc_broken { &[] } else { rows_buf };
            visit(frame.ts, frame.span, emitted);
        }
        if frame_idx + 1 >= want_range.end {
            break;
        }
    }
    Some(())
}
