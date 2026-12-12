//! Frame clocks and the system part of a frame: one token per changed channel.

use super::*;

#[inline]
fn same_bits(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

pub(in crate::history) fn put_clock_header(
    out: &mut Vec<u8>,
    keyframe: bool,
    ts: i64,
    awake: i64,
    span: i64,
    prev_ts: i64,
    prev_awake: i64,
) {
    if !keyframe && ts.checked_sub(prev_ts) == Some(FRAME_MS) && span == FRAME_MS {
        let da = awake.wrapping_sub(prev_awake);
        if da == 0 {
            out.push(252);
            return;
        }
        let dj = da.wrapping_sub(FRAME_MS);
        if (-126..=125).contains(&dj) {
            out.push((dj + 126) as u8);
            return;
        }
    }
    out.push(253);
    put_svar(out, ts.wrapping_sub(prev_ts));
    put_svar(out, awake.wrapping_sub(prev_awake));
    put_uvar(out, span as u64);
}

pub(in crate::history) fn get_clock_header(
    raw: &mut &[u8],
    keyframe: bool,
    prev_ts: i64,
    prev_awake: i64,
) -> Option<(i64, i64, i64)> {
    let (&mode, rest) = raw.split_first()?;
    *raw = rest;
    match mode {
        0..=251 if !keyframe => {
            let dj = i64::from(mode) - 126;
            Some((
                prev_ts.checked_add(FRAME_MS)?,
                prev_awake.wrapping_add(FRAME_MS).wrapping_add(dj),
                FRAME_MS,
            ))
        }
        252 if !keyframe => Some((prev_ts.checked_add(FRAME_MS)?, prev_awake, FRAME_MS)),
        253 => {
            let dt = get_svar(raw)?;
            let da = get_svar(raw)?;
            let span = i64::try_from(get_uvar(raw)?).ok()?;
            if !(1..=FRAME_MS).contains(&span) {
                return None;
            }
            Some((prev_ts.checked_add(dt)?, prev_awake.wrapping_add(da), span))
        }
        _ => None,
    }
}

/// Rounds `values` in place to what the file keeps (`plan`; memory in use stays on the
/// same side of the event thresholds as a share of the total), writes the system part of
/// the frame to `out`, one token per changed channel, and steps `pred`. Tokens of a
/// channel that comes back from zero refer to its last value other than zero.
pub(in crate::history) fn encode_sys_raw(
    out: &mut Vec<u8>,
    plan: &ChannelPlan,
    pred: &mut ChunkPredictor,
    values: &mut [f64],
) {
    let n = values.len();
    let same_len = pred.sys.len() == n && n > 0;
    if pred.sys.len() < n {
        pred.sys.resize(n, f64::NEG_INFINITY);
    }
    if pred.sys_last_nz.len() < n {
        pred.sys_last_nz.resize(n, f64::NEG_INFINITY);
    }
    let raw_mem_pair = match (plan.mem_used_idx, plan.mem_total_idx) {
        (Some(ui), Some(ti)) if ui < n && ti < n => Some((ui, values[ui], ti, values[ti])),
        _ => None,
    };
    for (i, v) in values.iter_mut().enumerate() {
        *v = canonicalize_frame(plan.kinds[i], *v);
    }
    if let Some((ui, raw_u, ti, raw_t)) = raw_mem_pair {
        values[ui] = nudge_frame_mem_used_for_thresholds(raw_u, raw_t, values[ti]);
    }

    let mask_len = n.div_ceil(8);
    let mut mask = vec![0u8; mask_len];
    let mut deltas = Vec::with_capacity(32);

    // Pass 1: Normal channels predicted against `pred.sys[i]` (falling back to `sys_last_nz[i]` after `0`/`NaN`).
    for i in 0..n {
        if plan.roles[i] != ChannelRole::Normal {
            continue;
        }
        let v = values[i];
        let prev = pred.sys[i];
        if !same_bits(v, prev) {
            mask[i / 8] |= 1 << (i % 8);
            let ref_prev = if prev == 0.0 || !prev.is_finite() {
                pred.sys_last_nz[i]
            } else {
                prev
            };
            put_frame_channel_delta(&mut deltas, plan.kinds[i], v, ref_prev);
            pred.sys[i] = v;
        }
        if v.is_finite() && v != 0.0 {
            pred.sys_last_nz[i] = v;
        }
    }
    // Pass 2: Derived totals predicted from Pass 1's current device channels.
    for i in 0..n {
        if plan.roles[i] == ChannelRole::Normal {
            continue;
        }
        let v = values[i];
        let predicted = plan.predict_derived(i, values, pred.sys[i]);
        if !same_bits(v, predicted) {
            mask[i / 8] |= 1 << (i % 8);
            let ref_prev = if predicted == 0.0 || !predicted.is_finite() {
                pred.sys_last_nz[i]
            } else {
                predicted
            };
            put_frame_channel_delta(&mut deltas, plan.kinds[i], v, ref_prev);
        }
        pred.sys[i] = v;
        if v.is_finite() && v != 0.0 {
            pred.sys_last_nz[i] = v;
        }
    }

    if same_len && deltas.is_empty() {
        return;
    }
    put_uvar(out, n as u64);
    put_bitmask(out, &mask, n);
    out.extend_from_slice(&deltas);
}

/// Updates `pred.sys[..n]` in place and returns `&pred.sys[..n]`.
pub(in crate::history) fn decode_sys_raw_in_place<'a>(
    mut raw: &[u8],
    plan: &ChannelPlan,
    pred: &'a mut ChunkPredictor,
) -> Option<&'a [f64]> {
    if raw.is_empty() {
        return (!pred.sys.is_empty() && pred.sys.len() <= plan.kinds.len())
            .then_some(pred.sys.as_slice());
    }
    let n = usize::try_from(get_uvar(&mut raw)?).ok()?;
    if n > plan.kinds.len() || n > MAX_CHANNELS {
        return None;
    }
    let mut mask = Vec::with_capacity(n.div_ceil(8));
    get_bitmask(&mut raw, n, &mut mask)?;
    decode_sys_masked_in_place(n, &mask, raw, plan, pred)
}

/// `decode_sys_raw_in_place` for a record already split into its channel
/// count `n`, change mask and channel tokens.
pub(super) fn decode_sys_masked_in_place<'a>(
    n: usize,
    mask: &[u8],
    mut raw: &[u8],
    plan: &ChannelPlan,
    pred: &'a mut ChunkPredictor,
) -> Option<&'a [f64]> {
    if n > plan.kinds.len() || n > MAX_CHANNELS || mask.len() < n.div_ceil(8) {
        return None;
    }
    if pred.sys.len() < n {
        pred.sys.resize(n, f64::NEG_INFINITY);
    }
    if pred.sys_last_nz.len() < n {
        pred.sys_last_nz.resize(n, f64::NEG_INFINITY);
    }

    // Pass 1: Normal channels.
    for i in 0..n {
        if plan.roles[i] != ChannelRole::Normal {
            continue;
        }
        if mask[i / 8] & (1 << (i % 8)) != 0 {
            let prev = pred.sys[i];
            let ref_prev = if prev == 0.0 || !prev.is_finite() {
                pred.sys_last_nz[i]
            } else {
                prev
            };
            pred.sys[i] = get_frame_channel_delta(&mut raw, plan.kinds[i], ref_prev)?;
        }
        let v = pred.sys[i];
        if v.is_finite() && v != 0.0 {
            pred.sys_last_nz[i] = v;
        }
    }
    // Pass 2: Derived totals.
    for i in 0..n {
        if plan.roles[i] == ChannelRole::Normal {
            continue;
        }
        let predicted = plan.predict_derived(i, &pred.sys[..n], pred.sys[i]);
        let v = if mask[i / 8] & (1 << (i % 8)) != 0 {
            let ref_prev = if predicted == 0.0 || !predicted.is_finite() {
                pred.sys_last_nz[i]
            } else {
                predicted
            };
            get_frame_channel_delta(&mut raw, plan.kinds[i], ref_prev)?
        } else {
            predicted
        };
        pred.sys[i] = v;
        if v.is_finite() && v != 0.0 {
            pred.sys_last_nz[i] = v;
        }
    }
    raw.is_empty().then_some(&pred.sys[..n])
}
