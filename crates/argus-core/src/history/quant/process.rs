//! Quantizers of process fields: memory, percentages, power and byte rates, each on the
//! frame grid and on the minute grid that contains it.

use super::*;

/// What rounding took from the small readings of one program's processes in a frame, field
/// by field (`diffuse_idle_val`): carried to the next process, so that a thousand idle
/// processes add up to what they used while most of them still store `0`.
#[derive(Default, Clone, Copy)]
pub(in crate::history) struct IdleResidualAcc {
    pub(in crate::history) cpu: f64,
    pub(in crate::history) gpu: f64,
    pub(in crate::history) power: f64,
    pub(in crate::history) io: f64,
    pub(in crate::history) read: f64,
    pub(in crate::history) write: f64,
    pub(in crate::history) net: f64,
}

/// `v` quantized with what rounding took from the readings before it (`res`) added, if it
/// is below `threshold`; `res` keeps what rounding takes now.
#[inline]
pub(in crate::history) fn diffuse_idle_val(
    v: f64,
    res: &mut f64,
    threshold: f64,
    quant: impl FnOnce(f64) -> f64,
) -> f64 {
    if !(v > 0.0 && v < threshold && v.is_finite()) {
        return v;
    }
    let adj = v + *res;
    let qv = if adj <= 0.0 { 0.0 } else { quant(adj) };
    *res = adj - qv;
    qv
}

/// The idle tier of a process quantizer: `(0, n / scale]` in steps of `1 / scale`, as the
/// `n` codes that end at `anchor`.
#[inline]
fn quantize_idle(v: f64, scale: f64, n: u32, anchor: u32) -> u32 {
    let k = ((v * scale).round_ties_even() as u32).min(n);
    if k == 0 { 0 } else { anchor - n + k }
}

/// The value of a code up to `anchor` (`quantize_idle`); `None` below the idle tier.
#[inline]
fn dequantize_idle(q: u32, scale: f64, n: u32, anchor: u32) -> Option<f64> {
    let base = anchor - n;
    (q > base).then(|| f64::from(q - base) * (1.0 / scale))
}

pub(in crate::history) const PROC_MEM_ZERO_ANCHOR: u32 = 10_168; // 16 MiB baseline anchor

const PM_T1: u32 = 1_024;
const PM_T2: u32 = PM_T1 + 8_184; // 1 MiB (`128 B` step on `1 KiB..1 MiB`, error up to 64 B)
const PM_T3: u32 = PM_T2 + 8_128; // 128 MiB (`16 KiB` step)
const PM_T4: u32 = PM_T3 + 24_576; // 1 GiB (`dyadic13`)
const PM_T5: u32 = PM_T4 + 9_216; // 10 GiB (`1 MiB` step)
const PM_T6: u32 = PM_T5 + 13_824; // 64 GiB (`4 MiB` step)

/// Process `u64` memory quantizer (`mem`, `gpu_mem`): exact `0..=1,024`, `128 B` step on `1 KiB..1 MiB`
/// (error up to `64 B`, within the `100 B` the display needs; exact on whole `4 KiB` pages), `16 KiB` step on `1 MiB..128 MiB`,
/// `dyadic13` / `1 MiB` / `4 MiB` / `dyadic14` above `128 MiB`.
#[inline]
pub(in crate::history) fn quantize_mem_u64(v: u64) -> u32 {
    if v == 0 {
        return 0;
    }
    if v <= 1_024 {
        return v as u32;
    }
    let a = v as f64;
    if v <= 1_048_576 {
        return PM_T1 + (((a - 1_024.0) * (1.0 / 128.0)).round_ties_even() as u32);
    }
    if v <= 134_217_728 {
        return PM_T2 + (((a - 1_048_576.0) * (1.0 / 16_384.0)).round_ties_even() as u32);
    }
    if v <= 1_073_741_824 {
        return PM_T3 + (encode_dyadic_above::<13>(a, 27).unwrap_or(0) as u32);
    }
    if v <= 10_737_418_240 {
        return PM_T4 + (((a - 1_073_741_824.0) * (1.0 / 1_048_576.0)).round_ties_even() as u32);
    }
    if v <= 68_719_476_736 {
        return PM_T5 + (((a - 10_737_418_240.0) * (1.0 / 4_194_304.0)).round_ties_even() as u32);
    }
    match encode_dyadic_above::<14>(a, 36) {
        Some(d) => PM_T6.saturating_add(u32::try_from(d).unwrap_or(425_984)),
        None => PM_T6 + (62 - 36) * 16_384,
    }
}

#[inline]
pub(in crate::history) fn dequantize_mem_u64(q: u32) -> Option<u64> {
    if q == 0 {
        return Some(0);
    }
    if q <= PM_T1 {
        return Some(u64::from(q));
    }
    let f = if q <= PM_T2 {
        1_024.0 + f64::from(q - PM_T1) * 128.0
    } else if q <= PM_T3 {
        1_048_576.0 + f64::from(q - PM_T2) * 16_384.0
    } else if q <= PM_T4 {
        decode_dyadic_above::<13>(i64::from(q - PM_T3), 27)?
    } else if q <= PM_T5 {
        1_073_741_824.0 + f64::from(q - PM_T4) * 1_048_576.0
    } else if q <= PM_T6 {
        10_737_418_240.0 + f64::from(q - PM_T5) * 4_194_304.0
    } else {
        decode_dyadic_above::<14>(i64::from(q - PM_T6), 36)?
    };
    if !(0.0..=(u64::MAX as f64)).contains(&f) {
        return None;
    }
    Some(f.round_ties_even() as u64)
}

pub(in crate::history) const PROC_NET_RATE_ZERO_ANCHOR: u32 = A_M4 as u32;

const PB_T0: u32 = (A_M4 + 3) as u32;
const PB_T1: u32 = PB_T0 + TENTHS_CODES as u32;
const PB_T1B: u32 = PB_T1 + 1_240;

pub(in crate::history) const PROC_BYTE_RATE_ZERO_ANCHOR: u32 = A_M4 as u32;

/// Steps and code boundaries of the two wide linear tiers of a process byte-rate grid
/// (`(1,256, 125,056]` and `(125,056, 1,048,576]`); every other tier is shared.
#[derive(Clone, Copy)]
struct ByteRateGrid {
    mid_step: f64,
    high_step: f64,
    /// First code of the `(125,056, 1 MiB]` tier.
    t1c: u32,
    /// First code of the dyadic tier above `1 MiB`.
    t2: u32,
}

impl ByteRateGrid {
    const fn new(mid_step: u32, high_step: u32) -> Self {
        let t1c = PB_T1B + (125_056 - 1_256) / mid_step;
        Self {
            mid_step: mid_step as f64,
            high_step: high_step as f64,
            t1c,
            t2: t1c + (1_048_576 - 125_056) / high_step,
        }
    }
}

/// `v5` frame grid: `20 B/s` and `128 B/s` (max error `10 B/s` and `64 B/s`).
const V5_BYTE_RATES: ByteRateGrid = ByteRateGrid::new(20, 128);
/// `v6` minute grid: `20 B/s` and `64 B/s`, both containing every `v5` value, so constant `v5`
/// values re-encode exactly and a minute mean of `v5` values gets at most half a `v6` step more.
/// Raw -> `v5` -> `v6` stays within `64 + 32 <= 100 B/s` on `(125,056, 1,048,576]`. On
/// `(1,256, 125,056]` it reaches `10 + 10 = 20 B/s`: within the `100 B/s` that the whole-KB/s
/// display of process disk/I/O rates needs (`procRate`), over the `12.5 B/s` of the network
/// bit-rate display (`bytesPerSecond`); a `5 B/s` step (`10 + 2.5 B/s`) meets that too, for
/// about `0.9 %` more merged bytes with every process recorded.
const V6_BYTE_RATES: ByteRateGrid = ByteRateGrid::new(20, 64);

#[inline]
fn quantize_byte_rate_on(v: f64, grid: ByteRateGrid) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.0625 {
        let k = (v * 16.0).round_ties_even() as u32;
        return if k == 0 { 0 } else { A_M4 as u32 };
    }
    if v <= 0.1 {
        return (A_M4 as u32) + (((v - 0.0625) * 80.0).round_ties_even() as u32);
    }
    if v <= 16.0 {
        return PB_T0 + encode_tenths_with_guard(v) as u32;
    }
    if v <= 1_256.0 {
        return PB_T1 + ((v - 16.0).round_ties_even() as u32);
    }
    if v <= 125_056.0 {
        return PB_T1B + (((v - 1_256.0) / grid.mid_step).round_ties_even() as u32);
    }
    if v <= 1_048_576.0 {
        return grid.t1c + (((v - 125_056.0) / grid.high_step).round_ties_even() as u32);
    }
    match encode_dyadic_above::<14>(v, 20) {
        Some(d) => grid.t2.saturating_add(u32::try_from(d).unwrap_or(688_128)),
        None => grid.t2 + (62 - 20) * 16_384,
    }
}

#[inline]
fn dequantize_byte_rate_on(q: u32, grid: ByteRateGrid) -> Option<f64> {
    if q == 0 {
        return Some(0.0);
    }
    if q <= A_M4 as u32 {
        (q == A_M4 as u32).then_some(0.0625)
    } else if q <= PB_T0 {
        Some((5.0 + f64::from(q - A_M4 as u32)) / 80.0)
    } else if q <= PB_T1 {
        Some(decode_tenths_with_guard(i64::from(q - PB_T0)))
    } else if q <= PB_T1B {
        Some(16.0 + f64::from(q - PB_T1))
    } else if q <= grid.t1c {
        Some(1_256.0 + f64::from(q - PB_T1B) * grid.mid_step)
    } else if q <= grid.t2 {
        Some(125_056.0 + f64::from(q - grid.t1c) * grid.high_step)
    } else {
        decode_dyadic_above::<14>(i64::from(q - grid.t2), 20)
    }
}

/// Single-stage `v5` process disk/I/O byte-rate code (`proc.io`, `proc.disk_read`,
/// `proc.disk_write`):
/// - `(0, 0.0625]`: `0.0625 B/s` (`0` or `A_M4`) + per-program `< 0.1 B/s` error diffusion
/// - `(0.0625, 0.1]`: `0.0125 B/s` (`A_M4..=PB_T0`)
/// - `(0.1, 16]`: `0.1 B/s` + `0.95 B/s` guard (`PB_T0..=PB_T1`, `encode_tenths_with_guard`)
/// - `(16, 1,256]`: `1.0 B/s` (`PB_T1..=PB_T1B`, max error `0.5 B/s`)
/// - `(1,256, 125,056]`: `20.0 B/s` (max error `10 B/s`)
/// - `(125,056, 1,048,576]`: `128.0 B/s` (max error `64 B/s`)
/// - `> 1,048,576`: 14-bit dyadic (`rel <= 3.05e-5`).
///
/// A minute merge re-quantizes the mean of these values on the `quantize_v6_proc_byte_rate_u32`
/// grid, which contains them; the sum of both errors stays within `0.1`, `1.25`, `20` and
/// `100 B/s` and `1e-4` relative (`0.05 + 0.05`, `0.5 + 0.5`, `10 + 10`, `64 + 32`,
/// `3.05e-5 * 2`; see `V6_BYTE_RATES` for the `20 B/s`).
#[inline]
pub(in crate::history) fn quantize_proc_byte_rate_u32(v: f64) -> u32 {
    quantize_byte_rate_on(v, V5_BYTE_RATES)
}

#[inline]
pub(in crate::history) fn dequantize_proc_byte_rate_u32(q: u32) -> Option<f64> {
    dequantize_byte_rate_on(q, V5_BYTE_RATES)
}

#[inline]
pub(in crate::history) fn quantize_proc_net_rate_u32(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.0625 {
        return quantize_idle(v, 128.0, 8, A_M4 as u32);
    }
    let max_code = (FN_T5 + (62 - 20) * 16_384) as u32;
    match encode_frame_net_rate_mag(v) {
        Some(q) => u32::try_from(q).unwrap_or(max_code),
        None => max_code,
    }
}

#[inline]
pub(in crate::history) fn dequantize_proc_net_rate_u32(q: u32) -> Option<f64> {
    if q == 0 {
        return Some(0.0);
    }
    if q <= A_M4 as u32 {
        return dequantize_idle(q, 128.0, 8, A_M4 as u32);
    }
    decode_frame_net_rate_mag(i64::from(q))
}

pub(in crate::history) const PROC_PCT_ZERO_ANCHOR: u32 = A_M6 as u32;
pub(in crate::history) const PROC_V6_PCT_ZERO_ANCHOR: u32 = A_M6 as u32;

const PPCT_T2: u32 = (A_M6 as u32) + 8_191;
const PPCT_MAX_CODE: u32 = PPCT_T2 + (62 - 7) * 16_384;

/// Quantize non-negative `v5` process percentage (`cpu`, `gpu`), using `1/64 %` across
/// `(0.015625, 128.0]%` so multi-frame trend averages crossing `< 10%` stay `<= 0.01%`.
#[inline]
pub(in crate::history) fn quantize_pct(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.015625 {
        return quantize_idle(v, 256.0, 4, A_M6 as u32);
    }
    if v <= 128.0 {
        return (A_M6 as u32) + (((v - 0.015625) * 64.0).round_ties_even() as u32);
    }
    match encode_dyadic_above::<14>(v, 7) {
        Some(d) => PPCT_T2
            .saturating_add(u32::try_from(d).unwrap_or(PPCT_MAX_CODE))
            .min(PPCT_MAX_CODE),
        None => PPCT_MAX_CODE,
    }
}

#[inline]
pub(in crate::history) fn dequantize_pct(q: u32) -> f64 {
    if q == 0 {
        return 0.0;
    }
    if q <= A_M6 as u32 {
        return dequantize_idle(q, 256.0, 4, A_M6 as u32).unwrap_or(0.0);
    }
    if q <= PPCT_T2 {
        return 0.015625 + f64::from(q - A_M6 as u32) / 64.0;
    }
    decode_dyadic_above::<14>(i64::from(q - PPCT_T2), 7).unwrap_or(0.0)
}

/// Fine `v6` minute process percentage quantizer (`1/256 %` `< 10%`, `1/32 %` `10..128%`,
/// exact sub-lattice of `v5` `quantize_pct` so constant 5s-frame percentages have zero
/// second-stage rounding and varying percentages satisfy `<= 0.01%` / `<= 0.10%` two-stage).
#[inline]
pub(in crate::history) fn quantize_v6_pct(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.015625 {
        return quantize_idle(v, 256.0, 4, A_M6 as u32);
    }
    let max_pct_code = UnitKind::Percent
        .encode_int_code(((1u64 << 62) as f64) * (1.0 - 1e-12))
        .and_then(|q| u32::try_from(q).ok())
        .unwrap_or(PPCT_MAX_CODE);
    if let Some(q) = UnitKind::Percent.encode_int_code(v) {
        u32::try_from(q).unwrap_or(max_pct_code).min(max_pct_code)
    } else {
        max_pct_code
    }
}

#[inline]
pub(in crate::history) fn dequantize_v6_pct(q: u32) -> f64 {
    if q == 0 {
        return 0.0;
    }
    if q <= A_M6 as u32 {
        return dequantize_idle(q, 256.0, 4, A_M6 as u32).unwrap_or(0.0);
    }
    UnitKind::Percent
        .decode_int_code(i64::from(q))
        .unwrap_or(0.0)
}

const PP_T1: u32 = (A_M6 + 7) as u32;
/// Process power thresholds (`BOUNDS`) and their index on the `v5` `0.01 W` grid from `0.02 W`.
const PP_GUARDS: [(f64, u32); 4] = [(0.1, 8), (0.3, 28), (0.8, 78), (2.0, 198)];
const PP_T2: u32 = PP_T1 + 1_598 + PP_GUARDS.len() as u32;
const V6P_T2: u32 = PP_T1 + 3_196;

pub(in crate::history) const PROC_POWER_ZERO_ANCHOR: u32 = A_M6 as u32;
pub(in crate::history) const PROC_V6_POWER_ZERO_ANCHOR: u32 = A_M6 as u32;

/// Offset of `v` in the `v5` power tier `(0.02, 16]`: the `0.01 W` grid with a guard code
/// `b - 0.005 W` just below each threshold `b`. A reading in `[b - 0.005, b)` takes the guard
/// instead of a whole step down, so it stays below `b` with error `< 0.005 W` like every other
/// reading of the tier, and the `v6` minute (`0.005 W` grid, which contains the guards) adds at
/// most `0.005 W` more.
#[inline]
fn encode_power_hundredths(v: f64) -> u32 {
    let k = ((v - 0.02) * 100.0).round_ties_even() as u32;
    let mut offset = k;
    for &(b, kb) in &PP_GUARDS {
        if k > kb || (k == kb && v >= b) {
            offset += 1;
        }
    }
    offset
}

/// Decodes `encode_power_hundredths` as an exact quotient, so a threshold decodes to the same
/// `f64` as its literal (`0.02 + 0.78` would land one ulp below `0.8`).
#[inline]
fn decode_power_hundredths(offset: u32) -> f64 {
    let mut k = offset;
    for &(_, kb) in &PP_GUARDS {
        if k < kb {
            break;
        }
        if k == kb {
            return f64::from(3 + 2 * kb) / 200.0;
        }
        k -= 1;
    }
    (2.0 + f64::from(k)) / 100.0
}

/// Quantize process power estimate (`BOUNDS = [0.1, 0.3, 0.8, 2.0]`):
/// - `(0, 0.015625]`: `1/256 W` compact idle grid (`0` included) + per-program error diffusion
/// - `(0.015625, 0.02]`: `1/1600` (`0.000625`) step (`A_M6..=PP_T1`)
/// - `(0.02, 16.0]`: `0.01` step + a `b - 0.005` guard below each of `[0.1, 0.3, 0.8, 2.0]`
///   (`PP_T1..=PP_T2`, `encode_power_hundredths`, preserving `<` / `>=` across them)
/// - `> 16.0`: 14-bit dyadic step (`rel <= 3.05e-5 < 1e-4`).
#[inline]
pub(in crate::history) fn quantize_proc_power(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.015625 {
        quantize_idle(v, 256.0, 4, A_M6 as u32)
    } else if v <= 0.02 {
        (A_M6 as u32) + (((v - 0.015625) * 1_600.0).round_ties_even() as u32)
    } else if v <= 16.0 {
        PP_T1 + encode_power_hundredths(v)
    } else {
        match encode_dyadic_above::<14>(v, 4) {
            Some(d) => PP_T2.saturating_add(u32::try_from(d).unwrap_or(1_000_000)),
            None => PP_T2 + (62 - 4) * 16_384,
        }
    }
}

#[inline]
pub(in crate::history) fn dequantize_proc_power(code: u32) -> Option<f64> {
    if code == 0 {
        return Some(0.0);
    }
    if code <= A_M6 as u32 {
        dequantize_idle(code, 256.0, 4, A_M6 as u32)
    } else if code <= PP_T1 {
        Some((25.0 + f64::from(code - A_M6 as u32)) / 1_600.0)
    } else if code <= PP_T2 {
        Some(decode_power_hundredths(code - PP_T1))
    } else {
        decode_dyadic_above::<14>(i64::from(code - PP_T2), 4)
    }
}

/// Fine `v6` process power quantizer (`0.005 W` step on `(0.02, 16.0]`, which contains every
/// `v5` value, guards included, so two-stage `v5 -> v6` error stays `<= 0.005 + 0.0025 W`, and
/// `< 0.005 + 0.005 W` for a mean just below a threshold that steps down to `b - 0.005`).
#[inline]
pub(in crate::history) fn quantize_v6_proc_power(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.015625 {
        quantize_idle(v, 256.0, 4, A_M6 as u32)
    } else if v <= 0.02 {
        (A_M6 as u32) + (((v - 0.015625) * 1_600.0).round_ties_even() as u32)
    } else if v <= 16.0 {
        let mut q = PP_T1 + (((v - 0.02) * 200.0).round_ties_even() as u32);
        for (b, qb) in [
            (0.1, PP_T1 + 16),
            (0.3, PP_T1 + 56),
            (0.8, PP_T1 + 156),
            (2.0, PP_T1 + 396),
        ] {
            if q == qb && v < b {
                q -= 1;
            }
        }
        q
    } else {
        match encode_dyadic_above::<14>(v, 4) {
            Some(d) => V6P_T2.saturating_add(u32::try_from(d).unwrap_or(1_000_000)),
            None => V6P_T2 + (62 - 4) * 16_384,
        }
    }
}

#[inline]
pub(in crate::history) fn dequantize_v6_proc_power(code: u32) -> Option<f64> {
    if code == 0 {
        return Some(0.0);
    }
    if code <= A_M6 as u32 {
        dequantize_idle(code, 256.0, 4, A_M6 as u32)
    } else if code <= PP_T1 {
        Some((25.0 + f64::from(code - A_M6 as u32)) / 1_600.0)
    } else if code <= V6P_T2 {
        Some((4.0 + f64::from(code - PP_T1)) / 200.0)
    } else {
        decode_dyadic_above::<14>(i64::from(code - V6P_T2), 4)
    }
}

pub(in crate::history) const PROC_V6_NET_RATE_ZERO_ANCHOR: u32 = A_M4 as u32;
pub(in crate::history) const PROC_V6_BYTE_RATE_ZERO_ANCHOR: u32 = A_M4 as u32;

/// `v6` minute process disk/I/O byte-rate code: the `quantize_proc_byte_rate_u32` tiers with
/// `64 B/s` on `(125,056, 1,048,576]` (`V6_BYTE_RATES`).
#[inline]
pub(in crate::history) fn quantize_v6_proc_byte_rate_u32(v: f64) -> u32 {
    quantize_byte_rate_on(v, V6_BYTE_RATES)
}

#[inline]
pub(in crate::history) fn dequantize_v6_proc_byte_rate_u32(q: u32) -> Option<f64> {
    dequantize_byte_rate_on(q, V6_BYTE_RATES)
}

#[inline]
pub(in crate::history) fn quantize_v6_proc_net_rate_u32(v: f64) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        return 0;
    }
    if v <= 0.0625 {
        return quantize_idle(v, 128.0, 8, A_M4 as u32);
    }
    let max_code = (R_T4 + (62 - 20) * 16_384) as u32;
    match encode_rate_mag(v) {
        Some(q) => u32::try_from(q).unwrap_or(max_code),
        None => max_code,
    }
}

#[inline]
pub(in crate::history) fn dequantize_v6_proc_net_rate_u32(q: u32) -> Option<f64> {
    if q == 0 {
        return Some(0.0);
    }
    if q <= A_M4 as u32 {
        return dequantize_idle(q, 128.0, 8, A_M4 as u32);
    }
    decode_rate_mag(i64::from(q))
}
