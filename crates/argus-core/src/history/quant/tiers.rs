//! Building blocks of the quantizer grids: dyadic tiers with a fixed mantissa, the linear
//! tiers near zero, and grids with guard codes at event thresholds.

/// `a` rounded (to nearest, ties to even) to `M` mantissa bits, as an offset from
/// `2^min_exp`: `(e - min_exp) * 2^M + m` (`0` up to `2^min_exp`; `None` from `2^62`).
#[inline]
pub(super) fn encode_dyadic_above<const M: u32>(a: f64, min_exp: i32) -> Option<i64> {
    const LIMIT: f64 = (1u64 << 62) as f64;
    if !a.is_finite() || a >= LIMIT {
        return None;
    }
    let bits = a.to_bits();
    let e = (((bits >> 52) & 0x7ff) as i32) - 1023;
    if e < min_exp {
        return Some(0);
    }
    let frac = bits & ((1u64 << 52) - 1);
    let shift: u32 = 52 - M;
    let half: u64 = 1u64 << (shift - 1);
    let low = frac & ((1u64 << shift) - 1);
    let mut m = (frac >> shift) as i64;
    if low > half || (low == half && (m & 1) != 0) {
        m += 1;
    }
    Some(i64::from(e - min_exp) * (1i64 << M) + m)
}

#[inline]
pub(super) fn decode_dyadic_above<const M: u32>(offset: i64, min_exp: i32) -> Option<f64> {
    let span = 1i64 << M;
    let max_offset = i64::from(62 - min_exp) * span;
    if !(0..=max_offset).contains(&offset) {
        return None;
    }
    let e = i64::from(min_exp) + (offset >> M);
    let m = offset & (span - 1);
    if e == 62 && m != 0 {
        return None;
    }
    let bits = (((e + 1023) as u64) << 52) | ((m as u64) << (52 - M));
    let v = f64::from_bits(bits);
    v.is_finite().then_some(v)
}

/// Codes of the linear tiers on `(0, 2^anchor_exp]` (`encode_subtier_below`), where each
/// grid starts: a step fine enough that rounding a thousand tiny readings biases their sum
/// by less than a twentieth of the display step, and no reading other than `0` rounds to
/// zero.
pub(in crate::history) const A_M10: i64 = 16_384; // Volts `(0, 2^-10]`, step `2^-24 V` (`2.98e-5 < 5e-5 V` per 1000)
pub(in crate::history) const A_M6: i64 = 2_048; // Percent/Watts/ms `(0, 2^-6]`, step `2^-17` (`0.00381 < 0.005` per 1000)
pub(in crate::history) const A_M4: i64 = 8_192; // Net rate `(0, 2^-4]`, step `2^-17 B/s` (`0.00381 < 0.00625 B/s` per 1000)
pub(in crate::history) const A_M3: i64 = 2_048; // Bytes/Celsius `(0, 2^-3]`, step `2^-14` (`0.0305 < 0.05` per 1000)
pub(in crate::history) const A_M2: i64 = 4_096; // RPM/Count `(0, 2^-2]`, step `2^-14` (`0.0305 < 0.05` per 1000)
pub(in crate::history) const A0: i64 = 1_024; // mW/MHz `(0, 1.0]`, step `2^-10` (`0.488 < 0.5` per 1000)

#[inline]
pub(super) fn encode_subtier_below(a: f64, anchor_exp: i32) -> i64 {
    debug_assert!(a > 0.0 && a.is_finite());
    match anchor_exp {
        -10 => ((a * 16_777_216.0).round_ties_even() as i64).clamp(0, A_M10),
        -6 => ((a * 131_072.0).round_ties_even() as i64).clamp(0, A_M6),
        -4 => ((a * 131_072.0).round_ties_even() as i64).clamp(0, A_M4),
        -3 => ((a * 16_384.0).round_ties_even() as i64).clamp(0, A_M3),
        -2 => ((a * 16_384.0).round_ties_even() as i64).clamp(0, A_M2),
        0 => ((a * 1_024.0).round_ties_even() as i64).clamp(0, A0),
        _ => unreachable!(),
    }
}

#[inline]
pub(super) fn decode_subtier_below(code: i64, anchor_exp: i32) -> Option<f64> {
    if code == 0 {
        return Some(0.0);
    }
    match anchor_exp {
        -10 if (1..=A_M10).contains(&code) => Some((code as f64) * (1.0 / 16_777_216.0)),
        -6 if (1..=A_M6).contains(&code) => Some((code as f64) * (1.0 / 131_072.0)),
        -4 if (1..=A_M4).contains(&code) => Some((code as f64) * (1.0 / 131_072.0)),
        -3 if (1..=A_M3).contains(&code) => Some((code as f64) * (1.0 / 16_384.0)),
        -2 if (1..=A_M2).contains(&code) => Some((code as f64) * (1.0 / 16_384.0)),
        0 if (1..=A0).contains(&code) => Some((code as f64) * (1.0 / 1_024.0)),
        _ => None,
    }
}

/// Codes of the `(0.1, 16]` byte-rate tier: `0.1 B/s` steps plus one `0.95 B/s` guard code.
pub(super) const TENTHS_CODES: i64 = 160;
const TENTHS_GUARD: i64 = 9;

/// Offset (`0..=TENTHS_CODES`) of `a` in `(0.1, 16]` on the `0.1 B/s` grid. Readings in
/// `[0.95, 1.0)` take the `0.95 B/s` guard code, so they stay below the `1 B/s` threshold
/// with error `< 0.05 B/s`, like every other reading of the tier (a plain one-step nudge to
/// `0.9` would cost up to `0.1 B/s`): a minute mean re-quantized on the same grid then stays
/// within `0.05 + 0.05 B/s`, and `0.95` itself re-encodes exactly.
#[inline]
pub(super) fn encode_tenths_with_guard(a: f64) -> i64 {
    if (0.95..1.0).contains(&a) {
        return TENTHS_GUARD;
    }
    let k = ((a - 0.1) * 10.0).round_ties_even() as i64;
    if k < TENTHS_GUARD { k } else { k + 1 }
}

#[inline]
pub(super) fn decode_tenths_with_guard(offset: i64) -> f64 {
    match offset.cmp(&TENTHS_GUARD) {
        std::cmp::Ordering::Less => (1.0 + offset as f64) / 10.0,
        std::cmp::Ordering::Equal => 0.95,
        std::cmp::Ordering::Greater => offset as f64 / 10.0,
    }
}

/// Monotonic `1/8` (`0.125`) grid encoder on `(base, 128.0]` with 3 in-order sub-steps
/// (`74.9375`, `84.9375`, `89.9375`) guaranteeing strict `<` / `>=` across `[75, 85, 90]`
/// with worst-case error `<= 0.0625` and bit-exact binary floats for all integers & halves.
#[inline]
pub(super) fn encode_eighth_with_thresholds(
    a: f64,
    base: f64,
    k_75: i64,
    k_85: i64,
    k_90: i64,
) -> i64 {
    let k = ((a - base) * 8.0).round_ties_even() as i64;
    let mut idx = k + i64::from(k >= k_75) + i64::from(k >= k_85) + i64::from(k >= k_90);
    for (t, kt, guard_idx) in [
        (75.0, k_75, k_75),
        (85.0, k_85, k_85 + 1),
        (90.0, k_90, k_90 + 2),
    ] {
        if (k == kt && a < t) || (k == kt - 1 && a > t - 0.09375) {
            idx = guard_idx;
        }
    }
    idx
}

#[inline]
pub(super) fn decode_eighth_with_thresholds(
    idx: i64,
    base: f64,
    k_75: i64,
    k_85: i64,
    k_90: i64,
) -> f64 {
    if idx < k_75 {
        base + (idx as f64) * 0.125
    } else if idx == k_75 {
        74.9375
    } else if idx <= k_85 {
        base + ((idx - 1) as f64) * 0.125
    } else if idx == k_85 + 1 {
        84.9375
    } else if idx <= k_90 + 1 {
        base + ((idx - 2) as f64) * 0.125
    } else if idx == k_90 + 2 {
        89.9375
    } else {
        base + ((idx - 3) as f64) * 0.125
    }
}
