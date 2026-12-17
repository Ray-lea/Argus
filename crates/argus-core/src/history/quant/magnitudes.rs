//! Byte and byte-rate magnitudes of system channels, on the fine grid of minutes and
//! summaries and the coarser grid of frames, and memory in use kept on its side of the
//! memory event thresholds.

use super::*;

const B_T1: i64 = A_M3 + 16_382;
const B_T2: i64 = B_T1 + 16_368;
const B_T3: i64 = B_T2 + 130_560;
const B_T4: i64 = B_T3 + 32_768;
const B_T5: i64 = B_T4 + 73_728;
const B_T6: i64 = B_T5 + 120_832;

/// Fine positive byte-quantity integer code (`0.0 => 0`, up to `2^62 B`) for `v6` minutes & `SYS_ROLL`:
/// - `(0, 0.125]`: 14-bit dyadic (`1..=A_M3`, `rel <= 3.05e-5`)
/// - `(0.125, 1,024]`: `0.0625 B` (`1/16 B`) step (`A_M3..=B_T1`)
/// - `(1,024, 1 MiB]`: `64 B` step (`B_T1..=B_T2`)
/// - `(1 MiB, 256 MiB]`: `2,048 B` (`2 KiB`) step (`B_T2..=B_T3`)
/// - `(256 MiB, 1 GiB]`: 14-bit dyadic (`B_T3..=B_T4`, `rel <= 3.05e-5`)
/// - `(1 GiB, 10 GiB]`: `131,072 B` (`128 KiB`) step (`B_T4..=B_T5`)
/// - `(10 GiB, 128 GiB]`: `1,048,576 B` (`1 MiB`) step (`B_T5..=B_T6`)
/// - `(128 GiB, 2^62)`: 14-bit dyadic (`step = 8 MiB` at `128 GiB`, `rel <= 3.05e-5`).
#[inline]
pub(in crate::history) fn encode_bytes_mag(a: f64) -> Option<i64> {
    if a <= 0.0 {
        return Some(0);
    }
    if a <= 0.125 {
        return Some(encode_subtier_below(a, -3));
    }
    if a <= 1_024.0 {
        return Some(A_M3 + ((a - 0.125) * 16.0).round_ties_even() as i64);
    }
    if a <= 1_048_576.0 {
        return Some(B_T1 + ((a - 1_024.0) * (1.0 / 64.0)).round_ties_even() as i64);
    }
    if a <= 268_435_456.0 {
        return Some(B_T2 + ((a - 1_048_576.0) * (1.0 / 2_048.0)).round_ties_even() as i64);
    }
    if a <= 1_073_741_824.0 {
        return encode_dyadic_above::<14>(a, 28).map(|d| B_T3 + d);
    }
    if a <= 10_737_418_240.0 {
        return Some(B_T4 + ((a - 1_073_741_824.0) * (1.0 / 131_072.0)).round_ties_even() as i64);
    }
    if a <= 137_438_953_472.0 {
        return Some(
            B_T5 + ((a - 10_737_418_240.0) * (1.0 / 1_048_576.0)).round_ties_even() as i64,
        );
    }
    encode_dyadic_above::<14>(a, 37).map(|d| B_T6 + d)
}

#[inline]
pub(in crate::history) fn decode_bytes_mag(mag: i64) -> Option<f64> {
    if mag == 0 {
        return Some(0.0);
    }
    if mag < 0 {
        return None;
    }
    if mag <= A_M3 {
        decode_subtier_below(mag, -3)
    } else if mag <= B_T1 {
        Some(0.125 + ((mag - A_M3) as f64) * 0.0625)
    } else if mag <= B_T2 {
        Some(1_024.0 + ((mag - B_T1) as f64) * 64.0)
    } else if mag <= B_T3 {
        Some(1_048_576.0 + ((mag - B_T2) as f64) * 2_048.0)
    } else if mag <= B_T4 {
        decode_dyadic_above::<14>(mag - B_T3, 28)
    } else if mag <= B_T5 {
        Some(1_073_741_824.0 + ((mag - B_T4) as f64) * 131_072.0)
    } else if mag <= B_T6 {
        Some(10_737_418_240.0 + ((mag - B_T5) as f64) * 1_048_576.0)
    } else {
        decode_dyadic_above::<14>(mag - B_T6, 37)
    }
}

const FB_T2: i64 = A_M3 + 16_382;
const FB_T3: i64 = FB_T2 + 8_184;
const FB_T4: i64 = FB_T3 + 8_128;
const FB_T5: i64 = FB_T4 + 24_576;
const FB_T6: i64 = FB_T5 + 9_216;
const FB_T7: i64 = FB_T6 + 13_824;

/// Single-stage `v5` frame byte-quantity integer code (`ByteUnit::size_with` / `memory_with`:
/// `< 1 KB` -> `0.1 B`; `1 KB..1 MB` -> `100 B`; `1 MB..1 GiB` -> `10,000 B`;
/// `1..10 GiB` -> `1,000,000 B`; `>= 10 GiB` -> `10,000,000 B` or `1e-4` rel):
/// - `(0, 0.125]`: 14-bit dyadic (`1..=A_M3`)
/// - `(0.125, 1,024]`: `0.0625 B` (`A_M3..=FB_T2`, `<= 0.03125 B <= 0.1 B`, exact sub-lattice of `v6`)
/// - `(1,024, 1,048,576]`: `128 B` (`FB_T2..=FB_T3`, `<= 64 B <= 100 B`, exact on all `4 KiB` pages & sub-lattice of `v6`)
/// - `(1,048,576, 128 MiB]`: `16,384 B` (`16 KiB`, `FB_T3..=FB_T4`, `<= 8,192 B <= 10,000 B`, exact sub-lattice of `v6`)
/// - `(128 MiB, 1 GiB]`: 13-bit dyadic (`FB_T4..=FB_T5`, seamless join, `9.15e-5 < 1e-4`)
/// - `(1 GiB, 10 GiB]`: `1,048,576 B` (`1 MiB`, `FB_T5..=FB_T6`, `524,288 + 65,536 <= 1,000,000 B`)
/// - `(10 GiB, 64 GiB]`: `4,194,304 B` (`4 MiB`, `FB_T6..=FB_T7`, `2.10M + 0.52M <= 10,000,000 B`)
/// - `(64 GiB, 2^62)`: 14-bit dyadic (`step = 4 MiB` at `64 GiB`, seamless join, `6.10e-5 < 1e-4`).
#[inline]
pub(in crate::history) fn encode_frame_bytes_mag(a: f64) -> Option<i64> {
    if a <= 0.0 {
        return Some(0);
    }
    if a <= 0.125 {
        return Some(encode_subtier_below(a, -3));
    }
    if a <= 1_024.0 {
        return Some(A_M3 + ((a - 0.125) * 16.0).round_ties_even() as i64);
    }
    if a <= 1_048_576.0 {
        return Some(FB_T2 + ((a - 1_024.0) * (1.0 / 128.0)).round_ties_even() as i64);
    }
    if a <= 134_217_728.0 {
        return Some(FB_T3 + ((a - 1_048_576.0) * (1.0 / 16_384.0)).round_ties_even() as i64);
    }
    if a <= 1_073_741_824.0 {
        return encode_dyadic_above::<13>(a, 27).map(|d| FB_T4 + d);
    }
    if a <= 10_737_418_240.0 {
        return Some(
            FB_T5 + ((a - 1_073_741_824.0) * (1.0 / 1_048_576.0)).round_ties_even() as i64,
        );
    }
    if a <= 68_719_476_736.0 {
        return Some(
            FB_T6 + ((a - 10_737_418_240.0) * (1.0 / 4_194_304.0)).round_ties_even() as i64,
        );
    }
    encode_dyadic_above::<14>(a, 36).map(|d| FB_T7 + d)
}

#[inline]
pub(in crate::history) fn decode_frame_bytes_mag(mag: i64) -> Option<f64> {
    if mag == 0 {
        return Some(0.0);
    }
    if mag < 0 {
        return None;
    }
    if mag <= A_M3 {
        decode_subtier_below(mag, -3)
    } else if mag <= FB_T2 {
        Some(0.125 + ((mag - A_M3) as f64) * 0.0625)
    } else if mag <= FB_T3 {
        Some(1_024.0 + ((mag - FB_T2) as f64) * 128.0)
    } else if mag <= FB_T4 {
        Some(1_048_576.0 + ((mag - FB_T3) as f64) * 16_384.0)
    } else if mag <= FB_T5 {
        decode_dyadic_above::<13>(mag - FB_T4, 27)
    } else if mag <= FB_T6 {
        Some(1_073_741_824.0 + ((mag - FB_T5) as f64) * 1_048_576.0)
    } else if mag <= FB_T7 {
        Some(10_737_418_240.0 + ((mag - FB_T6) as f64) * 4_194_304.0)
    } else {
        decode_dyadic_above::<14>(mag - FB_T7, 36)
    }
}

#[inline]
fn allowed_bytes_nudge_err(raw_used: f64) -> f64 {
    let step = if raw_used >= 10.0 * 1_073_741_824.0 {
        9_000_000.0_f64
    } else if raw_used >= 1_073_741_824.0 {
        900_000.0
    } else if raw_used >= 1_000_000.0 {
        9_000.0
    } else if raw_used >= 1_000.0 {
        90.0
    } else {
        0.09
    };
    step.max(raw_used * 9e-5)
}

#[inline]
fn thresholds_match(raw_pct: f64, q_pct: f64) -> bool {
    [75.0, 85.0, 90.0]
        .into_iter()
        .all(|t| (raw_pct >= t) == (q_pct >= t))
}

/// Memory in use on a byte grid (`encode`, `decode`), moved code by code, at most `rounds`
/// times, until its share of `q_total` is on the same side of each memory event threshold
/// (`75`, `85`, `90 %`) as the reading's share of `raw_total`. `Ok((raw_pct, q_used,
/// moved))`, or `Err` with the value to keep when there is no share to compare.
fn nudge_on_grid(
    raw_used: f64,
    raw_total: f64,
    q_total: f64,
    rounds: usize,
    encode: impl Fn(f64) -> Option<i64>,
    decode: impl Fn(i64) -> Option<f64>,
) -> Result<(f64, f64, bool), f64> {
    let Some(mut q_used_code) = encode(raw_used) else {
        return Err(raw_used);
    };
    let Some(mut q_used) = decode(q_used_code) else {
        return Err(raw_used);
    };
    if !(raw_used > 0.0
        && raw_total > 0.0
        && q_total > 0.0
        && raw_used.is_finite()
        && raw_total.is_finite()
        && q_total.is_finite())
    {
        return Err(q_used);
    }
    let raw_pct = (raw_used / raw_total * 100.0).min(100.0);
    let mut nudged = false;
    for _ in 0..rounds {
        let q_pct = (q_used / q_total * 100.0).min(100.0);
        if thresholds_match(raw_pct, q_pct) {
            break;
        }
        let mut moved = false;
        for thresh in [75.0, 85.0, 90.0] {
            let step = if raw_pct < thresh && q_pct >= thresh {
                (q_used_code > 1).then(|| q_used_code - 1)
            } else if raw_pct >= thresh && q_pct < thresh {
                Some(q_used_code + 1)
            } else {
                None
            };
            if let Some(code) = step
                && let Some(d) = decode(code)
            {
                q_used_code = code;
                q_used = d;
                nudged = true;
                moved = true;
                break;
            }
        }
        if !moved {
            break;
        }
    }
    Ok((raw_pct, q_used, nudged))
}

/// Memory in use on the fine grid (`encode_bytes_mag`), on the same side of each memory
/// event threshold as the reading; the reading itself when that takes more than the error
/// allowed and the total is stored exact.
pub(in crate::history) fn nudge_mem_used_for_thresholds(
    raw_used: f64,
    raw_total: f64,
    q_total: f64,
) -> f64 {
    let (raw_pct, q_used) = match nudge_on_grid(
        raw_used,
        raw_total,
        q_total,
        32,
        encode_bytes_mag,
        decode_bytes_mag,
    ) {
        Ok((raw_pct, q_used, _)) => (raw_pct, q_used),
        Err(v) => return v,
    };
    let q_pct = (q_used / q_total * 100.0).min(100.0);
    if (!thresholds_match(raw_pct, q_pct)
        || (q_used - raw_used).abs() > allowed_bytes_nudge_err(raw_used))
        && (q_total - raw_total).abs() <= 1e-9
    {
        return raw_used;
    }
    q_used
}

/// Memory in use on the frame grid (`encode_frame_bytes_mag`; the total is stored exact),
/// on the same side of each memory event threshold as the reading. When that takes more
/// than the frame's error allows, or cannot be done, the fine grid's value
/// (`nudge_mem_used_for_thresholds`) is kept instead.
pub(in crate::history) fn nudge_frame_mem_used_for_thresholds(
    raw_used: f64,
    raw_total: f64,
    q_total: f64,
) -> f64 {
    let (raw_pct, q_used, nudged) = match nudge_on_grid(
        raw_used,
        raw_total,
        q_total,
        16,
        encode_frame_bytes_mag,
        decode_frame_bytes_mag,
    ) {
        Ok(found) => found,
        Err(v) => return v,
    };
    let q_pct = (q_used / q_total * 100.0).min(100.0);
    if !thresholds_match(raw_pct, q_pct)
        || (nudged && (q_used - raw_used).abs() > allowed_bytes_nudge_err(raw_used))
    {
        return nudge_mem_used_for_thresholds(raw_used, raw_total, q_total);
    }
    q_used
}

const R_T0: i64 = A_M4 + 3;
const R_T1: i64 = R_T0 + TENTHS_CODES;
const R_T2: i64 = R_T1 + 2_480;
const R_T3: i64 = R_T2 + 30_950;
pub(super) const R_T4: i64 = R_T3 + 57_720;

/// Fine network byte-rate integer code (`0.0 => 0`, up to `2^62 B/s`) for `v6` & `SYS_ROLL`:
/// - `(0, 0.0625]`: 14-bit dyadic (`1..=A_M4`, `rel <= 3.05e-5`)
/// - `(0.0625, 0.1]`: `0.0125 B/s` (`A_M4..=R_T0`)
/// - `(0.1, 16]`: `0.1 B/s` + `0.95 B/s` guard (`R_T0..=R_T1`, `encode_tenths_with_guard`)
/// - `(16, 1,256]`: `0.5 B/s` (`R_T1..=R_T2`, max err `0.25 B/s`)
/// - `(1,256, 125,056]`: `4.0 B/s` (`R_T2..=R_T3`, max err `2.0 B/s`)
/// - `(125,056, 1 MiB]`: `16.0 B/s` (`R_T3..=R_T4`, max err `8.0 B/s`)
/// - `> 1 MiB`: 14-bit dyadic (`rel <= 3.05e-5`), preserving strict `<` / `==` / `>` at integer `MiB/s`.
#[inline]
pub(in crate::history) fn encode_rate_mag(a: f64) -> Option<i64> {
    if a <= 0.0 {
        return Some(0);
    }
    if a <= 0.0625 {
        return Some(encode_subtier_below(a, -4));
    }
    if a <= 0.1 {
        return Some(A_M4 + ((a - 0.0625) * 80.0).round_ties_even() as i64);
    }
    if a <= 16.0 {
        return Some(R_T0 + encode_tenths_with_guard(a));
    }
    if a <= 1_256.0 {
        return Some(R_T1 + ((a - 16.0) * 2.0).round_ties_even() as i64);
    }
    if a <= 125_056.0 {
        return Some(R_T2 + ((a - 1_256.0) * 0.25).round_ties_even() as i64);
    }
    let q = if a <= 1_048_576.0 {
        R_T3 + (((a - 125_056.0) * (1.0 / 16.0)).round_ties_even() as i64)
    } else {
        R_T4 + encode_dyadic_above::<14>(a, 20)?
    };
    Some(keep_side_of_whole_mib(a, q, decode_rate_mag))
}

/// `q`, the code of the rate `a`, moved one code towards `a` if it decodes to a whole
/// number of MiB/s that `a` is not: rates keep their side of whole-MiB/s thresholds.
#[inline]
fn keep_side_of_whole_mib(a: f64, q: i64, decode: impl Fn(i64) -> Option<f64>) -> i64 {
    if let Some(d) = decode(q)
        && (1_048_576.0..=16_384.0 * 1_048_576.0).contains(&d)
        && (d % 1_048_576.0) == 0.0
    {
        return q + i64::from(a > d) - i64::from(a < d);
    }
    q
}

#[inline]
pub(in crate::history) fn decode_rate_mag(mag: i64) -> Option<f64> {
    if mag == 0 {
        return Some(0.0);
    }
    if mag < 0 {
        return None;
    }
    if mag <= A_M4 {
        decode_subtier_below(mag, -4)
    } else if mag <= R_T0 {
        Some((5.0 + ((mag - A_M4) as f64)) / 80.0)
    } else if mag <= R_T1 {
        Some(decode_tenths_with_guard(mag - R_T0))
    } else if mag <= R_T2 {
        Some(16.0 + ((mag - R_T1) as f64) * 0.5)
    } else if mag <= R_T3 {
        Some(1_256.0 + ((mag - R_T2) as f64) * 4.0)
    } else if mag <= R_T4 {
        Some(125_056.0 + ((mag - R_T3) as f64) * 16.0)
    } else {
        decode_dyadic_above::<14>(mag - R_T4, 20)
    }
}

const FN_T0: i64 = A_M4 + 3;
const FN_T1: i64 = FN_T0 + TENTHS_CODES;
const FN_T2: i64 = FN_T1 + 112;
const FN_T3: i64 = FN_T2 + 564;
const FN_T4: i64 = FN_T3 + 15_475;
pub(super) const FN_T5: i64 = FN_T4 + 14_430;

/// Single-stage `v5` frame network byte-rate code (`Unit::NetworkRate` & `proc.net`,
/// supporting both `bit_rate` and `rate_shown_with`); the bounds after each step are
/// raw -> `v5` -> `v6` (`encode_rate_mag`):
/// - `(0, 0.0625]`: 14-bit dyadic (`1..=A_M4`)
/// - `(0.0625, 0.1]`: `0.0125 B/s` (`A_M4..=FN_T0`)
/// - `(0.1, 16]`: `0.1 B/s` + `0.95 B/s` guard (`FN_T0..=FN_T1`, `0.05 + 0.05 <= 0.1 B/s`)
/// - `(16, 128]`: `1.0 B/s` (`FN_T1..=FN_T2`, `0.5 + 0.25 <= 1.25 B/s`)
/// - `(128, 1,256]`: `2.0 B/s` (`FN_T2..=FN_T3`, `1.0 + 0.25 <= 1.25 B/s`)
/// - `(1,256, 125,056]`: `8.0 B/s` (`FN_T3..=FN_T4`, `4.0 + 2.0 <= 12.5 B/s`)
/// - `(125,056, 1,048,576]`: `64.0 B/s` (`FN_T4..=FN_T5`, `32.0 + 8.0 <= 100.0 B/s`)
/// - `> 1,048,576`: 14-bit dyadic (`rel <= 3.05e-5 < 1e-4`) + integer `MiB/s` guard.
#[inline]
pub(in crate::history) fn encode_frame_net_rate_mag(a: f64) -> Option<i64> {
    if a <= 0.0 {
        return Some(0);
    }
    if a <= 0.0625 {
        return Some(encode_subtier_below(a, -4));
    }
    if a <= 0.1 {
        return Some(A_M4 + ((a - 0.0625) * 80.0).round_ties_even() as i64);
    }
    if a <= 16.0 {
        return Some(FN_T0 + encode_tenths_with_guard(a));
    }
    if a <= 128.0 {
        return Some(FN_T1 + (a - 16.0).round_ties_even() as i64);
    }
    if a <= 1_256.0 {
        return Some(FN_T2 + ((a - 128.0) * 0.5).round_ties_even() as i64);
    }
    if a <= 125_056.0 {
        return Some(FN_T3 + ((a - 1_256.0) * (1.0 / 8.0)).round_ties_even() as i64);
    }
    let q = if a <= 1_048_576.0 {
        FN_T4 + (((a - 125_056.0) * (1.0 / 64.0)).round_ties_even() as i64)
    } else {
        FN_T5 + encode_dyadic_above::<14>(a, 20)?
    };
    Some(keep_side_of_whole_mib(a, q, decode_frame_net_rate_mag))
}

#[inline]
pub(in crate::history) fn decode_frame_net_rate_mag(mag: i64) -> Option<f64> {
    if mag == 0 {
        return Some(0.0);
    }
    if mag < 0 {
        return None;
    }
    if mag <= A_M4 {
        decode_subtier_below(mag, -4)
    } else if mag <= FN_T0 {
        Some((5.0 + ((mag - A_M4) as f64)) / 80.0)
    } else if mag <= FN_T1 {
        Some(decode_tenths_with_guard(mag - FN_T0))
    } else if mag <= FN_T2 {
        Some(16.0 + ((mag - FN_T1) as f64))
    } else if mag <= FN_T3 {
        Some(128.0 + ((mag - FN_T2) as f64) * 2.0)
    } else if mag <= FN_T4 {
        Some(1_256.0 + ((mag - FN_T3) as f64) * 8.0)
    } else if mag <= FN_T5 {
        Some(125_056.0 + ((mag - FN_T4) as f64) * 64.0)
    } else {
        decode_dyadic_above::<14>(mag - FN_T5, 20)
    }
}
