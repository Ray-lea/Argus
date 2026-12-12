//! Quarter-hour system summaries (`V5_SYS_ROLL`).

use super::*;

/// Appends the payload of a `V5_SYS_ROLL` packet for `roll` to `p`; nothing if it holds
/// no frame.
pub(in crate::history) fn encode_v5_sys_roll_raw(
    roll: &SystemRoll,
    catalog: &Catalog,
    p: &mut Vec<u8>,
) {
    if roll.count == 0 {
        return;
    }
    p.reserve(32 + roll.bands.len() * 5);
    p.extend_from_slice(&roll.start.to_le_bytes());
    p.extend_from_slice(&roll.last.to_le_bytes());
    p.extend_from_slice(&roll.peak.to_le_bytes());
    put_uvar(p, u64::from(roll.count));
    put_lossless_f64(p, roll.max);
    let bands = roll.bands.as_slice();
    put_uvar(p, bands.len() as u64);
    let mask_pos = p.len();
    let mask_len = bands.len().div_ceil(8);
    p.resize(mask_pos + mask_len, 0);
    for (i, b) in bands.iter().enumerate() {
        if b.n == 0 {
            continue;
        }
        p[mask_pos + i / 8] |= 1 << (i % 8);
        let kind = catalog
            .rows
            .get(i)
            .map_or(UnitKind::RawF32, |c| UnitKind::of_channel(&c.unit, &c.key));
        let full_n = u8::from(b.n == roll.count) << 2;
        let mul = b.low * f64::from(b.n);
        let safe_sum = if b.sum.is_finite() {
            b.sum
        } else {
            f64::MAX.copysign(b.sum)
        };
        let low_canon = canonicalize(kind, b.low).to_bits() == b.low.to_bits();
        let high_canon = canonicalize(kind, b.high).to_bits() == b.high.to_bits();
        if low_canon
            && mul.is_finite()
            && b.low.to_bits() == b.high.to_bits()
            && mul.to_bits() == safe_sum.to_bits()
        {
            p.push(full_n);
            if full_n == 0 {
                put_uvar(p, u64::from(b.n));
            }
            put_channel_delta(p, kind, b.low, f64::NEG_INFINITY);
        } else if low_canon && high_canon && !matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64)
        {
            let raw_mean = if b.sum.is_finite() {
                b.sum / f64::from(b.n)
            } else {
                b.low * 0.5 + b.high * 0.5
            };
            let mean_c = if catalog.rows.get(i).is_some_and(|c| c.key == "memUsed")
                && let Some(&ti) = catalog.by_key.get("memTotal")
                && let Some(tb) = bands.get(ti)
                && tb.n > 0
            {
                let raw_t = tb.sum / f64::from(tb.n);
                let canon_t = canonicalize(UnitKind::ExactF64, raw_t);
                nudge_mem_used_for_thresholds(raw_mean, raw_t, canon_t).clamp(b.low, b.high)
            } else {
                canonicalize(kind, raw_mean).clamp(b.low, b.high)
            };
            if (mean_c * f64::from(b.n)).is_finite() {
                p.push(full_n | 1);
                if full_n == 0 {
                    put_uvar(p, u64::from(b.n));
                }
                put_channel_delta(p, kind, b.low, f64::NEG_INFINITY);
                put_channel_delta(p, kind, b.high, b.low);
                put_channel_delta(p, kind, mean_c, b.low);
            } else {
                p.push(full_n | 2);
                if full_n == 0 {
                    put_uvar(p, u64::from(b.n));
                }
                put_channel_delta(p, kind, b.low, f64::NEG_INFINITY);
                put_channel_delta(p, kind, b.high, b.low);
                p.extend_from_slice(&safe_sum.to_le_bytes());
            }
        } else if low_canon && high_canon {
            p.push(full_n | 2);
            if full_n == 0 {
                put_uvar(p, u64::from(b.n));
            }
            put_channel_delta(p, kind, b.low, f64::NEG_INFINITY);
            put_channel_delta(p, kind, b.high, b.low);
            p.extend_from_slice(&safe_sum.to_le_bytes());
        } else {
            p.push(full_n | 3);
            if full_n == 0 {
                put_uvar(p, u64::from(b.n));
            }
            p.extend_from_slice(&b.low.to_le_bytes());
            p.extend_from_slice(&b.high.to_le_bytes());
            p.extend_from_slice(&safe_sum.to_le_bytes());
        }
    }
}

pub(in crate::history) fn finish_v5_sys_roll_packet(raw_body: &[u8], out: &mut Vec<u8>) {
    if raw_body.is_empty() {
        return;
    }
    let comp = deflate_compress_vec(raw_body, 5);
    if 1 + comp.len() < raw_body.len() {
        let mut framed = Vec::with_capacity(1 + comp.len());
        framed.push(1);
        framed.extend_from_slice(&comp);
        write_v5_packet(out, V5_SYS_ROLL, &framed);
    } else {
        let mut framed = Vec::with_capacity(1 + raw_body.len());
        framed.push(0);
        framed.extend_from_slice(raw_body);
        write_v5_packet(out, V5_SYS_ROLL, &framed);
    }
}

pub(in crate::history) fn parse_v5_sys_roll(raw_p: &[u8], idx: &Index) -> Option<RollRef> {
    if idx.summaries.len() >= MAX_DAY_SUMMARIES {
        return None;
    }
    let (&zflag, rest_raw) = raw_p.split_first()?;
    let inflated;
    let mut p: &[u8] = match zflag {
        0 => rest_raw,
        1 => {
            inflated = deflate_decompress_bounded(rest_raw, 64 * 1024)?;
            &inflated
        }
        _ => return None,
    };
    let (hdr, rest) = p.split_at_checked(24)?;
    p = rest;
    let start_ts = i64::from_le_bytes(hdr[0..8].try_into().ok()?);
    let last_ts = i64::from_le_bytes(hdr[8..16].try_into().ok()?);
    let peak = i64::from_le_bytes(hdr[16..24].try_into().ok()?);
    let count = u32::try_from(get_uvar(&mut p)?).ok()?;
    let max = finite(get_lossless_f64(&mut p)?)?;
    let n_ch = usize::try_from(get_uvar(&mut p)?).ok()?;
    if count == 0
        || n_ch != idx.catalog.rows.len()
        || start_ts.div_euclid(DAY_MS) != idx.day
        || last_ts.div_euclid(DAY_MS) != idx.day
        || start_ts.div_euclid(ROLL_MS) != last_ts.div_euclid(ROLL_MS)
        || !(start_ts..=last_ts).contains(&peak)
    {
        return None;
    }
    let last = idx.frame_len();
    let first = last.checked_sub(count as usize)?;
    if idx.frame_day_ms(first)? as i64 != start_ts.rem_euclid(DAY_MS)
        || idx.frame_day_ms(last - 1)? as i64 != last_ts.rem_euclid(DAY_MS)
        || !idx.contains_frame_ms_in(first..last, peak.rem_euclid(DAY_MS) as u32)
        || idx.summaries.last().is_some_and(|r| r.last > first)
    {
        return None;
    }
    let mask_len = n_ch.div_ceil(8);
    let (mask, rest) = p.split_at_checked(mask_len)?;
    p = rest;
    let mut bands = Vec::with_capacity(n_ch);
    for i in 0..n_ch {
        if mask[i / 8] & (1 << (i % 8)) == 0 {
            bands.push(Band::default());
            continue;
        }
        let (&bhead, rest) = p.split_first()?;
        p = rest;
        if bhead >= 8 {
            return None;
        }
        let n = if bhead & 4 != 0 {
            count
        } else {
            let n = u32::try_from(get_uvar(&mut p)?).ok()?;
            if n == 0 || n > count {
                return None;
            }
            n
        };
        let kind = UnitKind::of_channel(&idx.catalog.rows[i].unit, &idx.catalog.rows[i].key);
        let (low, high, sum) = match bhead & 3 {
            0 => {
                let v = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let s = finite(v * f64::from(n))?;
                (v, v, s)
            }
            1 => {
                if matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64) {
                    return None;
                }
                let lo = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let hi = finite(get_channel_delta(&mut p, kind, lo)?)?;
                let mean = finite(get_channel_delta(&mut p, kind, lo)?)?;
                if lo > hi || mean < lo || mean > hi {
                    return None;
                }
                let s = finite((mean * f64::from(n)).clamp(lo * f64::from(n), hi * f64::from(n)))?;
                (lo, hi, s)
            }
            2 => {
                let lo = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let hi = finite(get_channel_delta(&mut p, kind, lo)?)?;
                if lo > hi {
                    return None;
                }
                let (sb, rest) = p.split_at_checked(8)?;
                p = rest;
                let s = finite(f64::from_le_bytes(sb.try_into().ok()?))?;
                (lo, hi, s)
            }
            3 => {
                let (lb, rest) = p.split_at_checked(24)?;
                p = rest;
                let lo = finite(f64::from_le_bytes(lb[0..8].try_into().ok()?))?;
                let hi = finite(f64::from_le_bytes(lb[8..16].try_into().ok()?))?;
                let s = finite(f64::from_le_bytes(lb[16..24].try_into().ok()?))?;
                if lo > hi {
                    return None;
                }
                (lo, hi, s)
            }
            _ => unreachable!(),
        };
        bands.push(Band { n, sum, low, high });
    }
    if !p.is_empty() {
        return None;
    }
    Some(RollRef {
        first,
        last,
        start_ts,
        last_ts,
        peak,
        max,
        bands: CompactRollBands::from_bands(count, bands),
    })
}
