//! System channel values by unit: the fine grid of minutes and summaries (`UnitKind`), the
//! frame grid (`FrameUnitKind`), and the token that stores a changed value.

use super::*;

const UP_T2: i64 = A_M6 + 32_764; // 0.015625..128% at `1/256 %` (exact sub-lattice of `1/64 %`, `< 0.01%` everywhere)
const UC_T1: i64 = A_M3 + 16_382 + 2 * UC_GUARDS.len() as i64; // 0.125..1024 °C at `1/16 °C` + guards (`0.0625 + 0.03125 <= 0.10 °C` two-stage)
/// Celsius event thresholds and their `1/16 °C` grid index (`(t - 0.125) * 16`).
const UC_GUARDS: [(f64, i64); 3] = [(75.0, 1_198), (85.0, 1_358), (90.0, 1_438)];
const UC_GUARD_HALF_STEP: f64 = 1.0 / 32.0;

/// Offset of `a` in the `v6` Celsius tier `(0.125, 1,024]`: the `1/16 °C` grid, with two extra
/// codes around each threshold `t` (`t - 1/32`, `t`, `t + 1/32`). A positive reading within
/// `1/32 °C` of `t` that is not exactly `t` takes the guard code on its own side, so it keeps
/// its side of `t` with error `<= 1/32 °C` (a plain one-step nudge would cost up to `1/16 °C`
/// and, after the `v5` frame's `1/16 °C`, break the `0.1 °C` bound).
#[inline]
fn encode_celsius_sixteenths(a: f64, guard: bool) -> i64 {
    let k = ((a - 0.125) * 16.0).round_ties_even() as i64;
    let mut offset = k;
    for &(t, kt) in &UC_GUARDS {
        if k > kt {
            offset += 2;
        } else if k == kt {
            offset += if !guard || a == t {
                1
            } else if a < t {
                0
            } else {
                2
            };
        }
    }
    offset
}

#[inline]
fn decode_celsius_sixteenths(offset: i64) -> f64 {
    let mut k = offset;
    for &(t, kt) in &UC_GUARDS {
        if k < kt {
            break;
        }
        match k - kt {
            0 => return t - UC_GUARD_HALF_STEP,
            1 => return t,
            2 => return t + UC_GUARD_HALF_STEP,
            _ => k -= 2,
        }
    }
    0.125 + (k as f64) / 16.0
}
const UW_T1: i64 = A_M6 + 32_764; // 0.015625..128 W at `1/256 W`
const UW_T2: i64 = UW_T1 + 14_336; // 128..1024 W at `1/16 W`
const UMW_T1: i64 = A0 + 508;
const UMW_T2: i64 = UMW_T1 + 8_176; // 128..65536 mW at `8.0 mW` (`4.0 + 4.0 <= 10.0 mW` two-stage)
const UV_T1: i64 = A_M10 + 32_736;
const UMHZ_T1: i64 = A0 + 32_766; // 1..16384 MHz at `0.5 MHz` (`0.75 + 0.25 <= 1.0 MHz` two-stage)
const UR_T1: i64 = A_M2 + 32_760;
const UMS_T1: i64 = A_M6 + 32_764;

/// Fine channel unit quantizer used by `v6` minutes and `V5_SYS_ROLL` / `V6_SYS_ROLL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::history) enum UnitKind {
    Bytes,
    BytesPerSecond,
    Percent,
    Celsius,
    Watts,
    Milliwatts,
    Volts,
    Megahertz,
    Rpm,
    Count,
    Milliseconds,
    RawF32,
    ExactF64,
}

impl UnitKind {
    pub(in crate::history) fn of(unit: &str) -> Self {
        match unit {
            "bytes" => Self::Bytes,
            "bytesPerSecond" => Self::BytesPerSecond,
            "percent" => Self::Percent,
            "celsius" => Self::Celsius,
            "watts" => Self::Watts,
            "milliwatts" => Self::Milliwatts,
            "volts" => Self::Volts,
            "megahertz" => Self::Megahertz,
            "rpm" => Self::Rpm,
            "count" => Self::Count,
            "milliseconds" => Self::Milliseconds,
            _ => Self::RawF32,
        }
    }

    #[inline]
    pub(in crate::history) fn of_channel(unit: &str, key: &str) -> Self {
        if key == "memTotal" {
            Self::ExactF64
        } else {
            Self::of(unit)
        }
    }

    #[inline]
    pub(in crate::history) fn zero_anchor_code(self) -> i64 {
        match self {
            Self::Bytes | Self::Celsius => A_M3,
            Self::BytesPerSecond => A_M4,
            Self::Milliwatts | Self::Megahertz => A0,
            Self::Percent | Self::Watts | Self::Milliseconds => A_M6,
            Self::Volts => A_M10,
            Self::Rpm | Self::Count => A_M2,
            Self::RawF32 | Self::ExactF64 => 0,
        }
    }

    #[inline]
    pub(in crate::history) fn encode_int_code(self, v: f64) -> Option<i64> {
        if !v.is_finite() {
            return None;
        }
        if v == 0.0 {
            return Some(0);
        }
        let sign = if v < 0.0 { -1i64 } else { 1i64 };
        let a = v.abs();
        let mag = match self {
            Self::Bytes => encode_bytes_mag(a)?,
            Self::BytesPerSecond => encode_rate_mag(a)?,
            Self::Percent => {
                let mut m = if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 128.0 {
                    A_M6 + ((a - 0.015625) * 256.0).round_ties_even() as i64
                } else {
                    UP_T2 + encode_dyadic_above::<14>(a, 7)?
                };
                if sign > 0 {
                    for (t, mt) in [
                        (75.0, A_M6 + 19_196),
                        (85.0, A_M6 + 21_756),
                        (90.0, A_M6 + 23_036),
                    ] {
                        if m == mt {
                            if a < t {
                                m -= 1;
                            } else if a > t {
                                m += 1;
                            }
                        }
                    }
                }
                m
            }
            Self::Celsius => {
                if a <= 0.125 {
                    encode_subtier_below(a, -3)
                } else if a <= 1_024.0 {
                    A_M3 + encode_celsius_sixteenths(a, sign > 0)
                } else {
                    UC_T1 + encode_dyadic_above::<14>(a, 10)?
                }
            }
            Self::Watts => {
                if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 128.0 {
                    A_M6 + ((a - 0.015625) * 256.0).round_ties_even() as i64
                } else if a <= 1_024.0 {
                    UW_T1 + ((a - 128.0) * 16.0).round_ties_even() as i64
                } else {
                    UW_T2 + encode_dyadic_above::<14>(a, 10)?
                }
            }
            Self::Milliwatts => {
                if a <= 1.0 {
                    encode_subtier_below(a, 0)
                } else if a <= 128.0 {
                    A0 + ((a - 1.0) * 4.0).round_ties_even() as i64
                } else if a <= 65_536.0 {
                    UMW_T1 + ((a - 128.0) * 0.125).round_ties_even() as i64
                } else {
                    UMW_T2 + encode_dyadic_above::<14>(a, 16)?
                }
            }
            Self::Volts => {
                const V_ANCHOR: f64 = 1.0 / 1024.0;
                if a <= V_ANCHOR {
                    encode_subtier_below(a, -10)
                } else if a <= 1.0 {
                    A_M10 + ((a - V_ANCHOR) * 32_768.0).round_ties_even() as i64
                } else {
                    UV_T1 + encode_dyadic_above::<15>(a, 0)?
                }
            }
            Self::Megahertz => {
                if a <= 1.0 {
                    encode_subtier_below(a, 0)
                } else if a <= 16_384.0 {
                    A0 + ((a - 1.0) * 2.0).round_ties_even() as i64
                } else {
                    UMHZ_T1 + encode_dyadic_above::<14>(a, 14)?
                }
            }
            Self::Rpm | Self::Count => {
                if a <= 0.25 {
                    encode_subtier_below(a, -2)
                } else if a <= 1_024.0 {
                    A_M2 + ((a - 0.25) * 32.0).round_ties_even() as i64
                } else {
                    UR_T1 + encode_dyadic_above::<15>(a, 10)?
                }
            }
            Self::Milliseconds => {
                if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 128.0 {
                    A_M6 + ((a - 0.015625) * 256.0).round_ties_even() as i64
                } else {
                    UMS_T1 + encode_dyadic_above::<15>(a, 7)?
                }
            }
            Self::RawF32 | Self::ExactF64 => return None,
        };
        Some(if mag == 0 { 0 } else { sign * mag })
    }

    #[inline]
    pub(in crate::history) fn decode_int_code(self, q: i64) -> Option<f64> {
        if q == 0 {
            return Some(0.0);
        }
        let sign = if q < 0 { -1.0 } else { 1.0 };
        let mag = i64::try_from(q.unsigned_abs()).ok()?;
        let a = match self {
            Self::Bytes => decode_bytes_mag(mag)?,
            Self::BytesPerSecond => decode_rate_mag(mag)?,
            Self::Percent => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= UP_T2 {
                    0.015625 + ((mag - A_M6) as f64) / 256.0
                } else {
                    decode_dyadic_above::<14>(mag - UP_T2, 7)?
                }
            }
            Self::Celsius => {
                if mag <= A_M3 {
                    decode_subtier_below(mag, -3)?
                } else if mag <= UC_T1 {
                    decode_celsius_sixteenths(mag - A_M3)
                } else {
                    decode_dyadic_above::<14>(mag - UC_T1, 10)?
                }
            }
            Self::Watts => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= UW_T1 {
                    0.015625 + ((mag - A_M6) as f64) / 256.0
                } else if mag <= UW_T2 {
                    128.0 + ((mag - UW_T1) as f64) / 16.0
                } else {
                    decode_dyadic_above::<14>(mag - UW_T2, 10)?
                }
            }
            Self::Milliwatts => {
                if mag <= A0 {
                    decode_subtier_below(mag, 0)?
                } else if mag <= UMW_T1 {
                    1.0 + ((mag - A0) as f64) * 0.25
                } else if mag <= UMW_T2 {
                    128.0 + ((mag - UMW_T1) as f64) * 8.0
                } else {
                    decode_dyadic_above::<14>(mag - UMW_T2, 16)?
                }
            }
            Self::Volts => {
                const V_ANCHOR: f64 = 1.0 / 1024.0;
                if mag <= A_M10 {
                    decode_subtier_below(mag, -10)?
                } else if mag <= UV_T1 {
                    V_ANCHOR + ((mag - A_M10) as f64) / 32_768.0
                } else {
                    decode_dyadic_above::<15>(mag - UV_T1, 0)?
                }
            }
            Self::Megahertz => {
                if mag <= A0 {
                    decode_subtier_below(mag, 0)?
                } else if mag <= UMHZ_T1 {
                    1.0 + ((mag - A0) as f64) * 0.5
                } else {
                    decode_dyadic_above::<14>(mag - UMHZ_T1, 14)?
                }
            }
            Self::Rpm | Self::Count => {
                if mag <= A_M2 {
                    decode_subtier_below(mag, -2)?
                } else if mag <= UR_T1 {
                    0.25 + ((mag - A_M2) as f64) / 32.0
                } else {
                    decode_dyadic_above::<15>(mag - UR_T1, 10)?
                }
            }
            Self::Milliseconds => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= UMS_T1 {
                    0.015625 + ((mag - A_M6) as f64) / 256.0
                } else {
                    decode_dyadic_above::<15>(mag - UMS_T1, 7)?
                }
            }
            Self::RawF32 | Self::ExactF64 => return None,
        };
        let v = sign * a;
        v.is_finite().then_some(v)
    }
}

const FP0_T1: i64 = A_M6 + 639; // 10.0% at `1/64 %` step
const FP0_POS_T2: i64 = FP0_T1 + 947; // 128.0% at `1/8 %` step + 3 threshold guards
const FP0_NEG_T2: i64 = FP0_T1 + 944; // -128.0% at `1/8 %` step
const FW0_T1: i64 = A_M6 + 639; // 10.0 W at `1/64 W` step
const FW0_T2: i64 = FW0_T1 + 8_112; // 1,024.0 W at `1/8 W` step
const FC_POS_T1: i64 = A_M3 + 1_026;
const FC_NEG_T1: i64 = A_M3 + 1_023;
const FC_POS_T2: i64 = FC_POS_T1 + 7_168;
const FC_NEG_T2: i64 = FC_NEG_T1 + 7_168;
const FMW_T1: i64 = A0 + 508;
const FMW_T2: i64 = FMW_T1 + 8_176;
const FV_T1: i64 = A_M10 + 8_184;
const FMHZ_T1: i64 = A0 + 10_922;
const FR_T1: i64 = A_M2 + 8_190;
const FMS_T1: i64 = A_M6 + 8_191;

/// Single-stage `v5` frame channel quantizer (`S_frame <= 1.5 * E_allowed`, leaving `>= 0.25 * E_allowed`
/// margin so two-stage `v5 -> v6` and `v5 -> SYS_ROLL` queries also strictly obey `<= 1.0 * E_allowed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::history) enum FrameUnitKind {
    Bytes,
    NetBytesPerSecond,
    Percent,
    FinePercent,
    Celsius,
    Watts,
    Milliwatts,
    Volts,
    Megahertz,
    Rpm,
    Count,
    Milliseconds,
    RawF32,
    ExactF64,
}

impl FrameUnitKind {
    pub(in crate::history) fn of_channel(unit: &str, key: &str) -> Self {
        if key == "memTotal" {
            return Self::ExactF64;
        }
        if key == "cpuPeak" && unit == "percent" {
            return Self::FinePercent;
        }
        match unit {
            "bytes" => Self::Bytes,
            "bytesPerSecond" => Self::NetBytesPerSecond,
            "percent" => Self::Percent,
            "celsius" => Self::Celsius,
            "watts" => Self::Watts,
            "milliwatts" => Self::Milliwatts,
            "volts" => Self::Volts,
            "megahertz" => Self::Megahertz,
            "rpm" => Self::Rpm,
            "count" => Self::Count,
            "milliseconds" => Self::Milliseconds,
            _ => Self::RawF32,
        }
    }

    #[inline]
    pub(in crate::history) fn zero_anchor_code(self) -> i64 {
        match self {
            Self::Bytes | Self::Celsius => A_M3,
            Self::NetBytesPerSecond => A_M4,
            Self::Milliwatts | Self::Megahertz => A0,
            Self::Percent | Self::FinePercent | Self::Watts | Self::Milliseconds => A_M6,
            Self::Volts => A_M10,
            Self::Rpm | Self::Count => A_M2,
            Self::RawF32 | Self::ExactF64 => 0,
        }
    }

    #[inline]
    pub(in crate::history) fn encode_int_code(self, v: f64) -> Option<i64> {
        if !v.is_finite() {
            return None;
        }
        if v == 0.0 {
            return Some(0);
        }
        let sign = if v < 0.0 { -1i64 } else { 1i64 };
        let a = v.abs();
        let mag = match self {
            Self::Bytes => encode_frame_bytes_mag(a)?,
            Self::NetBytesPerSecond => encode_frame_net_rate_mag(a)?,
            Self::FinePercent => {
                return UnitKind::Percent.encode_int_code(v);
            }
            Self::Percent => {
                if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 10.0 {
                    A_M6 + ((a - 0.015625) * 64.0).round_ties_even() as i64
                } else if a <= 128.0 {
                    if sign > 0 {
                        FP0_T1 + encode_eighth_with_thresholds(a, 10.0, 520, 600, 640)
                    } else {
                        FP0_T1 + ((a - 10.0) * 8.0).round_ties_even() as i64
                    }
                } else {
                    let base = if sign > 0 { FP0_POS_T2 } else { FP0_NEG_T2 };
                    base + encode_dyadic_above::<14>(a, 7)?
                }
            }
            Self::Celsius => {
                if a <= 0.125 {
                    encode_subtier_below(a, -3)
                } else if a <= 128.0 {
                    if sign > 0 {
                        A_M3 + encode_eighth_with_thresholds(a, 0.125, 599, 679, 719)
                    } else {
                        A_M3 + ((a - 0.125) * 8.0).round_ties_even() as i64
                    }
                } else if a <= 1_024.0 {
                    let base = if sign > 0 { FC_POS_T1 } else { FC_NEG_T1 };
                    base + ((a - 128.0) * 8.0).round_ties_even() as i64
                } else {
                    let base = if sign > 0 { FC_POS_T2 } else { FC_NEG_T2 };
                    base + encode_dyadic_above::<14>(a, 10)?
                }
            }
            Self::Watts => {
                if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 10.0 {
                    A_M6 + ((a - 0.015625) * 64.0).round_ties_even() as i64
                } else if a <= 1_024.0 {
                    FW0_T1 + ((a - 10.0) * 8.0).round_ties_even() as i64
                } else {
                    FW0_T2 + encode_dyadic_above::<14>(a, 10)?
                }
            }
            Self::Milliwatts => {
                if a <= 1.0 {
                    encode_subtier_below(a, 0)
                } else if a <= 128.0 {
                    A0 + ((a - 1.0) * 4.0).round_ties_even() as i64
                } else if a <= 65_536.0 {
                    FMW_T1 + ((a - 128.0) * 0.125).round_ties_even() as i64
                } else {
                    FMW_T2 + encode_dyadic_above::<14>(a, 16)?
                }
            }
            Self::Volts => {
                const V_ANCHOR: f64 = 1.0 / 1024.0;
                if a <= V_ANCHOR {
                    encode_subtier_below(a, -10)
                } else if a <= 1.0 {
                    A_M10 + ((a - V_ANCHOR) * 8_192.0).round_ties_even() as i64
                } else {
                    FV_T1 + encode_dyadic_above::<13>(a, 0)?
                }
            }
            Self::Megahertz => {
                if a <= 1.0 {
                    encode_subtier_below(a, 0)
                } else if a <= 16_384.0 {
                    A0 + ((a - 1.0) * (1.0 / 1.5)).round_ties_even() as i64
                } else {
                    FMHZ_T1 + encode_dyadic_above::<14>(a, 14)?
                }
            }
            Self::Rpm | Self::Count => {
                if a <= 0.25 {
                    encode_subtier_below(a, -2)
                } else if a <= 1_024.0 {
                    A_M2 + ((a - 0.25) * 8.0).round_ties_even() as i64
                } else {
                    FR_T1 + encode_dyadic_above::<13>(a, 10)?
                }
            }
            Self::Milliseconds => {
                if a <= 0.015625 {
                    encode_subtier_below(a, -6)
                } else if a <= 128.0 {
                    A_M6 + ((a - 0.015625) * 64.0).round_ties_even() as i64
                } else {
                    FMS_T1 + encode_dyadic_above::<13>(a, 7)?
                }
            }
            Self::RawF32 | Self::ExactF64 => return None,
        };
        Some(if mag == 0 { 0 } else { sign * mag })
    }

    #[inline]
    pub(in crate::history) fn decode_int_code(self, q: i64) -> Option<f64> {
        if q == 0 {
            return Some(0.0);
        }
        let sign = if q < 0 { -1.0 } else { 1.0 };
        let mag = i64::try_from(q.unsigned_abs()).ok()?;
        let a = match self {
            Self::Bytes => decode_frame_bytes_mag(mag)?,
            Self::NetBytesPerSecond => decode_frame_net_rate_mag(mag)?,
            Self::FinePercent => {
                return UnitKind::Percent.decode_int_code(q);
            }
            Self::Percent => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= FP0_T1 {
                    0.015625 + ((mag - A_M6) as f64) / 64.0
                } else if sign > 0.0 && mag <= FP0_POS_T2 {
                    decode_eighth_with_thresholds(mag - FP0_T1, 10.0, 520, 600, 640)
                } else if sign < 0.0 && mag <= FP0_NEG_T2 {
                    10.0 + ((mag - FP0_T1) as f64) * 0.125
                } else {
                    let base = if sign > 0.0 { FP0_POS_T2 } else { FP0_NEG_T2 };
                    decode_dyadic_above::<14>(mag - base, 7)?
                }
            }
            Self::Celsius => {
                if mag <= A_M3 {
                    decode_subtier_below(mag, -3)?
                } else if sign > 0.0 && mag <= FC_POS_T1 {
                    decode_eighth_with_thresholds(mag - A_M3, 0.125, 599, 679, 719)
                } else if sign < 0.0 && mag <= FC_NEG_T1 {
                    0.125 + ((mag - A_M3) as f64) * 0.125
                } else if sign > 0.0 && mag <= FC_POS_T2 {
                    128.0 + ((mag - FC_POS_T1) as f64) * 0.125
                } else if sign < 0.0 && mag <= FC_NEG_T2 {
                    128.0 + ((mag - FC_NEG_T1) as f64) * 0.125
                } else {
                    let base = if sign > 0.0 { FC_POS_T2 } else { FC_NEG_T2 };
                    decode_dyadic_above::<14>(mag - base, 10)?
                }
            }
            Self::Watts => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= FW0_T1 {
                    0.015625 + ((mag - A_M6) as f64) / 64.0
                } else if mag <= FW0_T2 {
                    10.0 + ((mag - FW0_T1) as f64) * 0.125
                } else {
                    decode_dyadic_above::<14>(mag - FW0_T2, 10)?
                }
            }
            Self::Milliwatts => {
                if mag <= A0 {
                    decode_subtier_below(mag, 0)?
                } else if mag <= FMW_T1 {
                    1.0 + ((mag - A0) as f64) * 0.25
                } else if mag <= FMW_T2 {
                    128.0 + ((mag - FMW_T1) as f64) * 8.0
                } else {
                    decode_dyadic_above::<14>(mag - FMW_T2, 16)?
                }
            }
            Self::Volts => {
                const V_ANCHOR: f64 = 1.0 / 1024.0;
                if mag <= A_M10 {
                    decode_subtier_below(mag, -10)?
                } else if mag <= FV_T1 {
                    V_ANCHOR + ((mag - A_M10) as f64) / 8_192.0
                } else {
                    decode_dyadic_above::<13>(mag - FV_T1, 0)?
                }
            }
            Self::Megahertz => {
                if mag <= A0 {
                    decode_subtier_below(mag, 0)?
                } else if mag <= FMHZ_T1 {
                    1.0 + ((mag - A0) as f64) * 1.5
                } else {
                    decode_dyadic_above::<14>(mag - FMHZ_T1, 14)?
                }
            }
            Self::Rpm | Self::Count => {
                if mag <= A_M2 {
                    decode_subtier_below(mag, -2)?
                } else if mag <= FR_T1 {
                    0.25 + ((mag - A_M2) as f64) * 0.125
                } else {
                    decode_dyadic_above::<13>(mag - FR_T1, 10)?
                }
            }
            Self::Milliseconds => {
                if mag <= A_M6 {
                    decode_subtier_below(mag, -6)?
                } else if mag <= FMS_T1 {
                    0.015625 + ((mag - A_M6) as f64) / 64.0
                } else {
                    decode_dyadic_above::<13>(mag - FMS_T1, 7)?
                }
            }
            Self::RawF32 | Self::ExactF64 => return None,
        };
        let v = sign * a;
        v.is_finite().then_some(v)
    }
}

/// A channel grid, fine (`UnitKind`) or of frames (`FrameUnitKind`): the value codecs
/// below are the same on both.
trait ChannelGrid: Copy {
    fn encode_int_code(self, v: f64) -> Option<i64>;
    fn decode_int_code(self, q: i64) -> Option<f64>;
    fn zero_anchor_code(self) -> i64;
    /// Values off every grid that are kept as `f32`.
    fn is_raw_f32(self) -> bool;
}

impl ChannelGrid for UnitKind {
    #[inline]
    fn encode_int_code(self, v: f64) -> Option<i64> {
        UnitKind::encode_int_code(self, v)
    }
    #[inline]
    fn decode_int_code(self, q: i64) -> Option<f64> {
        UnitKind::decode_int_code(self, q)
    }
    #[inline]
    fn zero_anchor_code(self) -> i64 {
        UnitKind::zero_anchor_code(self)
    }
    #[inline]
    fn is_raw_f32(self) -> bool {
        self == Self::RawF32
    }
}

impl ChannelGrid for FrameUnitKind {
    #[inline]
    fn encode_int_code(self, v: f64) -> Option<i64> {
        FrameUnitKind::encode_int_code(self, v)
    }
    #[inline]
    fn decode_int_code(self, q: i64) -> Option<f64> {
        FrameUnitKind::decode_int_code(self, q)
    }
    #[inline]
    fn zero_anchor_code(self) -> i64 {
        FrameUnitKind::zero_anchor_code(self)
    }
    #[inline]
    fn is_raw_f32(self) -> bool {
        self == Self::RawF32
    }
}

/// The value a reading is stored as on the grid of `kind`: `NaN` and `-inf` stay, `+inf`
/// becomes `NaN`, and values off the grid are kept as they are (as `f32` if `RawF32`).
#[inline]
fn canonical_on(kind: impl ChannelGrid, v: f64) -> f64 {
    if !v.is_finite() {
        return if v == f64::NEG_INFINITY {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        };
    }
    if v == 0.0 {
        return 0.0;
    }
    if let Some(q) = kind.encode_int_code(v)
        && let Some(d) = kind.decode_int_code(q)
    {
        return d;
    }
    if kind.is_raw_f32() {
        let f = f64::from(v as f32);
        if f.is_finite() {
            return f;
        }
    }
    v
}

/// The grid code of `prev` that a change is stored against.
#[inline]
fn delta_base(kind: impl ChannelGrid, prev: f64) -> i64 {
    match kind.encode_int_code(prev) {
        Some(0) | None => kind.zero_anchor_code(),
        Some(c) => c,
    }
}

/// See `put_channel_delta`.
#[inline]
fn put_delta_on(out: &mut Vec<u8>, kind: impl ChannelGrid, v: f64, prev: f64) {
    if v.is_nan() {
        out.push(1);
        return;
    }
    if !v.is_finite() {
        out.push(2);
        return;
    }
    if v == 0.0 {
        out.push(0);
        return;
    }
    if let Some(q) = kind.encode_int_code(v)
        && kind
            .decode_int_code(q)
            .is_some_and(|d| d.to_bits() == v.to_bits())
        && let Some(diff) = q.checked_sub(delta_base(kind, prev))
        && let Some(code) = zigzag_encode(diff).checked_add(4)
    {
        put_uvar(out, code);
        return;
    }
    out.push(3);
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn get_delta_on(raw: &mut &[u8], kind: impl ChannelGrid, prev: f64) -> Option<f64> {
    match get_uvar(raw)? {
        0 => Some(0.0),
        1 => Some(f64::NAN),
        2 => Some(f64::NEG_INFINITY),
        3 => {
            let (b, r) = raw.split_at_checked(8)?;
            *raw = r;
            let v = f64::from_le_bytes(b.try_into().ok()?);
            (v.is_finite() && v != 0.0).then_some(v)
        }
        c => {
            let q = delta_base(kind, prev).checked_add(zigzag_decode(c - 4))?;
            kind.decode_int_code(q)
        }
    }
}

/// `v` as the frame grid stores it.
pub(in crate::history) fn canonicalize_frame(kind: FrameUnitKind, v: f64) -> f64 {
    canonical_on(kind, v)
}

/// `v` as the fine grid of minutes and summaries stores it.
pub(in crate::history) fn canonicalize(kind: UnitKind, v: f64) -> f64 {
    canonical_on(kind, v)
}

/// `put_channel_delta` on the frame grid.
pub(in crate::history) fn put_frame_channel_delta(
    out: &mut Vec<u8>,
    kind: FrameUnitKind,
    v: f64,
    prev: f64,
) {
    put_delta_on(out, kind, v, prev);
}

pub(in crate::history) fn get_frame_channel_delta(
    raw: &mut &[u8],
    kind: FrameUnitKind,
    prev: f64,
) -> Option<f64> {
    get_delta_on(raw, kind, prev)
}

/// Writes a changed channel value (`v != prev`) as one token, the same for every unit:
/// - `0`: `0.0`
/// - `1`: `NaN`
/// - `2`: `-inf`
/// - `3`: the `f64` itself, 8 bytes (values off the grid: `RawF32`, `ExactF64`, beyond
///   `2^62`)
/// - `>= 4`: `zigzag(q - pq) + 4`, the change of grid code from `prev`'s.
pub(in crate::history) fn put_channel_delta(out: &mut Vec<u8>, kind: UnitKind, v: f64, prev: f64) {
    put_delta_on(out, kind, v, prev);
}

pub(in crate::history) fn get_channel_delta(
    raw: &mut &[u8],
    kind: UnitKind,
    prev: f64,
) -> Option<f64> {
    get_delta_on(raw, kind, prev)
}

/// `v` as the change of grid code up from `base` (`v >= base`, such as a high over a low),
/// plus one: no sign bit to spend. `0` and the 8-byte `f64` when it is off the grid.
pub(in crate::history) fn put_nonneg_channel_span(
    out: &mut Vec<u8>,
    kind: UnitKind,
    v: f64,
    base: f64,
) {
    if v.is_finite()
        && base.is_finite()
        && let (Some(qv), Some(qb)) = (kind.encode_int_code(v), kind.encode_int_code(base))
        && kind
            .decode_int_code(qv)
            .is_some_and(|d| d.to_bits() == v.to_bits())
        && qv >= qb
        && let Ok(diff) = u64::try_from(qv - qb)
        && let Some(code) = diff.checked_add(1)
    {
        put_uvar(out, code);
        return;
    }
    out.push(0);
    out.extend_from_slice(&v.to_le_bytes());
}

pub(in crate::history) fn get_nonneg_channel_span(
    raw: &mut &[u8],
    kind: UnitKind,
    base: f64,
) -> Option<f64> {
    let code = get_uvar(raw)?;
    if code == 0 {
        let (b, r) = raw.split_at_checked(8)?;
        *raw = r;
        let v = f64::from_le_bytes(b.try_into().ok()?);
        return v.is_finite().then_some(v);
    }
    let diff = i64::try_from(code - 1).ok()?;
    let qb = kind.encode_int_code(base)?;
    let qv = qb.checked_add(diff)?;
    kind.decode_int_code(qv)
}
