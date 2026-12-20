//! Exact and near-exact codes for sums and summary values.

use super::*;

/// Fast compact codec for non-negative `Totals` sums in `.roll` and `v6` (`rel <= 3.81e-6`,
/// 26x tighter than `1e-4`), with exact integer `* 50.0` (`0.01% * 5000 ms`) 1–2 byte fast
/// path and 17-bit-mantissa IEEE-754 float (`3–4` bytes instead of `9` bytes).
#[inline]
pub(in crate::history) fn put_roll_sum(out: &mut Vec<u8>, v: f64) {
    if !v.is_finite() || v <= 0.0 {
        out.push(0);
        return;
    }
    if v <= 5.0e10 {
        let q = (v * 0.02).round_ties_even();
        if (q * 50.0 - v).abs() <= v * 1e-12 + 1e-12 {
            let qi = q as u64;
            if qi > 0 && qi < (1u64 << 35) {
                put_uvar(out, (qi << 1) | 1);
                return;
            }
        }
    }
    let bits = v.to_bits();
    let mut e = ((bits >> 52) & 0x7ff) as u32;
    let frac = bits & ((1u64 << 52) - 1);
    const SHIFT: u32 = 52 - 17;
    const HALF: u64 = 1u64 << (SHIFT - 1);
    let low = frac & ((1u64 << SHIFT) - 1);
    let mut m = (frac >> SHIFT) as u32;
    if low > HALF || (low == HALF && (m & 1) != 0) {
        m += 1;
        if m == (1 << 17) {
            m = 0;
            e += 1;
        }
    }
    if e >= 2047 {
        e = 2046;
        m = (1 << 17) - 1;
    }
    if e == 0 && m == 0 {
        out.push(0);
        return;
    }
    let code28 = (e << 17) | m;
    put_uvar(out, u64::from(code28) << 1);
}

#[inline]
pub(in crate::history) fn get_roll_sum(raw: &mut &[u8]) -> Option<f64> {
    let head = get_uvar(raw)?;
    if head == 0 {
        return Some(0.0);
    }
    if head & 1 == 1 {
        let qi = head >> 1;
        return Some((qi as f64) * 50.0);
    }
    let code28 = u32::try_from(head >> 1).ok()?;
    let e = u64::from(code28 >> 17);
    let m = u64::from(code28 & 0x1_ffff);
    if e > 2046 || (e == 0 && m == 0) {
        return None;
    }
    let v = f64::from_bits((e << 52) | (m << (52 - 17)));
    v.is_finite().then_some(v)
}

#[inline]
pub(in crate::history) fn canonicalize_roll_sum(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 0.0;
    }
    let mut tmp = Vec::with_capacity(8);
    put_roll_sum(&mut tmp, v);
    let mut s = tmp.as_slice();
    get_roll_sum(&mut s).unwrap_or(v)
}

/// Bit-exact `f64` codec for the excess, low and high of quarter-hour system bands.
/// Non-finite values, which a band never holds, are written as `0.0` instead of panicking.
pub(in crate::history) fn put_lossless_f64(out: &mut Vec<u8>, v: f64) {
    if !v.is_finite() {
        out.push(19);
        out.extend_from_slice(&0.0f64.to_le_bytes());
        return;
    }
    const MAX_INT: f64 = (1u64 << 53) as f64;
    if (0.0..MAX_INT).contains(&v) {
        let u = v as u64;
        if (u as f64).to_bits() == v.to_bits() {
            if u.is_multiple_of(5000) {
                let q = u / 5000;
                if ((q * 5000) as f64).to_bits() == v.to_bits() {
                    put_uvar(out, q << 2);
                    return;
                }
            }
            put_uvar(out, (u << 2) | 2);
            return;
        }
        let q100 = (v * 100.0).round_ties_even();
        if q100 <= f64::from(u32::MAX) {
            let qi = q100 as u64;
            if ((qi as f64) / 100.0).to_bits() == v.to_bits() {
                out.push(1);
                put_uvar(out, qi);
                return;
            }
        }
        let q20 = (v * 20.0).round_ties_even();
        if q20 <= f64::from(u32::MAX) {
            let qi = q20 as u64;
            if ((qi as f64) / 20.0).to_bits() == v.to_bits() {
                out.push(5);
                put_uvar(out, qi);
                return;
            }
        }
    }
    if ((v as f32) as f64).to_bits() == v.to_bits() {
        out.push(3);
        out.extend_from_slice(&(v as f32).to_le_bytes());
    } else if (v.to_bits() & 0xffff_ffff) == 0 {
        out.push(7);
        let b = v.to_le_bytes();
        out.extend_from_slice(&b[4..8]);
    } else {
        out.push(11);
        out.extend_from_slice(&v.to_le_bytes());
    }
}

pub(in crate::history) fn get_lossless_f64(raw: &mut &[u8]) -> Option<f64> {
    let head = get_uvar(raw)?;
    let v = match head & 3 {
        0 => (head >> 2).checked_mul(5000)? as f64,
        2 => (head >> 2) as f64,
        1 => match head >> 2 {
            0 => (get_uvar(raw)? as f64) / 100.0,
            1 => (get_uvar(raw)? as f64) / 20.0,
            _ => return None,
        },
        3 => match head >> 2 {
            0 => {
                let (b, r) = raw.split_at_checked(4)?;
                *raw = r;
                f64::from(f32::from_le_bytes(b.try_into().ok()?))
            }
            1 => {
                let (b, r) = raw.split_at_checked(4)?;
                *raw = r;
                let mut full = [0u8; 8];
                full[4..8].copy_from_slice(b);
                f64::from_le_bytes(full)
            }
            2 | 4 => {
                let (b, r) = raw.split_at_checked(8)?;
                *raw = r;
                f64::from_le_bytes(b.try_into().ok()?)
            }
            _ => return None,
        },
        _ => unreachable!(),
    };
    v.is_finite().then_some(v)
}
