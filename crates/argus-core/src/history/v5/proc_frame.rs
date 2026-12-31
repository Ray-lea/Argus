//! The process part of a frame: rows of quantized deltas against the predictor, written
//! row by row and read either row by row or from the columns of a sealed chunk.

use super::*;

#[inline]
fn initial_proc_baseline(
    pred: &ChunkPredictor,
    has_disk: bool,
    has_net: bool,
    has_gpu_counts: bool,
) -> ProcState {
    ProcState {
        cpu_q: 0,
        gpu_q: 0,
        gpu_shares: None,
        mem_q: pred.ref_mem_q,
        io_q: 0,
        net_q: if has_net { 0 } else { NONE_U32 },
        threads: if has_gpu_counts {
            pred.ref_threads
        } else {
            NONE_U32
        },
        handles: if has_gpu_counts {
            pred.ref_handles
        } else {
            NONE_U32
        },
        disk_read_q: if has_disk { 0 } else { NONE_U32 },
        disk_write_q: if has_disk { 0 } else { NONE_U32 },
        gpu_mem_q: if has_gpu_counts { 0 } else { NONE_U32 },
        power_q: NONE_U32,
    }
}

#[inline]
pub(in crate::history) fn predict_power_q(
    first_seen: bool,
    prev_cpu_q: u32,
    prev_power_q: u32,
    new_cpu_q: u32,
) -> u32 {
    if first_seen {
        return if new_cpu_q == 0 {
            0
        } else {
            quantize_proc_power(dequantize_pct(new_cpu_q) * 0.01)
        };
    }
    if new_cpu_q == prev_cpu_q || prev_power_q == NONE_U32 {
        return prev_power_q;
    }
    if new_cpu_q == 0 {
        return if prev_cpu_q > 0 { 0 } else { prev_power_q };
    }
    if prev_power_q > 0
        && prev_cpu_q > 0
        && let Some(prev_pw) = dequantize_proc_power(prev_power_q)
    {
        let prev_cpu = dequantize_pct(prev_cpu_q);
        if prev_cpu > 0.0 {
            let est = prev_pw * (dequantize_pct(new_cpu_q) / prev_cpu);
            return quantize_proc_power(est);
        }
    }
    prev_power_q
}

/// `predict_power_q` for the reader, with the previous state's power and
/// CPU values read off `prev_m`, its metrics (the same dequantized values),
/// when it has them.
#[inline]
pub(in crate::history) fn predict_power_q_with(
    prev_m: Option<&Metrics>,
    first_seen: bool,
    prev_cpu_q: u32,
    prev_power_q: u32,
    new_cpu_q: u32,
) -> u32 {
    if let Some(pm) = prev_m
        && !first_seen
        && new_cpu_q != prev_cpu_q
        && prev_power_q != NONE_U32
        && new_cpu_q != 0
        && prev_power_q > 0
        && prev_cpu_q > 0
    {
        if let Some(prev_pw) = pm.power
            && pm.cpu > 0.0
        {
            return quantize_proc_power(prev_pw * (dequantize_pct(new_cpu_q) / pm.cpu));
        }
        return prev_power_q;
    }
    predict_power_q(first_seen, prev_cpu_q, prev_power_q, new_cpu_q)
}

#[inline]
fn nz_base(base: u32, nz: u32, anchor: u32) -> u32 {
    if base != 0 && base != NONE_U32 {
        base
    } else if nz != 0 && nz != NONE_U32 {
        nz
    } else {
        anchor
    }
}

#[inline]
pub(super) fn put_u32_q_delta(out: &mut Vec<u8>, cur: u32, base: u32) {
    if cur == 0 {
        out.push(0);
    } else if base == 0 || base == NONE_U32 {
        put_uvar(out, u64::from(cur));
    } else {
        let d = zigzag_encode(i64::from(cur) - i64::from(base));
        put_uvar(out, d + 1);
    }
}

#[inline]
pub(super) fn get_u32_q_delta(raw: &mut &[u8], base: u32) -> Option<u32> {
    u32_q_from_code(get_uvar(raw)?, base)
}

/// The quantized value that code `c` (as read by `get_u32_q_delta`) gives
/// against `base`.
#[inline]
fn u32_q_from_code(c: u64, base: u32) -> Option<u32> {
    if c == 0 {
        Some(0)
    } else if base == 0 || base == NONE_U32 {
        let q = u32::try_from(c).ok()?;
        (q != 0 && q != NONE_U32).then_some(q)
    } else {
        let d = zigzag_decode(c - 1);
        let q = u32::try_from(i64::from(base).checked_add(d)?).ok()?;
        (q != 0 && q != NONE_U32).then_some(q)
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn predict_io_from_disk(
    has_disk: bool,
    first_seen: bool,
    disk_ch: bool,
    dr_q: u32,
    dw_q: u32,
    prev_dr_q: u32,
    prev_dw_q: u32,
    baseline_io_q: u32,
) -> u32 {
    if has_disk && dr_q != NONE_U32 && dw_q != NONE_U32 {
        if first_seen {
            let r = dequantize_proc_byte_rate_u32(dr_q).unwrap_or(0.0);
            let w = dequantize_proc_byte_rate_u32(dw_q).unwrap_or(0.0);
            return quantize_proc_byte_rate_u32(r + w);
        }
        if disk_ch && prev_dr_q != NONE_U32 && prev_dw_q != NONE_U32 {
            let cur_d = dequantize_proc_byte_rate_u32(dr_q).unwrap_or(0.0)
                + dequantize_proc_byte_rate_u32(dw_q).unwrap_or(0.0);
            let old_d = dequantize_proc_byte_rate_u32(prev_dr_q).unwrap_or(0.0)
                + dequantize_proc_byte_rate_u32(prev_dw_q).unwrap_or(0.0);
            let old_io = dequantize_proc_byte_rate_u32(baseline_io_q).unwrap_or(0.0);
            let other = (old_io - old_d).max(0.0);
            return quantize_proc_byte_rate_u32(cur_d + other);
        }
    }
    baseline_io_q
}

/// `predict_io_from_disk` for the reader, with the previous state's disk and
/// I/O values read off `prev_m`, its metrics (the same dequantized values),
/// when it has them.
#[inline]
#[allow(clippy::too_many_arguments)]
pub(in crate::history) fn predict_io_from_disk_with(
    prev_m: Option<&Metrics>,
    has_disk: bool,
    first_seen: bool,
    disk_ch: bool,
    dr_q: u32,
    dw_q: u32,
    prev_dr_q: u32,
    prev_dw_q: u32,
    baseline_io_q: u32,
) -> u32 {
    if let Some(pm) = prev_m
        && has_disk
        && !first_seen
        && disk_ch
        && dr_q != NONE_U32
        && dw_q != NONE_U32
        && prev_dr_q != NONE_U32
        && prev_dw_q != NONE_U32
        && let (Some(old_r), Some(old_w)) = (pm.disk_read, pm.disk_write)
    {
        let cur_d = byte_rate_value(dr_q) + byte_rate_value(dw_q);
        let other = (pm.io - (old_r + old_w)).max(0.0);
        return quantize_proc_byte_rate_u32(cur_d + other);
    }
    predict_io_from_disk(
        has_disk,
        first_seen,
        disk_ch,
        dr_q,
        dw_q,
        prev_dr_q,
        prev_dw_q,
        baseline_io_q,
    )
}

/// Encodes the process record of a frame, its program counts and its rows (sorted by
/// instance), to `out`, and steps `pred` as the reader will. The fields of groups not
/// recorded (`groups`) are stored as absent, also when that changes within a chunk.
pub(in crate::history) fn encode_proc_raw(
    out: &mut Vec<u8>,
    pred: &mut ChunkPredictor,
    rows: &[(u32, ProcState)],
    program_count: u32,
    programs: &[(u16, u16)],
    groups: RecordGroups,
) {
    let prog_total_changed = program_count != pred.program_count;
    let prog_list_changed = programs != pred.programs.as_slice();
    let roster_same = rows.len() == pred.roster.len()
        && rows
            .iter()
            .zip(&pred.roster)
            .all(|((id, _), &pid)| *id == pid);

    let pflags = u8::from(prog_total_changed)
        | (u8::from(roster_same) << 1)
        | (u8::from(!rows.is_empty()) << 2)
        | (u8::from(groups.process_network) << 3)
        | (u8::from(groups.process_gpu) << 4)
        | (u8::from(groups.process_disk) << 5)
        | (u8::from(prog_list_changed) << 6);
    out.push(pflags);

    if prog_total_changed {
        put_svar(
            out,
            i64::from(program_count) - i64::from(pred.program_count),
        );
        pred.program_count = program_count;
    }
    if prog_list_changed {
        if !programs.is_empty() && programs.len() == pred.programs.len() {
            out.push(0x80 | (programs.len() as u8));
            let mut smask = 0u16;
            for (slot, &cur) in programs.iter().enumerate() {
                if pred.programs[slot] != cur {
                    smask |= 1u16 << slot;
                }
            }
            if programs.len() > 8 {
                out.extend_from_slice(&smask.to_le_bytes());
            } else {
                out.push(smask as u8);
            }
            for (slot, &(id, count)) in programs.iter().enumerate() {
                if smask & (1u16 << slot) == 0 {
                    continue;
                }
                let (pid, pc) = pred.programs[slot];
                if pid == id {
                    let dc = zigzag_encode(i64::from(count) - i64::from(pc));
                    put_uvar(out, dc << 1);
                } else {
                    put_uvar(out, (u64::from(id) << 1) | 1);
                    put_uvar(out, u64::from(count));
                }
            }
        } else {
            out.push(programs.len() as u8);
            for (slot, &(id, count)) in programs.iter().enumerate() {
                if let Some(&(pid, pc)) = pred.programs.get(slot)
                    && pid == id
                {
                    let dc = zigzag_encode(i64::from(count) - i64::from(pc));
                    put_uvar(out, dc << 1);
                } else {
                    put_uvar(out, (u64::from(id) << 1) | 1);
                    put_uvar(out, u64::from(count));
                }
            }
        }
        pred.programs.clear();
        pred.programs.extend_from_slice(programs);
    }

    if rows.is_empty() {
        pred.roster.clear();
        return;
    }

    if !roster_same {
        if !pred.roster.is_empty() {
            let old_len = pred.roster.len();
            let mut keep_mask = vec![0u8; old_len.div_ceil(8)];
            let mut added = Vec::new();
            let mut old_i = 0usize;
            for &(id, _) in rows {
                while old_i < old_len && pred.roster[old_i] < id {
                    old_i += 1;
                }
                if old_i < old_len && pred.roster[old_i] == id {
                    keep_mask[old_i / 8] |= 1 << (old_i % 8);
                    old_i += 1;
                } else {
                    added.push(id);
                }
            }
            put_bitmask(out, &keep_mask, old_len);
            put_uvar(out, added.len() as u64);
            let mut prev_id = 0u32;
            for (k, id) in added.into_iter().enumerate() {
                let d = if k == 0 { id } else { id - prev_id - 1 };
                put_uvar(out, u64::from(d));
                prev_id = id;
            }
        } else {
            put_uvar(out, rows.len() as u64);
            let mut prev_id = 0u32;
            for (k, &(id, _)) in rows.iter().enumerate() {
                let d = if k == 0 { id } else { id - prev_id - 1 };
                put_uvar(out, u64::from(d));
                prev_id = id;
            }
        }
        pred.roster.clear();
        pred.roster.extend(rows.iter().map(|&(id, _)| id));
    }

    let mut row_mask = vec![0u8; rows.len().div_ceil(8)];
    let mut row_payloads = Vec::with_capacity(rows.len() * 2);

    for (idx_in_frame, (id_ref, raw_state)) in rows.iter().enumerate() {
        let id = *id_ref;
        let mut state = raw_state.clone();
        if !groups.process_network {
            state.net_q = NONE_U32;
        }
        if !groups.process_gpu {
            state.threads = NONE_U32;
            state.handles = NONE_U32;
        }

        let (prev_opt, nz) = pred.get_proc_with_nz(id);
        let first_seen = prev_opt.is_none();
        let baseline = prev_opt.unwrap_or_else(|| {
            initial_proc_baseline(
                pred,
                groups.process_disk,
                groups.process_network,
                groups.process_gpu,
            )
        });

        let cpu_ch = state.cpu_q != baseline.cpu_q;
        let mem_ch = state.mem_q != baseline.mem_q;
        let disk_ch = state.disk_read_q != baseline.disk_read_q
            || state.disk_write_q != baseline.disk_write_q;
        let pred_io = predict_io_from_disk(
            groups.process_disk,
            first_seen,
            disk_ch,
            state.disk_read_q,
            state.disk_write_q,
            baseline.disk_read_q,
            baseline.disk_write_q,
            baseline.io_q,
        );
        let io_ch = state.io_q != pred_io;
        let net_ch = groups.process_network && state.net_q != baseline.net_q;
        let counts_ch = groups.process_gpu
            && (state.threads != baseline.threads || state.handles != baseline.handles);
        let pred_power = predict_power_q(first_seen, baseline.cpu_q, baseline.power_q, state.cpu_q);
        let power_ch = state.power_q != pred_power;
        let gpu_q_ch = state.gpu_q != baseline.gpu_q;
        let gpu_mem_ch = state.gpu_mem_q != baseline.gpu_mem_q;
        let shares_ch = state.gpu_shares != baseline.gpu_shares;
        let gpu_ext_ch = gpu_q_ch || gpu_mem_ch || shares_ch;

        let fmask = u8::from(cpu_ch)
            | (u8::from(mem_ch) << 1)
            | (u8::from(io_ch) << 2)
            | (u8::from(net_ch) << 3)
            | (u8::from(disk_ch) << 4)
            | (u8::from(counts_ch) << 5)
            | (u8::from(power_ch) << 6)
            | (u8::from(gpu_ext_ch) << 7);

        if fmask == 0 && !first_seen {
            // Nothing to store, but fields of groups no longer recorded are absent now:
            // the reader's predictor takes them as absent too.
            pred.set_proc(id, state);
            continue;
        }
        if fmask != 0 {
            row_mask[idx_in_frame / 8] |= 1 << (idx_in_frame % 8);
            row_payloads.push(fmask);

            if cpu_ch {
                put_u32_q_delta(
                    &mut row_payloads,
                    state.cpu_q,
                    nz_base(baseline.cpu_q, nz.cpu_q, PROC_PCT_ZERO_ANCHOR),
                );
            }
            if mem_ch {
                put_u32_q_delta(
                    &mut row_payloads,
                    state.mem_q,
                    nz_base(baseline.mem_q, nz.mem_q, PROC_MEM_ZERO_ANCHOR),
                );
            }
            if disk_ch {
                let mode = |cur: u32, old: u32| -> u8 {
                    if cur == old {
                        0
                    } else if cur == NONE_U32 {
                        1
                    } else if cur == 0 {
                        2
                    } else {
                        3
                    }
                };
                let rm = mode(state.disk_read_q, baseline.disk_read_q);
                let wm = mode(state.disk_write_q, baseline.disk_write_q);
                row_payloads.push(rm | (wm << 2));
                if rm == 3 {
                    put_u32_q_delta(
                        &mut row_payloads,
                        state.disk_read_q,
                        nz_base(
                            baseline.disk_read_q,
                            nz.disk_read_q,
                            PROC_BYTE_RATE_ZERO_ANCHOR,
                        ),
                    );
                }
                if wm == 3 {
                    put_u32_q_delta(
                        &mut row_payloads,
                        state.disk_write_q,
                        nz_base(
                            baseline.disk_write_q,
                            nz.disk_write_q,
                            PROC_BYTE_RATE_ZERO_ANCHOR,
                        ),
                    );
                }
            }
            if io_ch {
                put_u32_q_delta(
                    &mut row_payloads,
                    state.io_q,
                    nz_base(pred_io, nz.io_q, PROC_BYTE_RATE_ZERO_ANCHOR),
                );
            }
            if net_ch {
                put_u32_q_delta(
                    &mut row_payloads,
                    state.net_q,
                    nz_base(baseline.net_q, nz.net_q, PROC_NET_RATE_ZERO_ANCHOR),
                );
            }
            if counts_ch {
                let cur_th = (state.threads != NONE_U32).then_some(state.threads);
                let cur_ha = (state.handles != NONE_U32).then_some(state.handles);
                let old_th = (baseline.threads != NONE_U32).then_some(baseline.threads);
                let old_ha = (baseline.handles != NONE_U32).then_some(baseline.handles);
                put_counts_delta(&mut row_payloads, (cur_th, cur_ha), (old_th, old_ha));
            }
            if power_ch {
                if state.power_q == NONE_U32 {
                    row_payloads.push(0);
                } else if state.power_q == 0 {
                    row_payloads.push(1);
                } else {
                    let bc = nz_base(pred_power, nz.power_q, PROC_POWER_ZERO_ANCHOR);
                    let bc_i = if bc == NONE_U32 { 0 } else { bc };
                    let d = zigzag_encode(i64::from(state.power_q) - i64::from(bc_i));
                    put_uvar(&mut row_payloads, d + 2);
                }
            }
            if gpu_ext_ch {
                let gmask =
                    u8::from(gpu_q_ch) | (u8::from(gpu_mem_ch) << 1) | (u8::from(shares_ch) << 2);
                row_payloads.push(gmask);
                if gpu_q_ch {
                    put_u32_q_delta(
                        &mut row_payloads,
                        state.gpu_q,
                        nz_base(baseline.gpu_q, nz.gpu_q, PROC_PCT_ZERO_ANCHOR),
                    );
                }
                if gpu_mem_ch {
                    if state.gpu_mem_q == NONE_U32 {
                        row_payloads.push(0);
                    } else if state.gpu_mem_q == 0 {
                        row_payloads.push(1);
                    } else {
                        row_payloads.push(2);
                        put_u32_q_delta(
                            &mut row_payloads,
                            state.gpu_mem_q,
                            nz_base(baseline.gpu_mem_q, nz.gpu_mem_q, PROC_MEM_ZERO_ANCHOR),
                        );
                    }
                }
                if shares_ch {
                    if let Some(gs) = state.gpu_shares.as_deref().filter(|g| g.told) {
                        let len = usize::from(gs.len);
                        let single_all =
                            len == 1 && (gs.items[0].1 == NONE_U32 || gs.items[0].1 == state.gpu_q);
                        row_payloads.push(((len as u8) << 1) | u8::from(!single_all));
                        for &(adapter, _) in &gs.items[..len] {
                            put_uvar(&mut row_payloads, u64::from(adapter));
                        }
                        if !single_all {
                            for &(_, q) in &gs.items[..len] {
                                put_uvar(&mut row_payloads, u64::from(q));
                            }
                        }
                    } else {
                        row_payloads.push(0);
                    }
                }
            }
        } else {
            state.power_q = pred_power;
        }
        pred.set_proc(id, state);
    }

    put_bitmask(out, &row_mask, rows.len());
    out.extend_from_slice(&row_payloads);
}

/// Where `step_proc_frame` reads one frame's process record from: the
/// frame's own bytes (`RowMajorProc`), or the planes of a sealed chunk
/// (`ProcColumns`), which hold the same tokens grouped by kind. The row
/// fields are read in the order of the row-major record.
pub(super) trait ProcFrameSource<'a> {
    /// The program, roster and row-mask sections, each holding the same
    /// bytes as in the row-major record. Used one after the other.
    fn programs(&mut self) -> &mut &'a [u8];
    fn roster(&mut self) -> &mut &'a [u8];
    fn row_mask(&mut self) -> &mut &'a [u8];
    /// Starts the changed row of instance `id`; returns its field mask.
    fn row(&mut self, id: u32) -> Option<u8>;
    /// A uvar field: `0` cpu, `1` mem, `2` io, `3` net, `6` power.
    fn field_code(&mut self, field: usize) -> Option<u64>;
    /// A byte field: `4` disk mode, `7` GPU mask.
    fn field_byte(&mut self, field: usize) -> Option<u8>;
    /// A disk read or write code.
    fn disk_code(&mut self) -> Option<u64>;
    /// A GPU use or GPU memory code.
    fn gpu_code(&mut self) -> Option<u64>;
    /// The GPU memory tag.
    fn gpu_byte(&mut self) -> Option<u8>;
    fn counts(&mut self, prev: (Option<u32>, Option<u32>)) -> Option<(Option<u32>, Option<u32>)>;
    fn share_head(&mut self) -> Option<u8>;
    fn share_code(&mut self) -> Option<u64>;
    /// Called once at the end of each frame read: whether the frame's record was used
    /// up exactly.
    fn frame_done(&mut self) -> bool;
}

/// One frame's row-major process record.
struct RowMajorProc<'a>(&'a [u8]);

impl<'a> ProcFrameSource<'a> for RowMajorProc<'a> {
    fn programs(&mut self) -> &mut &'a [u8] {
        &mut self.0
    }
    fn roster(&mut self) -> &mut &'a [u8] {
        &mut self.0
    }
    fn row_mask(&mut self) -> &mut &'a [u8] {
        &mut self.0
    }
    fn row(&mut self, _id: u32) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }
    fn field_code(&mut self, _field: usize) -> Option<u64> {
        get_uvar(&mut self.0)
    }
    fn field_byte(&mut self, _field: usize) -> Option<u8> {
        self.row(0)
    }
    fn disk_code(&mut self) -> Option<u64> {
        get_uvar(&mut self.0)
    }
    fn gpu_code(&mut self) -> Option<u64> {
        get_uvar(&mut self.0)
    }
    fn gpu_byte(&mut self) -> Option<u8> {
        self.row(0)
    }
    fn counts(&mut self, prev: (Option<u32>, Option<u32>)) -> Option<(Option<u32>, Option<u32>)> {
        get_counts_delta(&mut self.0, prev)
    }
    fn share_head(&mut self) -> Option<u8> {
        self.row(0)
    }
    fn share_code(&mut self) -> Option<u64> {
        get_uvar(&mut self.0)
    }
    fn frame_done(&mut self) -> bool {
        self.0.is_empty()
    }
}

/// Advances `pred` across one frame's `proc_raw` bytes. When `emit_rows` is `Some`,
/// converts and pushes `(id, Metrics)` into it.
pub(in crate::history) fn step_proc_raw(
    raw: &[u8],
    pred: &mut ChunkPredictor,
    max_ids: usize,
    max_programs: usize,
    emit_rows: Option<&mut Vec<(usize, Metrics)>>,
) -> Option<()> {
    let (&pflags, rest) = raw.split_first()?;
    step_proc_frame(
        pflags,
        &mut RowMajorProc(rest),
        pred,
        max_ids,
        max_programs,
        emit_rows,
    )
}

/// `step_proc_raw` for a frame with flags `pflags` read from `src`.
pub(super) fn step_proc_frame<'a>(
    pflags: u8,
    src: &mut impl ProcFrameSource<'a>,
    pred: &mut ChunkPredictor,
    max_ids: usize,
    max_programs: usize,
    mut emit_rows: Option<&mut Vec<(usize, Metrics)>>,
) -> Option<()> {
    if pflags & 0x80 != 0 {
        return None;
    }
    let prog_total_changed = pflags & (1 << 0) != 0;
    let roster_same = pflags & (1 << 1) != 0;
    let has_rows = pflags & (1 << 2) != 0;
    let has_net = pflags & (1 << 3) != 0;
    let has_gpu_counts = pflags & (1 << 4) != 0;
    let has_disk = pflags & (1 << 5) != 0;
    let prog_list_changed = pflags & (1 << 6) != 0;

    let raw = src.programs();
    if prog_total_changed {
        let d = get_svar(raw)?;
        let next = i64::from(pred.program_count).checked_add(d)?;
        pred.program_count = u32::try_from(next).ok()?;
    }
    if prog_list_changed {
        let (&phead, rest2) = raw.split_first()?;
        *raw = rest2;
        if phead & 0x80 != 0 {
            let n = usize::from(phead & 0x7f);
            if n == 0 || n > PROGRAMS_KEPT || n != pred.programs.len() {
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
            for (slot, prog_slot) in pred.programs.iter_mut().enumerate().take(n) {
                if smask & (1u16 << slot) == 0 {
                    continue;
                }
                let code = get_uvar(raw)?;
                if code & 1 == 0 {
                    let (pid, pc) = *prog_slot;
                    let dc = zigzag_decode(code >> 1);
                    let count = u16::try_from(i64::from(pc).checked_add(dc)?).ok()?;
                    if count == 0 {
                        return None;
                    }
                    *prog_slot = (pid, count);
                } else {
                    let id = u16::try_from(code >> 1).ok()?;
                    let count = u16::try_from(get_uvar(raw)?).ok()?;
                    if usize::from(id) >= max_programs || count == 0 {
                        return None;
                    }
                    *prog_slot = (id, count);
                }
            }
        } else {
            let n = usize::from(phead);
            if n > PROGRAMS_KEPT {
                return None;
            }
            let mut next_progs = Vec::with_capacity(n);
            for slot in 0..n {
                let code = get_uvar(raw)?;
                let entry = if code & 1 == 0 {
                    let &(pid, pc) = pred.programs.get(slot)?;
                    let dc = zigzag_decode(code >> 1);
                    let count = u16::try_from(i64::from(pc).checked_add(dc)?).ok()?;
                    if count == 0 {
                        return None;
                    }
                    (pid, count)
                } else {
                    let id = u16::try_from(code >> 1).ok()?;
                    let count = u16::try_from(get_uvar(raw)?).ok()?;
                    if usize::from(id) >= max_programs || count == 0 {
                        return None;
                    }
                    (id, count)
                };
                next_progs.push(entry);
            }
            pred.programs = next_progs;
        }
    }

    if !has_rows {
        pred.roster.clear();
        if let Some(out) = emit_rows.as_mut() {
            out.clear();
        }
        return src.frame_done().then_some(());
    }

    step_roster(
        src.roster(),
        roster_same,
        &mut pred.roster,
        &mut pred.proc_scratch.roster,
        max_ids,
    )?;

    let row_count = pred.roster.len();
    // Taken out of `pred` for the loop below; a malformed frame drops it.
    let mut row_mask = std::mem::take(&mut pred.proc_scratch.row_mask);
    get_bitmask(src.row_mask(), row_count, &mut row_mask)?;

    if let Some(out) = emit_rows.as_mut() {
        out.clear();
        out.reserve(row_count);
    }
    for idx_in_frame in 0..row_count {
        let id_u32 = pred.roster[idx_in_frame];
        let id = id_u32 as usize;
        if id >= max_ids {
            return None;
        }
        let row_changed = row_mask[idx_in_frame / 8] & (1 << (idx_in_frame % 8)) != 0;
        let known_slot = pred.get_slot_idx(id_u32);
        if !row_changed && let Some(slot_idx) = known_slot {
            pred.touch_unchanged_slot(slot_idx, has_net, has_gpu_counts);
            if let Some(out) = emit_rows.as_mut() {
                out.push((id, pred.slot_metrics(slot_idx)));
            }
            continue;
        }
        let prev_slot = known_slot.filter(|&slot_idx| slot_idx < pred.proc_slots.len());
        // Taken, not cloned (its GPU shares are boxed): `set_proc_at` puts
        // the new state back, and a frame that fails to decode ends the
        // chunk's process rows with this predictor.
        let (mut state, nz, first_seen) = match prev_slot {
            Some(slot_idx) => (
                std::mem::take(&mut pred.proc_slots[slot_idx]),
                pred.proc_nz_slots
                    .get(slot_idx)
                    .copied()
                    .unwrap_or_default(),
                false,
            ),
            None => (
                initial_proc_baseline(pred, has_disk, has_net, has_gpu_counts),
                ProcNzState::default(),
                true,
            ),
        };
        // The metrics of the instance's previous state, when kept: their
        // values stand in for dequantizing its old codes again below.
        let prev_m = prev_slot.and_then(|s| pred.cached_metrics.get(s).copied().flatten());
        // Only the scalar fields of the baseline are read below.
        let baseline = ProcState {
            gpu_shares: None,
            ..state
        };
        let mut shares_changed = false;

        if row_changed {
            let fmask = src.row(id_u32)?;

            if fmask & (1 << 0) != 0 {
                state.cpu_q = u32_q_from_code(
                    src.field_code(0)?,
                    nz_base(baseline.cpu_q, nz.cpu_q, PROC_PCT_ZERO_ANCHOR),
                )?;
            }
            if fmask & (1 << 1) != 0 {
                state.mem_q = u32_q_from_code(
                    src.field_code(1)?,
                    nz_base(baseline.mem_q, nz.mem_q, PROC_MEM_ZERO_ANCHOR),
                )?;
            }
            let disk_ch = fmask & (1 << 4) != 0;
            if disk_ch {
                let dmode = src.field_byte(4)?;
                if dmode & !0x0f != 0 {
                    return None;
                }
                let rm = dmode & 3;
                let wm = (dmode >> 2) & 3;
                state.disk_read_q = match rm {
                    0 => state.disk_read_q,
                    1 => NONE_U32,
                    2 => 0,
                    3 => u32_q_from_code(
                        src.disk_code()?,
                        nz_base(
                            baseline.disk_read_q,
                            nz.disk_read_q,
                            PROC_BYTE_RATE_ZERO_ANCHOR,
                        ),
                    )?,
                    _ => unreachable!(),
                };
                state.disk_write_q = match wm {
                    0 => state.disk_write_q,
                    1 => NONE_U32,
                    2 => 0,
                    3 => u32_q_from_code(
                        src.disk_code()?,
                        nz_base(
                            baseline.disk_write_q,
                            nz.disk_write_q,
                            PROC_BYTE_RATE_ZERO_ANCHOR,
                        ),
                    )?,
                    _ => unreachable!(),
                };
            }
            let pred_io = predict_io_from_disk_with(
                prev_m.as_ref(),
                has_disk,
                first_seen,
                disk_ch,
                state.disk_read_q,
                state.disk_write_q,
                baseline.disk_read_q,
                baseline.disk_write_q,
                baseline.io_q,
            );
            state.io_q = if fmask & (1 << 2) != 0 {
                u32_q_from_code(
                    src.field_code(2)?,
                    nz_base(pred_io, nz.io_q, PROC_BYTE_RATE_ZERO_ANCHOR),
                )?
            } else {
                pred_io
            };
            if fmask & (1 << 3) != 0 {
                if !has_net {
                    return None;
                }
                state.net_q = u32_q_from_code(
                    src.field_code(3)?,
                    nz_base(baseline.net_q, nz.net_q, PROC_NET_RATE_ZERO_ANCHOR),
                )?;
            }
            if fmask & (1 << 5) != 0 {
                if !has_gpu_counts {
                    return None;
                }
                let old_th = (state.threads != NONE_U32).then_some(state.threads);
                let old_ha = (state.handles != NONE_U32).then_some(state.handles);
                let (th, ha) = src.counts((old_th, old_ha))?;
                let (Some(t), Some(h)) = (th, ha) else {
                    return None;
                };
                if t == NONE_U32 || h == NONE_U32 {
                    return None;
                }
                state.threads = t;
                state.handles = h;
            }
            let pred_power = predict_power_q_with(
                prev_m.as_ref(),
                first_seen,
                baseline.cpu_q,
                baseline.power_q,
                state.cpu_q,
            );
            if fmask & (1 << 6) != 0 {
                let c = src.field_code(6)?;
                state.power_q = match c {
                    0 => NONE_U32,
                    1 => 0,
                    v => {
                        let d = zigzag_decode(v - 2);
                        let bc = nz_base(pred_power, nz.power_q, PROC_POWER_ZERO_ANCHOR);
                        let bc_i = i64::from(if bc == NONE_U32 { 0 } else { bc });
                        let code = u32::try_from(bc_i.checked_add(d)?).ok()?;
                        if code == 0 || code == NONE_U32 || dequantize_proc_power(code).is_none() {
                            return None;
                        }
                        code
                    }
                };
            } else {
                state.power_q = pred_power;
            }
            if fmask & (1 << 7) != 0 {
                let gmask = src.field_byte(7)?;
                if gmask == 0 || gmask & !7 != 0 {
                    return None;
                }
                if gmask & 1 != 0 {
                    state.gpu_q = u32_q_from_code(
                        src.gpu_code()?,
                        nz_base(baseline.gpu_q, nz.gpu_q, PROC_PCT_ZERO_ANCHOR),
                    )?;
                }
                if gmask & 2 != 0 {
                    let gtag = src.gpu_byte()?;
                    state.gpu_mem_q = match gtag {
                        0 => NONE_U32,
                        1 => 0,
                        2 => u32_q_from_code(
                            src.gpu_code()?,
                            nz_base(baseline.gpu_mem_q, nz.gpu_mem_q, PROC_MEM_ZERO_ANCHOR),
                        )?,
                        _ => return None,
                    };
                }
                if gmask & 4 != 0 {
                    shares_changed = true;
                    let shead = src.share_head()?;
                    if shead == 0 {
                        state.gpu_shares = None;
                    } else {
                        let len = usize::from(shead >> 1);
                        let explicit = shead & 1 != 0;
                        if len > SHARE_ADAPTERS || (!explicit && len != 1) {
                            return None;
                        }
                        let mut sq = GpuSharesQ {
                            told: true,
                            len: len as u8,
                            items: [(0, 0); SHARE_ADAPTERS],
                        };
                        for k in 0..len {
                            let ad = u16::try_from(src.share_code()?).ok()?;
                            if sq.items[..k].iter().any(|&(prev_ad, _)| prev_ad == ad) {
                                return None;
                            }
                            sq.items[k].0 = ad;
                        }
                        if explicit {
                            for item in sq.items.iter_mut().take(len) {
                                let q = u32::try_from(src.share_code()?).ok()?;
                                // A reported idle NPU must survive alongside
                                // nonzero GPU time. Absence has no share entry.
                                if q == NONE_U32 {
                                    return None;
                                }
                                item.1 = q;
                            }
                            if len == 1 && sq.items[0].1 == state.gpu_q {
                                sq.items[0].1 = NONE_U32;
                            }
                        } else {
                            sq.items[0].1 = NONE_U32;
                        }
                        state.gpu_shares = Some(Box::new(sq));
                    }
                }
            }
        } else {
            state.power_q = predict_power_q_with(
                prev_m.as_ref(),
                first_seen,
                baseline.cpu_q,
                baseline.power_q,
                state.cpu_q,
            );
        }
        if !has_net {
            state.net_q = NONE_U32;
        }
        if !has_gpu_counts {
            state.threads = NONE_U32;
            state.handles = NONE_U32;
        }
        match emit_rows.as_mut() {
            Some(out) => {
                let m = match &prev_m {
                    Some(pm) => state.metrics_since(pm, &baseline, shares_changed),
                    None => state.to_metrics(),
                };
                pred.set_proc_at(id_u32, prev_slot, state, Some(m));
                out.push((id, m));
            }
            None => {
                pred.set_proc_at(id_u32, prev_slot, state, None);
            }
        }
    }
    pred.proc_scratch.row_mask = row_mask;

    src.frame_done().then_some(())
}
