//! The system plane of a block (`sys_blob`): per minute, the time it
//! covers and its program counts, then per channel the band of every
//! minute, coded against the channel's previous value in the block.
use super::canonical::{exact_unit_int_code, safe_band_mean};
use super::*;

/// The `sys_raw` of a block of `minutes`, storing in `bands` of each the
/// band its block holds.
pub(super) fn encode_v6_sys_raw(
    minutes: &mut [PendingMinute],
    catalog: &Catalog,
    peak_ch: Option<usize>,
) -> Vec<u8> {
    let n_ch = catalog.rows.len();
    let mut sys_raw = Vec::with_capacity(64 + n_ch * minutes.len() * 3);
    for (sub, m) in minutes.iter().enumerate() {
        if m.coverage.len() == 1 && m.coverage[0] == (m.ts, m.ts + MINUTE_MS) {
            sys_raw.push(0);
        } else {
            put_uvar(&mut sys_raw, m.coverage.len() as u64);
            for &(a, b) in &m.coverage {
                sys_raw.extend_from_slice(&((a - m.ts) as u16).to_le_bytes());
                sys_raw.extend_from_slice(&((b - m.ts) as u16).to_le_bytes());
            }
        }
        let prev = sub
            .checked_sub(1)
            .and_then(|p| minutes[p].programs.as_ref());
        put_v6_programs(&mut sys_raw, m.programs.as_ref(), prev);
    }

    put_uvar(&mut sys_raw, n_ch as u64);
    let active_mask_pos = sys_raw.len();
    let active_mask_len = n_ch.div_ceil(8);
    sys_raw.resize(active_mask_pos + active_mask_len, 0);

    let mem_used_idx = catalog.by_key.get("memUsed").copied();
    let mem_total_idx = catalog.by_key.get("memTotal").copied();
    let mut mode_stream = Vec::with_capacity(n_ch * minutes.len());
    let mut val_stream = Vec::with_capacity(n_ch * minutes.len() * 3);
    let present = |m: &PendingMinute, c: usize| {
        m.present
            .get(c / 8)
            .is_some_and(|b| b & (1 << (c % 8)) != 0)
    };

    for c in 0..n_ch {
        if !minutes.iter().any(|m| present(m, c)) {
            continue;
        }
        sys_raw[active_mask_pos + c / 8] |= 1 << (c % 8);
        let kind = UnitKind::of_channel(&catalog.rows[c].unit, &catalog.rows[c].key);
        let is_peak = peak_ch == Some(c);
        let mut prev_val = f64::NEG_INFINITY;
        let mut prev_band: Option<Band> = None;

        for m in minutes.iter_mut() {
            if !present(m, c) {
                mode_stream.push(0);
                continue;
            }
            let b = m.bands[c];
            if b.n == 0 {
                mode_stream.push(1);
                continue;
            }
            let low_c = b.low;
            let high_c = b.high;
            let safe_sum = if b.sum.is_finite() {
                b.sum
            } else {
                f64::MAX.copysign(b.sum)
            };
            let raw_mean = safe_band_mean(b);
            // A mean on the unit's integer grid is stored as its offset
            // from the middle of low and high (mode 9).
            let mode9_info: Option<(i64, f64)> =
                if !matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64) && !is_peak {
                    let mc = if Some(c) == mem_used_idx
                        && let Some(ti) = mem_total_idx
                        && ti < m.bands.len()
                        && m.bands[ti].n > 0
                    {
                        let raw_t = safe_band_mean(m.bands[ti]);
                        let canon_t = canonicalize(UnitKind::ExactF64, raw_t);
                        nudge_mem_used_for_thresholds(raw_mean, raw_t, canon_t).clamp(low_c, high_c)
                    } else {
                        canonicalize(kind, raw_mean).clamp(low_c, high_c)
                    };
                    let m_sum = mc * f64::from(b.n);
                    if m_sum.is_finite()
                        && let (Some(ql), Some(qh), Some(qm)) = (
                            exact_unit_int_code(kind, low_c),
                            exact_unit_int_code(kind, high_c),
                            exact_unit_int_code(kind, mc),
                        )
                        && ql <= qm
                        && qm <= qh
                        && let Some(span) = qh.checked_sub(ql)
                    {
                        let qmid = ql + span / 2;
                        qm.checked_sub(qmid).map(|dq| (dq, m_sum))
                    } else {
                        None
                    }
                } else {
                    None
                };
            let peak_sum = high_c * f64::from(b.n);
            let stored_band = Band {
                n: b.n,
                low: low_c,
                high: high_c,
                sum: match mode9_info {
                    Some((_, m_sum)) => m_sum,
                    None if is_peak && peak_sum.is_finite() => peak_sum,
                    None => safe_sum,
                },
            };
            m.bands[c] = stored_band;

            if let Some(pb) = prev_band
                && pb.n == stored_band.n
                && pb.low.to_bits() == stored_band.low.to_bits()
                && pb.high.to_bits() == stored_band.high.to_bits()
                && pb.sum.to_bits() == stored_band.sum.to_bits()
            {
                mode_stream.push(10);
                continue;
            }
            let sum = stored_band.sum;
            let mul_sum = low_c * f64::from(b.n);
            let n12_bit = if b.n == 12 { 16u8 } else { 0u8 };
            let mut push_mode_n = |vbuf: &mut Vec<u8>, mode: u8| {
                mode_stream.push(mode | n12_bit);
                if n12_bit == 0 {
                    put_uvar(vbuf, u64::from(b.n));
                }
            };
            if mul_sum.is_finite()
                && low_c.to_bits() == high_c.to_bits()
                && sum.to_bits() == mul_sum.to_bits()
            {
                if prev_val.is_finite()
                    && low_c.to_bits() == prev_val.to_bits()
                    && b.n == 12
                    && (prev_val * 12.0).is_finite()
                {
                    mode_stream.push(2);
                } else {
                    push_mode_n(&mut val_stream, 3);
                    put_channel_delta(&mut val_stream, kind, low_c, prev_val);
                    prev_val = low_c;
                }
            } else {
                let excess = sum - mul_sum;
                let (mode, tail) = if is_peak && peak_sum.is_finite() {
                    (5, None)
                } else if let Some((dq, _)) = mode9_info {
                    (9, Some(BandTail::MeanOffset(dq)))
                } else if mul_sum.is_finite()
                    && excess.is_finite()
                    && excess >= 0.0
                    && (mul_sum + excess).to_bits() == sum.to_bits()
                {
                    (4, Some(BandTail::Lossless(excess)))
                } else {
                    (6, Some(BandTail::Lossless(sum)))
                };
                push_mode_n(&mut val_stream, mode);
                put_channel_delta(&mut val_stream, kind, low_c, prev_val);
                put_nonneg_channel_span(&mut val_stream, kind, high_c, low_c);
                match tail {
                    Some(BandTail::MeanOffset(dq)) => put_svar(&mut val_stream, dq),
                    Some(BandTail::Lossless(v)) => put_lossless_f64(&mut val_stream, v),
                    None => {}
                }
                prev_val = low_c;
            }
            prev_band = Some(stored_band);
        }
    }
    sys_raw.extend_from_slice(&mode_stream);
    sys_raw.extend_from_slice(&val_stream);
    sys_raw
}

/// What follows the low and high of a band that is not constant.
enum BandTail {
    MeanOffset(i64),
    Lossless(f64),
}

/// A minute's program counts: none (0), the previous minute's (1), all
/// listed (2), or the entries that differ from the previous minute's (3).
fn put_v6_programs(
    sys_raw: &mut Vec<u8>,
    cur: Option<&(u32, Vec<(u16, u16)>)>,
    prev: Option<&(u32, Vec<(u16, u16)>)>,
) {
    let Some((total, list)) = cur else {
        sys_raw.push(0);
        return;
    };
    if prev == cur {
        sys_raw.push(1);
        return;
    }
    if let Some((ptotal, plist)) = prev
        && !list.is_empty()
        && plist.len() == list.len()
    {
        sys_raw.push(3);
        put_svar(sys_raw, i64::from(*total) - i64::from(*ptotal));
        let mut smask = 0u16;
        for (slot, cur_item) in list.iter().enumerate() {
            if plist[slot] != *cur_item {
                smask |= 1u16 << slot;
            }
        }
        if list.len() > 8 {
            sys_raw.extend_from_slice(&smask.to_le_bytes());
        } else {
            sys_raw.push(smask as u8);
        }
        for (slot, &(pid, cnt)) in list.iter().enumerate() {
            if smask & (1u16 << slot) == 0 {
                continue;
            }
            let (ppid, pcnt) = plist[slot];
            if pid == ppid {
                let dc = zigzag_encode(i64::from(cnt) - i64::from(pcnt));
                put_uvar(sys_raw, dc << 1);
            } else {
                put_uvar(sys_raw, (u64::from(pid) << 1) | 1);
                put_uvar(sys_raw, u64::from(cnt));
            }
        }
        return;
    }
    sys_raw.push(2);
    put_uvar(sys_raw, u64::from(*total));
    sys_raw.push(list.len() as u8);
    for &(pid, cnt) in list {
        put_uvar(sys_raw, u64::from(pid));
        put_uvar(sys_raw, u64::from(cnt));
    }
}

/// The program counts of a minute written by `put_v6_programs`; `prev` is
/// the block's previous minute.
fn get_v6_programs(
    raw: &mut &[u8],
    prev: Option<&V6DecodedSysMinute>,
    n_programs: usize,
) -> Option<(u32, Vec<(u16, u16)>)> {
    let (&pmode, rest) = raw.split_first()?;
    *raw = rest;
    match pmode {
        0 => Some((0, Vec::new())),
        1 => {
            let prev = prev?;
            Some((prev.program_count, prev.programs.clone()))
        }
        2 => {
            let total = u32::try_from(get_uvar(raw)?).ok()?;
            let (&plen, rest) = raw.split_first()?;
            *raw = rest;
            let plen = usize::from(plen);
            if plen > PROGRAMS_KEPT {
                return None;
            }
            let mut list = Vec::with_capacity(plen);
            for _ in 0..plen {
                let pid = u16::try_from(get_uvar(raw)?).ok()?;
                let cnt = u16::try_from(get_uvar(raw)?).ok()?;
                if usize::from(pid) >= n_programs || cnt == 0 {
                    return None;
                }
                list.push((pid, cnt));
            }
            Some((total, list))
        }
        3 => {
            let prev = prev?;
            if prev.programs.is_empty() {
                return None;
            }
            let dt = get_svar(raw)?;
            let total = u32::try_from(i64::from(prev.program_count).checked_add(dt)?).ok()?;
            let plen = prev.programs.len();
            let smask = if plen > 8 {
                let (b, r) = raw.split_at_checked(2)?;
                *raw = r;
                u16::from_le_bytes([b[0], b[1]])
            } else {
                let (&b, r) = raw.split_first()?;
                *raw = r;
                u16::from(b)
            };
            let mut list = prev.programs.clone();
            for (slot, item) in list.iter_mut().enumerate() {
                if smask & (1u16 << slot) == 0 {
                    continue;
                }
                let code = get_uvar(raw)?;
                if code & 1 == 0 {
                    let dc = zigzag_decode(code >> 1);
                    let cnt = u16::try_from(i64::from(item.1).checked_add(dc)?).ok()?;
                    if cnt == 0 {
                        return None;
                    }
                    item.1 = cnt;
                } else {
                    let pid = u16::try_from(code >> 1).ok()?;
                    let cnt = u16::try_from(get_uvar(raw)?).ok()?;
                    if usize::from(pid) >= n_programs || cnt == 0 {
                        return None;
                    }
                    *item = (pid, cnt);
                }
            }
            Some((total, list))
        }
        _ => None,
    }
}

/// The minutes of `block` with their coverage, program counts and bands,
/// from its `sys_blob`.
pub(in crate::history) fn decode_v6_sys_block(
    sys_blob: &[u8],
    day: i64,
    block: &V6BlockRef,
    idx: &Index,
) -> Option<Vec<V6DecodedSysMinute>> {
    let deflate_bytes = unwrap_crc_blob(sys_blob)?;
    let n_mins = block.minute_mask.count_ones() as usize;
    let n_ch_expected = idx.catalog.rows.len();
    let max_out = (n_mins * (256 + n_ch_expected * 40)).max(4096);
    let bytes = deflate_decompress_bounded(deflate_bytes, max_out)?;
    let mut raw = bytes.as_slice();
    let absent = Band {
        sum: 0.0,
        low: f64::NEG_INFINITY,
        high: f64::NEG_INFINITY,
        n: 0,
    };

    let block_ts = day * DAY_MS + i64::from(block.start_ms);
    let mut mins: Vec<V6DecodedSysMinute> = Vec::with_capacity(n_mins);
    for bit in 0..15u16 {
        if block.minute_mask & (1u16 << bit) == 0 {
            continue;
        }
        let ts = block_ts + i64::from(bit) * MINUTE_MS;
        let cov_count = usize::try_from(get_uvar(&mut raw)?).ok()?;
        let mut coverage = Vec::new();
        if cov_count == 0 {
            coverage.push((ts, ts + MINUTE_MS));
        } else {
            if cov_count > 120 {
                return None;
            }
            coverage.reserve(cov_count);
            let mut end = ts;
            for _ in 0..cov_count {
                let (ab, rest) = raw.split_at_checked(4)?;
                raw = rest;
                let a = ts + i64::from(u16::from_le_bytes([ab[0], ab[1]]));
                let b = ts + i64::from(u16::from_le_bytes([ab[2], ab[3]]));
                if a < end || a >= b || b > ts + MINUTE_MS {
                    return None;
                }
                end = b;
                coverage.push((a, b));
            }
        }
        let (program_count, programs) = get_v6_programs(&mut raw, mins.last(), idx.programs.len())?;
        mins.push(V6DecodedSysMinute {
            ts,
            coverage,
            bands: vec![absent; n_ch_expected],
            programs,
            program_count,
        });
    }

    let n_ch = usize::try_from(get_uvar(&mut raw)?).ok()?;
    if n_ch != n_ch_expected {
        return None;
    }
    let active_mask_len = n_ch.div_ceil(8);
    let (active_mask, rest) = raw.split_at_checked(active_mask_len)?;
    raw = rest;

    let active_channels: usize = (0..n_ch)
        .filter(|&c| active_mask[c / 8] & (1 << (c % 8)) != 0)
        .count();
    let total_modes = active_channels.checked_mul(mins.len())?;
    let (mut modes, rest) = raw.split_at_checked(total_modes)?;
    raw = rest;

    for c in 0..n_ch {
        if active_mask[c / 8] & (1 << (c % 8)) == 0 {
            continue;
        }
        let kind = UnitKind::of_channel(&idx.catalog.rows[c].unit, &idx.catalog.rows[c].key);
        let mut prev_val = f64::NEG_INFINITY;
        let mut prev_band: Option<Band> = None;
        for m in &mut mins {
            let (&braw, mrest) = modes.split_first()?;
            modes = mrest;
            if braw & !0x1f != 0 {
                return None;
            }
            let n_is_12 = braw & 16 != 0;
            let bmode = braw & 15;
            if n_is_12 && !matches!(bmode, 3..=6 | 9) {
                return None;
            }
            let read_n = |r: &mut &[u8]| -> Option<u32> {
                if n_is_12 {
                    Some(12)
                } else {
                    let n = u32::try_from(get_uvar(r)?).ok()?;
                    (n > 0 && n <= MINUTE_MS as u32).then_some(n)
                }
            };
            let band = match bmode {
                0 => absent,
                1 => Band {
                    sum: 0.0,
                    low: f64::INFINITY,
                    high: f64::NEG_INFINITY,
                    n: 0,
                },
                10 => prev_band?,
                2 => {
                    if !prev_val.is_finite() || !(prev_val * 12.0).is_finite() {
                        return None;
                    }
                    let b = Band {
                        n: 12,
                        sum: prev_val * 12.0,
                        low: prev_val,
                        high: prev_val,
                    };
                    prev_band = Some(b);
                    b
                }
                3 => {
                    let n = read_n(&mut raw)?;
                    let v = get_channel_delta(&mut raw, kind, prev_val)?;
                    let s = v * f64::from(n);
                    if !v.is_finite() || !s.is_finite() {
                        return None;
                    }
                    prev_val = v;
                    let b = Band {
                        n,
                        sum: s,
                        low: v,
                        high: v,
                    };
                    prev_band = Some(b);
                    b
                }
                4..=6 | 9 => {
                    let n = read_n(&mut raw)?;
                    let low = get_channel_delta(&mut raw, kind, prev_val)?;
                    let high = get_nonneg_channel_span(&mut raw, kind, low)?;
                    if !low.is_finite() || !high.is_finite() || low > high {
                        return None;
                    }
                    prev_val = low;
                    let sum = match bmode {
                        5 => high * f64::from(n),
                        4 => low * f64::from(n) + get_lossless_f64(&mut raw)?,
                        6 => get_lossless_f64(&mut raw)?,
                        _ => {
                            let ql = kind.encode_int_code(low)?;
                            let qh = kind.encode_int_code(high)?;
                            let span = qh.checked_sub(ql)?;
                            if span < 0 {
                                return None;
                            }
                            let qmid = ql + span / 2;
                            let qm = qmid.checked_add(get_svar(&mut raw)?)?;
                            let mean = kind.decode_int_code(qm)?;
                            if !mean.is_finite() || mean < low || mean > high {
                                return None;
                            }
                            mean * f64::from(n)
                        }
                    };
                    if !sum.is_finite() {
                        return None;
                    }
                    let b = Band { n, sum, low, high };
                    prev_band = Some(b);
                    b
                }
                _ => return None,
            };
            m.bands[c] = band;
        }
    }

    raw.is_empty().then_some(mins)
}
