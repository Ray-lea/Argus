//! Segment header layout parser and columnar metric encoders/decoders for Process Watch v2.

use super::{
    super::{WatchState, chunks::PRESENT_MASK, store::Entry},
    FLAG_CONTIG_SEQ, FLAG_SINGLE_RUN, FLAG_UNIFORM_STATE_PRESENT, FLAG_UNIFORM_TS, SEG_POINTS,
    byte_to_state,
};
use crate::history::quant::{
    get_svar, get_u64_mem_delta, get_uvar, put_svar, put_u64_mem_delta, put_uvar, zigzag_decode,
    zigzag_encode,
};

/// Parsed layout offsets into `WatchSegment::data` (computed on stack with zero heap allocations).
pub(super) struct SegmentLayout {
    pub count: usize,
    pub flags: u8,
    pub last_state: WatchState,
    pub common_present: u16,
    pub first_seq: u64,
    pub last_seq: u64,
    pub first_ts: i64,
    pub last_ts: i64,
    pub single_run: Option<(u32, i64)>,
    pub runs_offset: usize,
    pub num_runs: usize,
    pub run_idx_offset: usize,
    pub seq_offset: usize,
    pub ts_offset: usize,
    pub state_offset: usize,
    pub col_ranges: [(u16, u16); 15],
}

pub(super) fn parse_layout(data: &[u8]) -> Option<SegmentLayout> {
    if data.len() < 22 || data.len() > usize::from(u16::MAX) {
        return None;
    }
    let flags = data[0];
    if flags & !0x0F != 0 {
        return None;
    }
    let count = usize::from(data[1]) + 1;
    if count > SEG_POINTS {
        return None;
    }
    let last_state = byte_to_state(data[2])?;
    let common_present = u16::from_le_bytes([data[3], data[4]]);
    if common_present & !PRESENT_MASK != 0 {
        return None;
    }
    if (flags & FLAG_UNIFORM_STATE_PRESENT != 0)
        && last_state != WatchState::Recording
        && common_present != 0
    {
        return None;
    }

    let mut cur = &data[5..];
    let first_seq = get_uvar(&mut cur)?;
    if first_seq == 0 {
        return None;
    }
    let (ts_bytes, rest) = cur.split_at_checked(16)?;
    let first_ts = i64::from_le_bytes(ts_bytes[0..8].try_into().ok()?);
    let last_ts = i64::from_le_bytes(ts_bytes[8..16].try_into().ok()?);
    if first_ts <= 0 || last_ts < first_ts {
        return None;
    }
    cur = rest;

    let mut single_run = None;
    let mut runs_offset = 0usize;
    let mut num_runs = 1usize;
    let mut run_idx_offset = 0usize;
    if flags & FLAG_SINGLE_RUN != 0 {
        let pid = u32::try_from(get_uvar(&mut cur)?).ok()?;
        let (cb, r) = cur.split_at_checked(8)?;
        let created = i64::from_le_bytes(cb.try_into().ok()?);
        if pid == 0 || created <= 0 {
            return None;
        }
        single_run = Some((pid, created));
        cur = r;
    } else {
        let (&nr_m1, r) = cur.split_first()?;
        num_runs = usize::from(nr_m1) + 1;
        if !(2..=count).contains(&num_runs) {
            return None;
        }
        cur = r;
        runs_offset = data.len() - cur.len();
        for _ in 0..num_runs {
            let pid = u32::try_from(get_uvar(&mut cur)?).ok()?;
            let (cb, r2) = cur.split_at_checked(8)?;
            let created = i64::from_le_bytes(cb.try_into().ok()?);
            if pid == 0 || created <= 0 {
                return None;
            }
            cur = r2;
        }
        run_idx_offset = data.len() - cur.len();
        let (idxs, r2) = cur.split_at_checked(count)?;
        if idxs.iter().any(|&idx| usize::from(idx) >= num_runs) {
            return None;
        }
        cur = r2;
    }

    let seq_offset = data.len() - cur.len();
    let mut last_seq = first_seq;
    if flags & FLAG_CONTIG_SEQ != 0 {
        last_seq = first_seq.checked_add((count - 1) as u64)?;
    } else {
        for _ in 1..count {
            let d = get_uvar(&mut cur)?;
            if d == 0 {
                return None;
            }
            last_seq = last_seq.checked_add(d)?;
        }
    }

    let ts_offset = data.len() - cur.len();
    if flags & FLAG_UNIFORM_TS == 0 && count > 2 {
        for _ in 1..count - 1 {
            let (&b, r) = cur.split_first()?;
            cur = r;
            if b == 0x80 {
                let _ = get_svar(&mut cur)?;
            }
        }
    }

    let state_offset = data.len() - cur.len();
    if flags & FLAG_UNIFORM_STATE_PRESENT == 0 {
        for _ in 0..count {
            let (&b, r) = cur.split_first()?;
            cur = r;
            let _ = byte_to_state(b & 7)?;
            if b & 0x08 == 0 {
                let (_, r2) = cur.split_at_checked(2)?;
                cur = r2;
            }
        }
    }

    let mut col_ranges = [(0u16, 0u16); 15];
    let active_cols = common_present.count_ones() as usize;
    if active_cols > 0 {
        let mut lens = [0usize; 15];
        let mut sum_prev = 0usize;
        for slot in &mut lens[..active_cols - 1] {
            let l = usize::try_from(get_uvar(&mut cur)?).ok()?;
            sum_prev = sum_prev.checked_add(l)?;
            *slot = l;
        }
        if sum_prev > cur.len() {
            return None;
        }
        lens[active_cols - 1] = cur.len() - sum_prev;
        let mut pos = data.len() - cur.len();
        let mut active_idx = 0usize;
        for (bit, range) in col_ranges.iter_mut().enumerate() {
            if common_present & (1 << bit) != 0 {
                let end = pos + lens[active_idx];
                *range = (pos as u16, end as u16);
                pos = end;
                active_idx += 1;
            }
        }
    } else if !cur.is_empty() {
        return None;
    }

    Some(SegmentLayout {
        count,
        flags,
        last_state,
        common_present,
        first_seq,
        last_seq,
        first_ts,
        last_ts,
        single_run,
        runs_offset,
        num_runs,
        run_idx_offset,
        seq_offset,
        ts_offset,
        state_offset,
        col_ranges,
    })
}

pub(super) fn decode_seqs(
    data: &[u8],
    layout: &SegmentLayout,
    out: &mut [u64; SEG_POINTS],
) -> Option<()> {
    if layout.flags & FLAG_CONTIG_SEQ != 0 {
        for (i, slot) in out[..layout.count].iter_mut().enumerate() {
            *slot = layout.first_seq + i as u64;
        }
    } else {
        out[0] = layout.first_seq;
        let mut cur = &data[layout.seq_offset..];
        for i in 1..layout.count {
            let d = get_uvar(&mut cur)?;
            out[i] = out[i - 1].checked_add(d)?;
        }
    }
    Some(())
}

pub(super) fn decode_runs(
    data: &[u8],
    layout: &SegmentLayout,
    pids: &mut [u32; SEG_POINTS],
    createds: &mut [i64; SEG_POINTS],
) -> Option<()> {
    if let Some((pid, created)) = layout.single_run {
        pids[..layout.count].fill(pid);
        createds[..layout.count].fill(created);
        return Some(());
    }
    let mut runs = [(0u32, 0i64); SEG_POINTS];
    let mut cur = &data[layout.runs_offset..];
    for slot in &mut runs[..layout.num_runs] {
        let pid = u32::try_from(get_uvar(&mut cur)?).ok()?;
        let (cb, r) = cur.split_at_checked(8)?;
        let created = i64::from_le_bytes(cb.try_into().ok()?);
        *slot = (pid, created);
        cur = r;
    }
    let idxs = &data[layout.run_idx_offset..layout.run_idx_offset + layout.count];
    for (i, &idx) in idxs.iter().enumerate() {
        let (pid, created) = runs[usize::from(idx)];
        pids[i] = pid;
        createds[i] = created;
    }
    Some(())
}

pub(super) fn decode_timestamps(
    data: &[u8],
    layout: &SegmentLayout,
    out: &mut [i64; SEG_POINTS],
) -> Option<()> {
    let count = layout.count;
    out[0] = layout.first_ts;
    if count == 1 {
        return (layout.last_ts == layout.first_ts).then_some(());
    }
    let median_dt = (layout.last_ts - layout.first_ts) / ((count - 1) as i64);
    if layout.flags & FLAG_UNIFORM_TS != 0 {
        for (i, slot) in out.iter_mut().enumerate().take(count - 1).skip(1) {
            *slot = layout
                .first_ts
                .checked_add(median_dt.checked_mul(i as i64)?)?;
        }
        out[count - 1] = layout.last_ts;
        return (out[count - 1] >= out[count - 2]).then_some(());
    }
    let mut cur = &data[layout.ts_offset..];
    for i in 1..count - 1 {
        let (&b, r) = cur.split_first()?;
        cur = r;
        let residual = if b == 0x80 {
            get_svar(&mut cur)?
        } else {
            i64::from(b as i8)
        };
        let dt = median_dt.checked_add(residual)?;
        if dt < 0 {
            return None;
        }
        out[i] = out[i - 1].checked_add(dt)?;
    }
    out[count - 1] = layout.last_ts;
    (out[count - 1] >= out[count - 2]).then_some(())
}

pub(super) fn decode_states_presents(
    data: &[u8],
    layout: &SegmentLayout,
    states: &mut [WatchState; SEG_POINTS],
    presents: &mut [u16; SEG_POINTS],
) -> Option<()> {
    let count = layout.count;
    if layout.flags & FLAG_UNIFORM_STATE_PRESENT != 0 {
        states[..count].fill(layout.last_state);
        presents[..count].fill(layout.common_present);
        return Some(());
    }
    let mut cur = &data[layout.state_offset..];
    let mut prev_present = layout.common_present;
    for i in 0..count {
        let (&b, r) = cur.split_first()?;
        cur = r;
        let st = byte_to_state(b & 7)?;
        let pres = if b & 0x08 != 0 {
            prev_present
        } else {
            let (pb, r2) = cur.split_at_checked(2)?;
            cur = r2;
            let p = u16::from_le_bytes([pb[0], pb[1]]);
            if p & !layout.common_present != 0 {
                return None;
            }
            prev_present = p;
            p
        };
        if st != WatchState::Recording && pres != 0 {
            return None;
        }
        states[i] = st;
        presents[i] = pres;
    }
    (states[count - 1] == layout.last_state).then_some(())
}

pub(super) fn encode_metric_column(
    bit: u16,
    entries: &[Entry],
    common_present: u16,
    out: &mut Vec<u8>,
) {
    let use_mem_anchor = matches!(bit, 1 | 2) && (common_present & 1 != 0);
    match bit {
        0 | 1 | 2 | 5 => {
            let mut vals = [0u64; SEG_POINTS];
            let mut anchors = [0u64; SEG_POINTS];
            let mut n = 0usize;
            for e in entries {
                if e.point.present & (1 << bit) != 0 {
                    vals[n] = match bit {
                        0 => e.point.memory,
                        1 => e.point.commit,
                        2 => e.point.working_set,
                        5 => e.point.gpu_memory,
                        _ => unreachable!(),
                    };
                    anchors[n] = if use_mem_anchor && (e.point.present & 1 != 0) {
                        e.point.memory
                    } else {
                        0
                    };
                    n += 1;
                }
            }
            encode_mem_col(&vals[..n], &anchors[..n], out);
        }
        3 | 4 | 14 => {
            let mut vals = [0.0f32; SEG_POINTS];
            let mut n = 0usize;
            for e in entries {
                if e.point.present & (1 << bit) != 0 {
                    vals[n] = match bit {
                        3 => e.point.cpu,
                        4 => e.point.gpu,
                        _ => e.point.npu,
                    };
                    n += 1;
                }
            }
            encode_pct_col(&vals[..n], out);
        }
        6..=11 => {
            let mut vals = [0u64; SEG_POINTS];
            let mut n = 0usize;
            for e in entries {
                if e.point.present & (1 << bit) != 0 {
                    vals[n] = match bit {
                        6 => e.point.disk_read,
                        7 => e.point.disk_write,
                        8 => e.point.io_read,
                        9 => e.point.io_write,
                        10 => e.point.net_received,
                        11 => e.point.net_sent,
                        _ => unreachable!(),
                    };
                    n += 1;
                }
            }
            encode_rate_col(&vals[..n], out);
        }
        12 | 13 => {
            let mut vals = [0u32; SEG_POINTS];
            let mut n = 0usize;
            for e in entries {
                if e.point.present & (1 << bit) != 0 {
                    vals[n] = if bit == 12 {
                        e.point.threads
                    } else {
                        e.point.handles
                    };
                    n += 1;
                }
            }
            encode_count_col(&vals[..n], out);
        }
        _ => unreachable!(),
    }
}

fn encode_mem_col(vals: &[u64], anchors: &[u64], out: &mut Vec<u8>) {
    debug_assert!(!vals.is_empty());
    let n = vals.len();
    let first_rel = (vals[0] as i128) - (anchors[0] as i128);
    let mut changed = [0u8; 16];
    let mut any_changed = false;
    let mut prev_rel = first_rel;
    for k in 1..n {
        let rel = (vals[k] as i128) - (anchors[k] as i128);
        if rel != prev_rel {
            changed[k / 8] |= 1 << (k % 8);
            any_changed = true;
            prev_rel = rel;
        }
    }
    if !any_changed {
        out.push(0);
        put_u64_mem_delta(out, vals[0], anchors[0]);
        return;
    }
    out.push(1);
    let bm_bytes = n.div_ceil(8);
    out.extend_from_slice(&changed[..bm_bytes]);
    put_u64_mem_delta(out, vals[0], anchors[0]);
    prev_rel = first_rel;
    for k in 1..n {
        if changed[k / 8] & (1 << (k % 8)) == 0 {
            continue;
        }
        let val = vals[k];
        let rel = (val as i128) - (anchors[k] as i128);
        if val == 0 {
            out.push(0);
        } else {
            let delta = rel - prev_rel;
            if delta % 4096 == 0
                && let Ok(dp) = i64::try_from(delta / 4096)
                && let Some(code) = zigzag_encode(dp)
                    .checked_mul(2)
                    .and_then(|c| c.checked_add(1))
            {
                put_uvar(out, code);
            } else if let Ok(db) = i64::try_from(delta) {
                out.push(2);
                put_svar(out, db);
            } else {
                out.push(4);
                put_uvar(out, val);
            }
        }
        prev_rel = rel;
    }
}

pub(super) fn decode_mem_col(
    mut raw: &[u8],
    bit: u16,
    presents: &[u16],
    anchors: &[u64; SEG_POINTS],
    out: &mut [u64; SEG_POINTS],
) -> Option<()> {
    let (&mode, rest) = raw.split_first()?;
    raw = rest;
    let mut idxs = [0usize; SEG_POINTS];
    let mut n = 0usize;
    for (i, &p) in presents.iter().enumerate() {
        if p & (1 << bit) != 0 {
            idxs[n] = i;
            n += 1;
        }
    }
    if n == 0 {
        return raw.is_empty().then_some(());
    }
    match mode {
        0 => {
            let i0 = idxs[0];
            let v0 = get_u64_mem_delta(&mut raw, anchors[i0])?;
            if !raw.is_empty() {
                return None;
            }
            let rel0 = (v0 as i128) - (anchors[i0] as i128);
            out[i0] = v0;
            for &i in &idxs[1..n] {
                out[i] = u64::try_from(rel0.checked_add(anchors[i] as i128)?).ok()?;
            }
            Some(())
        }
        1 => {
            let bm_bytes = n.div_ceil(8);
            let (bm, r) = raw.split_at_checked(bm_bytes)?;
            raw = r;
            let i0 = idxs[0];
            let v0 = get_u64_mem_delta(&mut raw, anchors[i0])?;
            out[i0] = v0;
            let mut prev_rel = (v0 as i128) - (anchors[i0] as i128);
            for (k, &i) in idxs[..n].iter().enumerate().skip(1) {
                if bm[k / 8] & (1 << (k % 8)) == 0 {
                    out[i] = u64::try_from(prev_rel.checked_add(anchors[i] as i128)?).ok()?;
                    continue;
                }
                let code = get_uvar(&mut raw)?;
                let val = if code == 0 {
                    0
                } else if code & 1 == 1 {
                    let dp = i128::from(zigzag_decode(code >> 1));
                    let rel = prev_rel.checked_add(dp.checked_mul(4096)?)?;
                    u64::try_from(rel.checked_add(anchors[i] as i128)?).ok()?
                } else if code == 2 {
                    let db = i128::from(get_svar(&mut raw)?);
                    let rel = prev_rel.checked_add(db)?;
                    u64::try_from(rel.checked_add(anchors[i] as i128)?).ok()?
                } else if code == 4 {
                    get_uvar(&mut raw)?
                } else {
                    return None;
                };
                out[i] = val;
                prev_rel = (val as i128) - (anchors[i] as i128);
            }
            raw.is_empty().then_some(())
        }
        _ => None,
    }
}

fn encode_count_col(vals: &[u32], out: &mut Vec<u8>) {
    debug_assert!(!vals.is_empty());
    let n = vals.len();
    let mut changed = [0u8; 16];
    let mut any_changed = false;
    for k in 1..n {
        if vals[k] != vals[k - 1] {
            changed[k / 8] |= 1 << (k % 8);
            any_changed = true;
        }
    }
    if !any_changed {
        out.push(0);
        put_uvar(out, u64::from(vals[0]));
        return;
    }
    out.push(1);
    let bm_bytes = n.div_ceil(8);
    out.extend_from_slice(&changed[..bm_bytes]);
    put_uvar(out, u64::from(vals[0]));
    for k in 1..n {
        if changed[k / 8] & (1 << (k % 8)) != 0 {
            put_svar(out, i64::from(vals[k]) - i64::from(vals[k - 1]));
        }
    }
}

pub(super) fn decode_count_col(
    mut raw: &[u8],
    bit: u16,
    presents: &[u16],
    out: &mut [u32; SEG_POINTS],
) -> Option<()> {
    let (&mode, rest) = raw.split_first()?;
    raw = rest;
    let mut idxs = [0usize; SEG_POINTS];
    let mut n = 0usize;
    for (i, &p) in presents.iter().enumerate() {
        if p & (1 << bit) != 0 {
            idxs[n] = i;
            n += 1;
        }
    }
    if n == 0 {
        return raw.is_empty().then_some(());
    }
    match mode {
        0 => {
            let v0 = u32::try_from(get_uvar(&mut raw)?).ok()?;
            if !raw.is_empty() {
                return None;
            }
            for &i in &idxs[..n] {
                out[i] = v0;
            }
            Some(())
        }
        1 => {
            let bm_bytes = n.div_ceil(8);
            let (bm, r) = raw.split_at_checked(bm_bytes)?;
            raw = r;
            let mut prev = u32::try_from(get_uvar(&mut raw)?).ok()?;
            out[idxs[0]] = prev;
            for (k, &i) in idxs[..n].iter().enumerate().skip(1) {
                if bm[k / 8] & (1 << (k % 8)) != 0 {
                    let next = i64::from(prev).checked_add(get_svar(&mut raw)?)?;
                    prev = u32::try_from(next).ok()?;
                }
                out[i] = prev;
            }
            raw.is_empty().then_some(())
        }
        _ => None,
    }
}

fn put_pct_item(out: &mut Vec<u8>, v: f32) {
    if v <= 163.835 {
        let q = ((f64::from(v) * 400.0).round_ties_even() as u16).clamp(1, 65534);
        out.extend_from_slice(&q.to_le_bytes());
    } else if v <= 10_000.0 {
        let q32 = ((f64::from(v) * 400.0).round_ties_even() as u64).max(1);
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        put_uvar(out, q32);
    } else {
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        put_uvar(out, 0);
        out.extend_from_slice(&v.to_le_bytes());
    }
}

fn get_pct_item(raw: &mut &[u8]) -> Option<f32> {
    let (b, r) = raw.split_at_checked(2)?;
    *raw = r;
    let q = u16::from_le_bytes([b[0], b[1]]);
    if q == 0 {
        return None;
    }
    if q < 0xFFFF {
        return Some(((f64::from(q)) / 400.0) as f32);
    }
    let q32 = get_uvar(raw)?;
    if q32 == 0 {
        let (fb, r2) = raw.split_at_checked(4)?;
        *raw = r2;
        let v = f32::from_le_bytes(fb.try_into().ok()?);
        (v.is_finite() && v > 0.0).then_some(v)
    } else {
        let v = ((q32 as f64) / 400.0) as f32;
        (v.is_finite() && v > 0.0).then_some(v)
    }
}

fn encode_pct_col(vals: &[f32], out: &mut Vec<u8>) {
    debug_assert!(!vals.is_empty());
    let n = vals.len();
    if vals.iter().all(|&v| v == 0.0) {
        out.push(0);
        return;
    }
    let first_bits = vals[0].to_bits();
    if vals[0] > 0.0 && vals.iter().all(|v| v.to_bits() == first_bits) {
        out.push(1);
        put_pct_item(out, vals[0]);
        return;
    }
    out.push(2);
    let mut nonzero = [0u8; 16];
    for (k, &v) in vals.iter().enumerate() {
        if v > 0.0 {
            nonzero[k / 8] |= 1 << (k % 8);
        }
    }
    out.extend_from_slice(&nonzero[..n.div_ceil(8)]);
    for &v in vals {
        if v > 0.0 {
            put_pct_item(out, v);
        }
    }
}

pub(super) fn decode_pct_col(
    mut raw: &[u8],
    bit: u16,
    presents: &[u16],
    out: &mut [f32; SEG_POINTS],
) -> Option<()> {
    let (&mode, rest) = raw.split_first()?;
    raw = rest;
    let mut idxs = [0usize; SEG_POINTS];
    let mut n = 0usize;
    for (i, &p) in presents.iter().enumerate() {
        if p & (1 << bit) != 0 {
            idxs[n] = i;
            n += 1;
        }
    }
    if n == 0 {
        return raw.is_empty().then_some(());
    }
    match mode {
        0 => raw.is_empty().then_some(()),
        1 => {
            let v = get_pct_item(&mut raw)?;
            if !raw.is_empty() {
                return None;
            }
            for &i in &idxs[..n] {
                out[i] = v;
            }
            Some(())
        }
        2 => {
            let bm_bytes = n.div_ceil(8);
            let (bm, r) = raw.split_at_checked(bm_bytes)?;
            raw = r;
            for (k, &i) in idxs[..n].iter().enumerate() {
                if bm[k / 8] & (1 << (k % 8)) != 0 {
                    out[i] = get_pct_item(&mut raw)?;
                }
            }
            raw.is_empty().then_some(())
        }
        _ => None,
    }
}

fn encode_rate_col(vals: &[u64], out: &mut Vec<u8>) {
    debug_assert!(!vals.is_empty());
    let n = vals.len();
    if vals.iter().all(|&v| v == 0) {
        out.push(0);
        return;
    }
    let first = vals[0];
    if first > 0 && vals.iter().all(|&v| v == first) {
        out.push(1);
        put_uvar(out, first);
        return;
    }
    let mut nonzero = [0u8; 16];
    let mut nz_vals = [0u64; SEG_POINTS];
    let mut nz_len = 0usize;
    let mut all_pages = true;
    let mut all_small = true;
    let mut min_log_k = 64u8;
    for (k, &v) in vals.iter().enumerate() {
        if v > 0 {
            nonzero[k / 8] |= 1 << (k % 8);
            nz_vals[nz_len] = v;
            nz_len += 1;
            if !v.is_multiple_of(4096) {
                all_pages = false;
            }
            if v > 262_144 {
                all_small = false;
                let exp = (63 - v.leading_zeros()) as u8;
                if exp >= 18 && exp < min_log_k {
                    min_log_k = exp;
                }
            }
        }
    }
    let bm_bytes = n.div_ceil(8);
    if all_pages {
        out.push(2);
        out.extend_from_slice(&nonzero[..bm_bytes]);
        for &v in &nz_vals[..nz_len] {
            put_uvar(out, (v / 4096) - 1);
        }
        return;
    }
    if all_small {
        out.push(3);
        out.extend_from_slice(&nonzero[..bm_bytes]);
        put_uvar(out, nz_vals[0]);
        for w in nz_vals[..nz_len].windows(2) {
            put_svar(out, (w[1] as i64) - (w[0] as i64));
        }
        return;
    }
    let base_k = if min_log_k <= 50 { min_log_k } else { 18 };
    out.push(4);
    out.push(base_k);
    out.extend_from_slice(&nonzero[..bm_bytes]);
    for &v in &nz_vals[..nz_len] {
        let exp = (63 - v.leading_zeros()) as u8;
        if exp >= base_k && exp - base_k < 7 && exp >= 13 {
            let shift = exp - 13;
            if (v & ((1u64 << shift) - 1)) == 0 {
                let mant13 = ((v >> shift) & 0x1FFF) as u16;
                let code16 = (u16::from(exp - base_k) << 13) | mant13;
                out.extend_from_slice(&code16.to_le_bytes());
                continue;
            }
        }
        if v.is_multiple_of(4096) && (1..=4095).contains(&(v / 4096)) {
            let code16 = 0xE000u16 | ((v / 4096) as u16);
            out.extend_from_slice(&code16.to_le_bytes());
        } else if (1..=4094).contains(&v) {
            let code16 = 0xF000u16 | (v as u16);
            out.extend_from_slice(&code16.to_le_bytes());
        } else {
            out.extend_from_slice(&0xFFFFu16.to_le_bytes());
            put_uvar(out, v);
        }
    }
}

pub(super) fn decode_rate_col(
    mut raw: &[u8],
    bit: u16,
    presents: &[u16],
    out: &mut [u64; SEG_POINTS],
) -> Option<()> {
    let (&mode, rest) = raw.split_first()?;
    raw = rest;
    let mut idxs = [0usize; SEG_POINTS];
    let mut n = 0usize;
    for (i, &p) in presents.iter().enumerate() {
        if p & (1 << bit) != 0 {
            idxs[n] = i;
            n += 1;
        }
    }
    if n == 0 {
        return raw.is_empty().then_some(());
    }
    let bm_bytes = n.div_ceil(8);
    match mode {
        0 => raw.is_empty().then_some(()),
        1 => {
            let v = get_uvar(&mut raw)?;
            if v == 0 || !raw.is_empty() {
                return None;
            }
            for &i in &idxs[..n] {
                out[i] = v;
            }
            Some(())
        }
        2 => {
            let (bm, r) = raw.split_at_checked(bm_bytes)?;
            raw = r;
            for (k, &i) in idxs[..n].iter().enumerate() {
                if bm[k / 8] & (1 << (k % 8)) != 0 {
                    let pages_m1 = get_uvar(&mut raw)?;
                    out[i] = pages_m1.checked_add(1)?.checked_mul(4096)?;
                }
            }
            raw.is_empty().then_some(())
        }
        3 => {
            let (bm, r) = raw.split_at_checked(bm_bytes)?;
            raw = r;
            let mut prev = 0u64;
            let mut first = true;
            for (k, &i) in idxs[..n].iter().enumerate() {
                if bm[k / 8] & (1 << (k % 8)) != 0 {
                    if first {
                        prev = get_uvar(&mut raw)?;
                        if prev == 0 {
                            return None;
                        }
                        first = false;
                    } else {
                        let next = (prev as i128).checked_add(i128::from(get_svar(&mut raw)?))?;
                        prev = u64::try_from(next).ok()?;
                        if prev == 0 {
                            return None;
                        }
                    }
                    out[i] = prev;
                }
            }
            raw.is_empty().then_some(())
        }
        4 => {
            let (&base_k, r0) = raw.split_first()?;
            if !(13..=56).contains(&base_k) {
                return None;
            }
            let (bm, r) = r0.split_at_checked(bm_bytes)?;
            raw = r;
            for (k, &i) in idxs[..n].iter().enumerate() {
                if bm[k / 8] & (1 << (k % 8)) == 0 {
                    continue;
                }
                let (b, r2) = raw.split_at_checked(2)?;
                raw = r2;
                let code16 = u16::from_le_bytes([b[0], b[1]]);
                let v = if code16 < 0xE000 {
                    let exp = base_k + ((code16 >> 13) as u8);
                    if exp >= 64 {
                        return None;
                    }
                    (0x2000u64 | u64::from(code16 & 0x1FFF)) << (exp - 13)
                } else if (0xE001..=0xEFFF).contains(&code16) {
                    u64::from(code16 & 0x0FFF) * 4096
                } else if (0xF001..=0xFFFE).contains(&code16) {
                    u64::from(code16 & 0x0FFF)
                } else if code16 == 0xFFFF {
                    let v = get_uvar(&mut raw)?;
                    if v == 0 {
                        return None;
                    }
                    v
                } else {
                    return None;
                };
                out[i] = v;
            }
            raw.is_empty().then_some(())
        }
        _ => None,
    }
}
