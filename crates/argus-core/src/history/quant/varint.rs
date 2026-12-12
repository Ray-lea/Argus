//! Integer codes: varints, strings, exact byte-size deltas, bitmasks and thread and
//! handle count deltas.

#[inline]
pub(in crate::history) fn zigzag_encode(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

#[inline]
pub(in crate::history) fn zigzag_decode(z: u64) -> i64 {
    ((z >> 1) as i64) ^ -((z & 1) as i64)
}

#[inline]
pub(in crate::history) fn put_uvar(out: &mut Vec<u8>, mut v: u64) {
    while v >= 128 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// How many bytes `put_uvar` writes for `v`.
#[inline]
pub(in crate::history) fn uvar_len(v: u64) -> usize {
    (64 - (v | 1).leading_zeros() as usize).div_ceil(7)
}

#[inline]
pub(in crate::history) fn get_uvar(raw: &mut &[u8]) -> Option<u64> {
    let (&b0, rest) = raw.split_first()?;
    *raw = rest;
    if b0 < 128 {
        return Some(u64::from(b0));
    }
    let mut v = u64::from(b0 & 0x7f);
    for shift in (7..64).step_by(7) {
        let (&b, r) = raw.split_first()?;
        *raw = r;
        if shift == 63 && b > 1 {
            return None;
        }
        v |= u64::from(b & 0x7f) << shift;
        if b < 128 {
            return Some(v);
        }
    }
    None
}

#[inline]
pub(in crate::history) fn put_svar(out: &mut Vec<u8>, v: i64) {
    put_uvar(out, zigzag_encode(v));
}

#[inline]
pub(in crate::history) fn get_svar(raw: &mut &[u8]) -> Option<i64> {
    get_uvar(raw).map(zigzag_decode)
}

#[inline]
pub(in crate::history) fn put_str(out: &mut Vec<u8>, s: &str) {
    put_uvar(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

#[inline]
pub(in crate::history) fn get_str<'a>(raw: &mut &'a [u8], max_len: usize) -> Option<&'a str> {
    let len = usize::try_from(get_uvar(raw)?).ok()?;
    if len > max_len {
        return None;
    }
    let (bytes, rest) = raw.split_at_checked(len)?;
    *raw = rest;
    std::str::from_utf8(bytes).ok()
}

/// Exact `u64` byte-size delta (process watch): `0` for zero, odd codes for a delta in
/// whole 4 KiB pages, `2` and a signed byte delta, or `4` and the value itself.
pub(in crate::history) fn put_u64_mem_delta(out: &mut Vec<u8>, v: u64, prev: u64) {
    if v == 0 {
        out.push(0);
        return;
    }
    let delta = (v as i128) - (prev as i128);
    if delta % 4096 == 0
        && let Ok(dp) = i64::try_from(delta / 4096)
    {
        let z = zigzag_encode(dp);
        if let Some(code) = z.checked_mul(2).and_then(|c| c.checked_add(1)) {
            put_uvar(out, code);
            return;
        }
    }
    if let Ok(db) = i64::try_from(delta) {
        out.push(2);
        put_svar(out, db);
    } else {
        out.push(4);
        put_uvar(out, v);
    }
}

pub(in crate::history) fn get_u64_mem_delta(raw: &mut &[u8], prev: u64) -> Option<u64> {
    let code = get_uvar(raw)?;
    if code == 0 {
        return Some(0);
    }
    if code & 1 == 1 {
        let dp = i128::from(zigzag_decode(code >> 1));
        let next = (prev as i128).checked_add(dp.checked_mul(4096)?)?;
        return u64::try_from(next).ok();
    }
    match code {
        2 => {
            let db = i128::from(get_svar(raw)?);
            u64::try_from((prev as i128).checked_add(db)?).ok()
        }
        4 => get_uvar(raw),
        _ => None,
    }
}

/// Writes the bitmask `mask` of `n_bits` bits (low bit first). Masks of up to 3 bytes are
/// stored as they are; longer ones take a mode byte and the shortest of
/// - `0`: the mask as it is,
/// - `1`: the number of set bits, then the gaps before each (few rows changed),
/// - `2`: the same for the clear bits (few rows dropped).
pub(in crate::history) fn put_bitmask(out: &mut Vec<u8>, mask: &[u8], n_bits: usize) {
    let mask_len = n_bits.div_ceil(8);
    debug_assert_eq!(mask.len(), mask_len);
    if mask_len <= 3 {
        out.extend_from_slice(mask);
        return;
    }
    let mut ones = 0usize;
    for (bi, &b) in mask.iter().enumerate() {
        let valid_b = if bi + 1 == mask_len && !n_bits.is_multiple_of(8) {
            b & ((1u8 << (n_bits % 8)) - 1)
        } else {
            b
        };
        ones += valid_b.count_ones() as usize;
    }
    let zeros = n_bits.saturating_sub(ones);
    let mut best: Option<(u8, Vec<u8>)> = None;
    for (mode, set, count) in [(1u8, true, ones), (2, false, zeros)] {
        if count * 2 >= mask_len {
            continue;
        }
        let sparse = sparse_bits(mask, n_bits, set, count);
        if sparse.len() < best.as_ref().map_or(mask_len, |(_, b)| b.len()) {
            best = Some((mode, sparse));
        }
    }
    match best {
        Some((mode, sparse)) => {
            out.push(mode);
            out.extend_from_slice(&sparse);
        }
        None => {
            out.push(0);
            out.extend_from_slice(mask);
        }
    }
}

/// The `count` bits of `mask` equal to `set` as `put_bitmask` stores them: their number,
/// then the gap before each.
fn sparse_bits(mask: &[u8], n_bits: usize, set: bool, count: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + count * 2);
    put_uvar(&mut out, count as u64);
    let mut next = 0usize;
    for i in 0..n_bits {
        if (mask[i / 8] & (1 << (i % 8)) != 0) == set {
            put_uvar(&mut out, (i - next) as u64);
            next = i + 1;
        }
    }
    out
}

/// Reads a bitmask of `n_bits` bits written by `put_bitmask` into `out`.
pub(in crate::history) fn get_bitmask(
    raw: &mut &[u8],
    n_bits: usize,
    out: &mut Vec<u8>,
) -> Option<()> {
    let mask_len = n_bits.div_ceil(8);
    out.clear();
    if mask_len == 0 {
        return Some(());
    }
    if mask_len <= 3 {
        let (b, r) = raw.split_at_checked(mask_len)?;
        *raw = r;
        out.extend_from_slice(b);
        return Some(());
    }
    let (&mode, r) = raw.split_first()?;
    *raw = r;
    match mode {
        0 => {
            let (b, r2) = raw.split_at_checked(mask_len)?;
            *raw = r2;
            out.extend_from_slice(b);
            Some(())
        }
        1 | 2 => {
            let set = mode == 1;
            out.resize(mask_len, if set { 0 } else { 0xff });
            if !set && !n_bits.is_multiple_of(8) {
                out[mask_len - 1] = (1u8 << (n_bits % 8)) - 1;
            }
            let count = usize::try_from(get_uvar(raw)?).ok()?;
            if count > n_bits {
                return None;
            }
            let mut next = 0usize;
            for _ in 0..count {
                let idx = next.checked_add(usize::try_from(get_uvar(raw)?).ok()?)?;
                if idx >= n_bits {
                    return None;
                }
                if set {
                    out[idx / 8] |= 1 << (idx % 8);
                } else {
                    out[idx / 8] &= !(1 << (idx % 8));
                }
                next = idx + 1;
            }
            Some(())
        }
        _ => None,
    }
}

/// Thread and handle counts as a change from `prev`, in one byte when both move a little:
/// `0..=216` both, `217..=252` handles alone by 16 to 33, `253` two signed deltas, `254`
/// neither known, `255` each count or none.
pub(in crate::history) fn put_counts_delta(
    out: &mut Vec<u8>,
    cur: (Option<u32>, Option<u32>),
    prev: (Option<u32>, Option<u32>),
) {
    match cur {
        (None, None) => out.push(254),
        (Some(ct), Some(ch)) => {
            let bt = i64::from(prev.0.unwrap_or(0));
            let bh = i64::from(prev.1.unwrap_or(0));
            let dt = i64::from(ct) - bt;
            let dh = i64::from(ch) - bh;
            if (-3..=3).contains(&dt) && (-15..=15).contains(&dh) {
                out.push(((dt + 3) * 31 + (dh + 15)) as u8);
            } else if dt == 0 && (-33..=-16).contains(&dh) {
                out.push((217 + (dh + 33)) as u8);
            } else if dt == 0 && (16..=33).contains(&dh) {
                out.push((235 + (dh - 16)) as u8);
            } else {
                out.push(253);
                put_svar(out, dt);
                put_svar(out, dh);
            }
        }
        (ct, ch) => {
            out.push(255);
            put_uvar(out, ct.map_or(0, |v| u64::from(v) + 1));
            put_uvar(out, ch.map_or(0, |v| u64::from(v) + 1));
        }
    }
}

pub(in crate::history) fn get_counts_delta(
    raw: &mut &[u8],
    prev: (Option<u32>, Option<u32>),
) -> Option<(Option<u32>, Option<u32>)> {
    let (&b, rest) = raw.split_first()?;
    *raw = rest;
    let bt = i64::from(prev.0.unwrap_or(0));
    let bh = i64::from(prev.1.unwrap_or(0));
    match b {
        0..=216 => {
            let dt = i64::from(b / 31) - 3;
            let dh = i64::from(b % 31) - 15;
            Some((
                Some(u32::try_from(bt.checked_add(dt)?).ok()?),
                Some(u32::try_from(bh.checked_add(dh)?).ok()?),
            ))
        }
        217..=252 => {
            // Handles alone moved by 16 to 33: down from 217, up from 235.
            let dh = i64::from(b) - if b < 235 { 250 } else { 219 };
            Some((
                Some(u32::try_from(bt).ok()?),
                Some(u32::try_from(bh.checked_add(dh)?).ok()?),
            ))
        }
        253 => {
            let dt = get_svar(raw)?;
            let dh = get_svar(raw)?;
            Some((
                Some(u32::try_from(bt.checked_add(dt)?).ok()?),
                Some(u32::try_from(bh.checked_add(dh)?).ok()?),
            ))
        }
        254 => Some((None, None)),
        255 => {
            let th = get_uvar(raw)?
                .checked_sub(1)
                .map(u32::try_from)
                .transpose()
                .ok()?;
            let ha = get_uvar(raw)?
                .checked_sub(1)
                .map(u32::try_from)
                .transpose()
                .ok()?;
            Some((th, ha))
        }
    }
}
