//! Process summaries of the `.roll` sidecar (`ARGR\x01`): per-process totals over a
//! quarter hour or an hour.

use super::*;

fn encode_roll_gpu_shares(shares: &GpuShares, out: &mut Vec<u8>) {
    let items: Vec<(u16, f64)> = shares.iter().collect();
    put_uvar(out, items.len() as u64);
    for (ad, sum) in items {
        put_uvar(out, u64::from(ad));
        put_roll_sum(out, sum);
    }
    put_roll_sum(out, shares.untold);
}

fn decode_roll_gpu_shares(raw: &mut &[u8]) -> Option<GpuShares> {
    let len = usize::try_from(get_uvar(raw)?).ok()?;
    if len > SHARE_ADAPTERS {
        return None;
    }
    let mut s = GpuShares::default();
    for _ in 0..len {
        let ad = u16::try_from(get_uvar(raw)?).ok()?;
        if s.iter().any(|(known, _)| known == ad) {
            return None;
        }
        let sum = get_roll_sum(raw)?;
        if sum < 0.0 {
            return None;
        }
        s.add(ad, sum);
    }
    let untold = get_roll_sum(raw)?;
    if untold < 0.0 {
        return None;
    }
    s.untold = untold;
    Some(s)
}

/// `v` (positive) as a whole number of `step`s, if it is one (to rounding error).
#[inline]
fn steps_on_roll_grid(v: f64, step: f64) -> Option<u64> {
    let q = (v / step).round_ties_even();
    (q >= 1.0 && q < ((1u64 << 35) as f64) && (q * step - v).abs() <= v * 1e-12 + 1e-9)
        .then_some(q as u64)
}

/// A sum as a whole number of `step`s (odd head), or `put_roll_sum`'s bytes after their
/// length (even head); `0` for none.
#[inline]
fn put_roll_grid_sum(out: &mut Vec<u8>, v: f64, step: f64) {
    if !v.is_finite() || v <= 0.0 {
        out.push(0);
        return;
    }
    if let Some(qi) = steps_on_roll_grid(v, step) {
        put_uvar(out, (qi << 1) | 1);
        return;
    }
    let mut tmp = Vec::with_capacity(8);
    put_roll_sum(&mut tmp, v);
    put_uvar(out, (tmp.len() as u64) << 1);
    out.extend_from_slice(&tmp);
}

#[inline]
fn get_roll_grid_sum(raw: &mut &[u8], step: f64) -> Option<f64> {
    let head = get_uvar(raw)?;
    if head == 0 {
        return Some(0.0);
    }
    if head & 1 == 1 {
        return Some(((head >> 1) as f64) * step);
    }
    let len = usize::try_from(head >> 1).ok()?;
    if len == 0 || len > 10 {
        return None;
    }
    let (mut sub, rest) = raw.split_at_checked(len)?;
    *raw = rest;
    let v = get_roll_sum(&mut sub)?;
    sub.is_empty().then_some(v)
}

/// A disk read or write sum as `put_roll_grid_sum(.., 1000.0)` stores it.
#[inline]
fn canonicalize_roll_byte_sum(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    match steps_on_roll_grid(v, 1000.0) {
        Some(q) => q as f64 * 1000.0,
        None => canonicalize_roll_sum(v),
    }
}

/// How a read or write sum is stored: `0` unknown, `1` zero, `2` a positive sum (stored
/// next), and its value as read back.
#[inline]
fn roll_rw_mode(v: Option<f64>) -> (u8, Option<f64>) {
    match v {
        None => (0, None),
        Some(v) if v <= 0.0 => (1, Some(0.0)),
        Some(v) => (2, Some(canonicalize_roll_byte_sum(v))),
    }
}

#[inline]
fn get_roll_rw(raw: &mut &[u8], mode: u8) -> Option<Option<f64>> {
    match mode {
        0 => Some(None),
        1 => Some(Some(0.0)),
        2 => Some(Some(get_roll_grid_sum(raw, 1000.0)?)),
        _ => None,
    }
}

pub(in crate::history) fn encode_v5_totals_iter(
    tag: u8,
    first: i64,
    end: i64,
    recorded: i64,
    count: usize,
    iter: impl IntoIterator<Item = (usize, Totals)>,
    out: &mut Vec<u8>,
) {
    // The rows go to Deflate a few kilobytes at a time: no copy of them is held next to the
    // compressor.
    put_v5_totals_packet(tag, first, end, recorded, out, |sink| {
        encode_v5_totals_rows(first, end, recorded, count, iter, sink)
    });
}

/// Appends a totals packet (`tag`) whose rows `rows` hands to its sink (`false`: a row could
/// not be stored, and no packet is written). The compressed rows go straight into the packet
/// in `out`; the length of the rows and the packet head are written once the rows are done,
/// into room kept for them.
pub(in crate::history) fn put_v5_totals_packet(
    tag: u8,
    first: i64,
    end: i64,
    recorded: i64,
    out: &mut Vec<u8>,
    rows: impl FnOnce(&mut dyn FnMut(&[u8])) -> bool,
) {
    let start = begin_v5_packet_in_place(out);
    out.extend_from_slice(&first.to_le_bytes());
    out.extend_from_slice(&end.to_le_bytes());
    out.extend_from_slice(&recorded.to_le_bytes());
    let raw_len_at = out.len();
    out.resize(raw_len_at + 10, 0);
    let deflate_level = if recorded <= 3 * FRAME_MS { 3 } else { 9 };
    let mut z = DeflateFeed::new(deflate_level, out);
    let mut raw_len = 0usize;
    let complete = rows(&mut |piece: &[u8]| {
        raw_len += piece.len();
        z.feed(piece);
    });
    if !complete {
        drop(z);
        out.truncate(start);
        return;
    }
    z.finish();

    let mut raw_len_uvar = Vec::with_capacity(10);
    put_uvar(&mut raw_len_uvar, raw_len as u64);
    let z_at = raw_len_at + raw_len_uvar.len();
    let z_len = out.len() - (raw_len_at + 10);
    out.copy_within(raw_len_at + 10.., z_at);
    out.truncate(z_at + z_len);
    out[raw_len_at..z_at].copy_from_slice(&raw_len_uvar);
    end_v5_packet_in_place(out, start, tag);
}

/// The rows of a totals packet before Deflate, handed to `sink` a few kilobytes at a time.
/// `false` when a row cannot be stored (the packet is then left out).
pub(in crate::history) fn encode_v5_totals_rows(
    first: i64,
    end: i64,
    recorded: i64,
    count: usize,
    iter: impl IntoIterator<Item = (usize, Totals)>,
    sink: &mut dyn FnMut(&[u8]),
) -> bool {
    const PIECE: usize = 8 * 1024;
    let mut raw = Vec::with_capacity(PIECE + 512);
    put_uvar(&mut raw, count as u64);
    let last_standard = end.saturating_sub(FRAME_MS);
    let mut prev_id = 0usize;

    for (k, (id, t)) in iter.into_iter().enumerate() {
        if raw.len() >= PIECE {
            sink(&raw);
            raw.clear();
        }
        let id_delta = if k == 0 { id } else { id - prev_id - 1 };
        let told = t.gpu_shares.told(t.gpu);
        put_uvar(&mut raw, ((id_delta as u64) << 1) | u64::from(told));
        prev_id = id;

        let full_window = t.first == first && t.last == last_standard && t.seen == recorded;
        let idle_zero_disk = t.seen > 0
            && t.disk_ms == t.seen
            && t.read == Some(0.0)
            && t.write == Some(0.0)
            && t.disk <= 0.0;
        let disk_all = idle_zero_disk || t.disk_ms == t.seen;
        let disk_zero = idle_zero_disk || t.disk_ms == 0;
        let power_all = t.power_ms == t.seen;
        let power_zero = t.power_ms == 0;
        let mem_q = quantize_mem_u64(t.mem);
        let mem_deq = dequantize_mem_u64(mem_q).unwrap_or(t.mem);
        let expected_mem_sum = mem_deq as f64 * t.seen as f64;
        let const_mem = (expected_mem_sum - t.mem_sum).abs() <= expected_mem_sum * 1e-9 + 1e-6;
        let net_nan = t.net.is_nan();
        let net_nonzero = !net_nan && t.net > 0.0;

        let f0 = u8::from(full_window)
            | (u8::from(disk_all) << 1)
            | (u8::from(disk_zero) << 2)
            | (u8::from(power_all) << 3)
            | (u8::from(power_zero) << 4)
            | (u8::from(const_mem) << 5)
            | (u8::from(net_nan) << 6)
            | (u8::from(net_nonzero) << 7);

        let cpu_nz = t.cpu > 0.0;
        let cpu_max_nz = t.cpu_max > 0.0;
        let gpu_nz = t.gpu > 0.0;
        let io_nz = t.io > 0.0;
        let power_nz = t.power > 0.0;
        let gpu_mem_some = t.gpu_mem.is_some();
        let counts_some = t.threads.is_some() || t.handles.is_some();
        let rw_present = !idle_zero_disk && (t.read.is_some() || t.write.is_some());

        let f1 = u8::from(cpu_nz)
            | (u8::from(cpu_max_nz) << 1)
            | (u8::from(gpu_nz) << 2)
            | (u8::from(io_nz) << 3)
            | (u8::from(power_nz) << 4)
            | (u8::from(gpu_mem_some) << 5)
            | (u8::from(counts_some) << 6)
            | (u8::from(rw_present) << 7);

        raw.push(f0);
        raw.push(f1);

        if !full_window {
            put_uvar(&mut raw, (t.first - first) as u64);
            put_uvar(&mut raw, (t.last - t.first) as u64);
            put_uvar(&mut raw, t.seen as u64);
        }
        if !disk_all && !disk_zero {
            put_uvar(&mut raw, t.disk_ms as u64);
        }
        if !power_all && !power_zero {
            put_uvar(&mut raw, t.power_ms as u64);
        }

        put_u32_q_delta(&mut raw, mem_q, PROC_MEM_ZERO_ANCHOR);
        if gpu_mem_some {
            put_u32_q_delta(
                &mut raw,
                quantize_mem_u64(t.gpu_mem.unwrap()),
                PROC_MEM_ZERO_ANCHOR,
            );
        }
        if counts_some {
            put_uvar(&mut raw, t.threads.map_or(0, |v| u64::from(v) + 1));
            put_uvar(&mut raw, t.handles.map_or(0, |v| u64::from(v) + 1));
        }

        if cpu_nz {
            put_roll_grid_sum(&mut raw, t.cpu, 50.0);
        }
        if cpu_max_nz {
            put_u32_q_delta(&mut raw, quantize_pct(t.cpu_max), PROC_PCT_ZERO_ANCHOR);
        }
        if gpu_nz {
            put_roll_grid_sum(&mut raw, t.gpu, 50.0);
        }
        if !const_mem {
            let max_sum = mem_deq as f64 * t.seen as f64;
            let deficit = (max_sum - t.mem_sum).max(0.0);
            if (max_sum - deficit - t.mem_sum).abs() <= max_sum * 1e-12 + 1e-6 {
                raw.push(1);
                put_roll_grid_sum(&mut raw, deficit, 4096.0 * 5000.0);
            } else {
                raw.push(0);
                put_roll_sum(&mut raw, t.mem_sum);
            }
        }
        if io_nz {
            put_roll_grid_sum(&mut raw, t.io, 1000.0);
        }
        if net_nonzero {
            put_roll_grid_sum(&mut raw, t.net, 1000.0);
        }
        if power_nz {
            put_roll_grid_sum(&mut raw, t.power, 5.0);
        }
        if rw_present {
            let (rm, r_c) = roll_rw_mode(t.read);
            let (wm, w_c) = roll_rw_mode(t.write);
            let expected_disk = match (r_c, w_c) {
                (Some(rv), Some(wv)) => rv + wv,
                _ => 0.0,
            };
            let disk_explicit = (t.disk - expected_disk).abs() > expected_disk * 1e-6 + 1e-3;
            raw.push(rm | (wm << 2) | (u8::from(disk_explicit) << 4));
            if rm == 2 {
                put_roll_grid_sum(&mut raw, t.read.unwrap(), 1000.0);
            }
            if wm == 2 {
                put_roll_grid_sum(&mut raw, t.write.unwrap(), 1000.0);
            }
            if disk_explicit {
                put_roll_grid_sum(&mut raw, t.disk, 1000.0);
            }
        } else if t.disk > 0.0 {
            return false;
        }
        if told {
            encode_roll_gpu_shares(&t.gpu_shares, &mut raw);
        }
    }
    sink(&raw);
    true
}

pub(in crate::history) fn decode_v5_roll_header_tagged<'a>(
    tag: u8,
    p: &'a [u8],
    idx: &Index,
) -> Option<(i64, i64, i64, &'a [u8])> {
    let window_ms = match tag {
        1 => ROLL_MS,
        2 => HOUR_ROLL_MS,
        _ => return None,
    };
    let (hdr, comp) = p.split_at_checked(24)?;
    let first = i64::from_le_bytes(hdr[0..8].try_into().ok()?);
    let end = i64::from_le_bytes(hdr[8..16].try_into().ok()?);
    let recorded = i64::from_le_bytes(hdr[16..24].try_into().ok()?);
    if idx.disordered
        || first.div_euclid(DAY_MS) != idx.day
        || end <= first
        || first.div_euclid(window_ms) != (end - 1).div_euclid(window_ms)
        || !(1..=end.checked_sub(first)?).contains(&recorded)
        || first < idx.first?.ts
        || end > idx.last?.ts.checked_add(idx.last?.span)?
        || !idx.contains_frame_ms(first.rem_euclid(DAY_MS) as u32)
    {
        return None;
    }
    Some((first, end, recorded, comp))
}

pub(in crate::history) fn visit_v5_roll_rows_buf(
    first: i64,
    end: i64,
    recorded: i64,
    mut comp: &[u8],
    max_ids: usize,
    lz_buf: &mut Vec<u8>,
    mut visit: impl FnMut(usize, Totals),
) -> Option<()> {
    let raw_len = usize::try_from(get_uvar(&mut comp)?).ok()?;
    if raw_len == 0 || raw_len > (16 << 20) {
        return None;
    }
    // Into the caller's buffer, which is kept across the rolls of a query.
    if !lz::deflate_decompress_into_bounded(comp, raw_len, lz_buf) || lz_buf.len() != raw_len {
        return None;
    }
    let mut raw = lz_buf.as_slice();
    let count = usize::try_from(get_uvar(&mut raw)?).ok()?;
    if count > max_ids {
        return None;
    }
    let last_standard = end.saturating_sub(FRAME_MS);
    let mut prev_id = 0usize;

    for k in 0..count {
        let head = usize::try_from(get_uvar(&mut raw)?).ok()?;
        let told = head & 1 != 0;
        let id_delta = head >> 1;
        let id = if k == 0 {
            id_delta
        } else {
            prev_id.checked_add(id_delta)?.checked_add(1)?
        };
        if id >= max_ids {
            return None;
        }
        prev_id = id;

        let (flags, tail) = raw.split_at_checked(2)?;
        raw = tail;
        let (f0, f1) = (flags[0], flags[1]);
        let idle_zero_disk = (f0 & 6) == 6;

        let (t_first, t_last, seen) = if f0 & 1 != 0 {
            (first, last_standard, recorded)
        } else {
            let df = i64::try_from(get_uvar(&mut raw)?).ok()?;
            let dl = i64::try_from(get_uvar(&mut raw)?).ok()?;
            let s = i64::try_from(get_uvar(&mut raw)?).ok()?;
            let tf = first.checked_add(df)?;
            let tl = tf.checked_add(dl)?;
            (tf, tl, s)
        };
        if !(1..=recorded).contains(&seen) || t_first < first || t_last < t_first || t_last >= end {
            return None;
        }
        let disk_ms = if f0 & 2 != 0 {
            seen
        } else if f0 & 4 != 0 {
            0
        } else {
            i64::try_from(get_uvar(&mut raw)?).ok()?
        };
        let power_ms = if f0 & 8 != 0 {
            seen
        } else if f0 & 16 != 0 {
            0
        } else {
            i64::try_from(get_uvar(&mut raw)?).ok()?
        };
        if !(0..=seen).contains(&disk_ms) || !(0..=seen).contains(&power_ms) {
            return None;
        }

        let mem_q = get_u32_q_delta(&mut raw, PROC_MEM_ZERO_ANCHOR)?;
        let mem = dequantize_mem_u64(mem_q)?;
        let gpu_mem = if f1 & 32 != 0 {
            let gq = get_u32_q_delta(&mut raw, PROC_MEM_ZERO_ANCHOR)?;
            Some(dequantize_mem_u64(gq)?)
        } else {
            None
        };
        let (threads, handles) = if f1 & 64 != 0 {
            let th = get_uvar(&mut raw)?
                .checked_sub(1)
                .map(u32::try_from)
                .transpose()
                .ok()?;
            let ha = get_uvar(&mut raw)?
                .checked_sub(1)
                .map(u32::try_from)
                .transpose()
                .ok()?;
            (th, ha)
        } else {
            (None, None)
        };

        let cpu = if f1 & 1 != 0 {
            get_roll_grid_sum(&mut raw, 50.0)?
        } else {
            0.0
        };
        let cpu_max = if f1 & 2 != 0 {
            let cq = get_u32_q_delta(&mut raw, PROC_PCT_ZERO_ANCHOR)?;
            dequantize_pct(cq)
        } else {
            0.0
        };
        let gpu = if f1 & 4 != 0 {
            get_roll_grid_sum(&mut raw, 50.0)?
        } else {
            0.0
        };
        let mem_sum = if f0 & 32 != 0 {
            mem as f64 * seen as f64
        } else {
            let (&mmode, rest) = raw.split_first()?;
            raw = rest;
            match mmode {
                0 => get_roll_sum(&mut raw)?,
                1 => {
                    let def = get_roll_grid_sum(&mut raw, 4096.0 * 5000.0)?;
                    (mem as f64 * seen as f64 - def).max(0.0)
                }
                _ => return None,
            }
        };
        let io = if f1 & 8 != 0 {
            get_roll_grid_sum(&mut raw, 1000.0)?
        } else {
            0.0
        };
        let net = if f0 & 64 != 0 {
            f64::NAN
        } else if f0 & 128 != 0 {
            get_roll_grid_sum(&mut raw, 1000.0)?
        } else {
            0.0
        };
        let net_ms = if net.is_finite() { seen } else { 0 };
        let power = if f1 & 16 != 0 {
            get_roll_grid_sum(&mut raw, 5.0)?
        } else {
            0.0
        };

        let (read, write, disk) = if f1 & 128 != 0 {
            let (&rw, tail) = raw.split_first()?;
            raw = tail;
            if rw & !0x1f != 0 {
                return None;
            }
            let r = get_roll_rw(&mut raw, rw & 3)?;
            let w = get_roll_rw(&mut raw, (rw >> 2) & 3)?;
            let d = if rw & 16 != 0 {
                get_roll_grid_sum(&mut raw, 1000.0)?
            } else {
                match (r, w) {
                    (Some(rv), Some(wv)) => rv + wv,
                    _ => 0.0,
                }
            };
            (r, w, d)
        } else if idle_zero_disk {
            (Some(0.0), Some(0.0), 0.0)
        } else {
            (None, None, 0.0)
        };

        let gpu_shares = if told {
            decode_roll_gpu_shares(&mut raw)?
        } else {
            GpuShares::untold(gpu)
        };

        visit(
            id,
            Totals {
                first: t_first,
                last: t_last,
                seen,
                cpu,
                gpu,
                gpu_shares,
                cpu_max,
                mem,
                mem_sum,
                io,
                net,
                net_ms,
                read,
                write,
                disk,
                disk_ms,
                gpu_mem,
                power,
                power_ms,
                threads,
                handles,
            },
        );
    }

    raw.is_empty().then_some(())
}
