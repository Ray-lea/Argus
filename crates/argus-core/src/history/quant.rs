//! Precision-bounded quantizers, integer delta codecs, bitmask coders, varints,
//! and CRC-32C framing shared by history v5/v6 and process watch v2.
//!
//! Every history unit obeys the display-precision and relative-error contract:
//! - Exact preservation of `-inf` (device absent), `NaN` (no reading), and `0.0`
//!   (non-zero finite readings never collapse to zero).
//! - Unbiased round-to-nearest-even (`f64::round_ties_even` / IEEE-754 tie-to-even
//!   bit rounding) with error strictly `<= max(ui_min_display_step / 10, |v| * 1e-4)`,
//!   including fine sub-tiers near zero so tiny positive values do not bias sums.
//! - Strict `<` / `>=` side preservation across event detection thresholds
//!   (`75`, `85`, `90` for percent, celsius, and `memUsed / memTotal`; `1 B/s` and
//!   integer `MiB/s` thresholds including `15 MiB/s` and `80 MiB/s` for byte rates;
//!   `0.1, 0.3, 0.8, 2.0` for process power levels).
//! - Merged days quantize twice: a `v6` minute (or quarter-hour roll) re-quantizes the mean of
//!   `v5` frame values. Each `v6` grid contains its `v5` grid (constant readings re-encode
//!   exactly) and is fine enough that the two errors add up to no more than the bound; readings
//!   just below a threshold take a guard code half a step below it rather than a whole step,
//!   so the side is kept at the same error. Exceptions: the process disk/I/O rate tier
//!   `(1,256, 125,056] B/s` (`V6_BYTE_RATES`) and the minute mean of process memory, which
//!   reuses the `v5` memory grid (up to one `v5` step from the mean of the readings).

mod channel_units;
mod hash;
mod lossless;
mod magnitudes;
mod process;
mod tiers;
mod varint;

pub(super) use channel_units::*;
pub(super) use hash::*;
pub(super) use lossless::*;
pub(super) use magnitudes::*;
pub(super) use process::*;
pub(super) use tiers::*;
pub(super) use varint::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32c_matches_standard_check_value() {
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
        let mut long = Vec::with_capacity(1031);
        for i in 0..1031u32 {
            long.push((i.wrapping_mul(73) ^ (i >> 3)) as u8);
        }
        assert_eq!(crc32c(&long), crc32c_sw(0xffff_ffff, &long) ^ 0xffff_ffff);
    }

    #[test]
    fn every_unit_satisfies_error_bound_zero_preservation_thresholds_and_escapes() {
        let cases: &[(&str, f64, &[f64])] = &[
            (
                "percent",
                0.01,
                &[
                    0.0, 0.0004, 0.002, 0.05, 1.5, 57.3819, 74.998, 75.0, 84.999, 85.0, 89.997,
                    90.0, 100.0, 3.4e38,
                ],
            ),
            (
                "celsius",
                0.1,
                &[
                    0.0, 0.002, 21.37, 36.5, 52.449, 74.99, 84.99, 89.99, 90.0, 105.8, 3.4e38,
                ],
            ),
            (
                "watts",
                0.1,
                &[0.0, 0.001, 4.37, 9.99, 18.523, 65.0, 250.9, 3.4e38],
            ),
            (
                "milliwatts",
                10.0,
                &[-18_500.0, -5000.0, -0.4, 0.0, 5000.0, 45_123.7, 3.4e38],
            ),
            (
                "volts",
                0.0001,
                &[0.0, 0.00012, 0.61234, 1.18, 1.22, 1.25, 12.0456, 3.4e38],
            ),
            (
                "megahertz",
                1.0,
                &[0.0, 0.25, 800.0, 2431.6, 3600.2, 5487.9, 3.4e38],
            ),
            (
                "rpm",
                0.1,
                &[0.0, 0.05, 450.0, 1250.4, 2873.7, 25_000.0, 3.4e38],
            ),
            (
                "count",
                0.1,
                &[0.0, 0.02, 1.0, 42.2, 280.0, 3851.6, 142_389.4, 3.4e38],
            ),
            (
                "milliseconds",
                0.01,
                &[0.0, 0.002, 0.15, 4.738, 125.6, 3.4e38],
            ),
            (
                "bytes",
                10_000.0,
                &[
                    0.0,
                    3.0,
                    999.0,
                    4096.0,
                    65_536.0,
                    1_048_576.0,
                    (14u64 << 30) as f64 + 819.2,
                    (1u64 << 35) as f64 + 89.5,
                    1e25,
                ],
            ),
            (
                "bytesPerSecond",
                1.25,
                &[
                    0.0,
                    0.2,
                    0.99,
                    1.0,
                    333.333_34,
                    15.0 * 1_048_576.0 - 1.0,
                    15.0 * 1_048_576.0,
                    80.0 * 1_048_576.0 - 8.0,
                    80.0 * 1_048_576.0,
                    3_456_789_012.3,
                    1e25,
                ],
            ),
        ];

        assert!(canonicalize(UnitKind::Percent, 84.999) < 85.0);
        assert!(canonicalize(UnitKind::Celsius, 89.999) < 90.0);
        assert!(canonicalize(UnitKind::BytesPerSecond, 0.99) < 1.0);
        assert!(
            canonicalize(UnitKind::BytesPerSecond, 15.0 * 1_048_576.0 - 1.0) < 15.0 * 1_048_576.0
        );
        assert!(
            canonicalize(UnitKind::BytesPerSecond, 80.0 * 1_048_576.0 - 8.0) < 80.0 * 1_048_576.0
        );
        assert_eq!(
            canonicalize(UnitKind::BytesPerSecond, 15.0 * 1_048_576.0),
            15.0 * 1_048_576.0
        );

        for &(unit, step_tenth, vals) in cases {
            let kind = UnitKind::of(unit);
            let mut prev = f64::NEG_INFINITY;
            for &v in vals {
                let c = canonicalize(kind, v);
                if v == 0.0 {
                    assert_eq!(c, 0.0);
                    assert!(c.is_sign_positive());
                } else {
                    assert_ne!(c, 0.0, "non-zero {v} in {unit} collapsed to 0");
                }
                let a = v.abs();
                let ui_tenth = if unit == "percent" && a >= 10.0 {
                    0.1
                } else if unit == "watts" && a <= 10.0 {
                    0.01
                } else if unit == "bytes" {
                    if a >= 10.0 * 1_073_741_824.0 {
                        10_000_000.0
                    } else if a >= 1_073_741_824.0 {
                        1_000_000.0
                    } else if a > 1_048_576.0 {
                        10_000.0
                    } else if a > 1_024.0 {
                        100.0
                    } else {
                        0.1
                    }
                } else if unit == "bytesPerSecond" {
                    if a >= 1_048_576.0 {
                        1_250.0
                    } else if a >= 125_056.0 {
                        100.0
                    } else if a > 1_280.0 {
                        12.5
                    } else if a > 16.0 {
                        1.25
                    } else {
                        0.1
                    }
                } else {
                    step_tenth
                };
                let bound = ui_tenth.max(v.abs() * 1e-4);
                let err = (c - v).abs();
                assert!(
                    err <= bound + 1e-12,
                    "unit={unit} v={v} c={c} err={err} > bound={bound}"
                );
                let mut buf = Vec::new();
                put_channel_delta(&mut buf, kind, c, prev);
                let mut slice = buf.as_slice();
                let decoded = get_channel_delta(&mut slice, kind, prev).unwrap();
                assert!(slice.is_empty());
                assert_eq!(
                    decoded.to_bits(),
                    c.to_bits(),
                    "delta mismatch for {unit} {v}"
                );
                prev = c;
            }
            for special in [f64::NAN, f64::NEG_INFINITY] {
                let mut buf = Vec::new();
                put_channel_delta(&mut buf, kind, special, prev);
                let mut slice = buf.as_slice();
                let d = get_channel_delta(&mut slice, kind, prev).unwrap();
                assert!(slice.is_empty());
                if special.is_nan() {
                    assert!(d.is_nan());
                } else {
                    assert_eq!(d, f64::NEG_INFINITY);
                }
                prev = d;
            }
        }
    }

    #[test]
    fn u64_memory_delta_preserves_aligned_and_unaligned_exact_bytes() {
        let seq = [
            0u64,
            4096,
            8192,
            4097,
            999,
            3,
            1 << 30,
            (1 << 30) + 12 * 4096,
            u64::MAX - 7,
        ];
        let mut prev = 0;
        for &v in &seq {
            let mut buf = Vec::new();
            put_u64_mem_delta(&mut buf, v, prev);
            let mut slice = buf.as_slice();
            assert_eq!(get_u64_mem_delta(&mut slice, prev), Some(v));
            assert!(slice.is_empty());
            prev = v;
        }
    }

    fn promised_bound(unit: &str, v: f64) -> f64 {
        let a = v.abs();
        let tenth: f64 = match unit {
            "bytes" => {
                if a >= 10.0 * 1_073_741_824.0 {
                    10_000_000.0
                } else if a >= 1_073_741_824.0 {
                    1_000_000.0
                } else if a >= 1_000_000.0 {
                    10_000.0
                } else if a >= 1_000.0 {
                    100.0
                } else {
                    0.1
                }
            }
            "bytesPerSecond" => {
                if a <= 16.0 {
                    0.1
                } else if a < 1_250.0 {
                    1.25
                } else if a < 125_000.0 {
                    12.5
                } else if a < 1_000_000.0 {
                    100.0
                } else {
                    1_250.0
                }
            }
            "percent" => {
                if a >= 10.0 {
                    0.1
                } else {
                    0.01
                }
            }
            "celsius" => 0.1,
            "watts" => {
                if a > 10.0 {
                    0.1
                } else {
                    0.01
                }
            }
            "milliwatts" => 10.0,
            "volts" => 0.0001,
            "milliseconds" => 0.01,
            "megahertz" => 1.0,
            "rpm" | "count" => 0.1,
            "power" => 0.01,
            "procRate" => {
                if a <= 16.0 {
                    0.1
                } else if a < 1_000_000.0 {
                    100.0
                } else {
                    10_000.0
                }
            }
            _ => 0.0,
        };
        tenth.max(a * 1e-4)
    }

    #[test]
    fn all_units_sweep_tier_boundaries_monotonicity_and_error_bounds() {
        // A memory total off every grid, with memory in use just below 85 % of it
        // (84.9999687 %): the stored share must stay below the threshold.
        let raw_tot = 11_813_253_120.0_f64;
        let raw_used = 10_041_261_056.0_f64;
        assert_eq!(
            canonicalize_frame(FrameUnitKind::of_channel("bytes", "memTotal"), raw_tot),
            raw_tot
        );
        assert_eq!(
            canonicalize(UnitKind::of_channel("bytes", "memTotal"), raw_tot),
            raw_tot
        );
        let q_used_f = nudge_frame_mem_used_for_thresholds(raw_used, raw_tot, raw_tot);
        assert!(
            q_used_f / raw_tot * 100.0 < 85.0,
            "frame share crossed 85 %: {}",
            q_used_f / raw_tot * 100.0
        );
        assert!((q_used_f - raw_used).abs() <= promised_bound("bytes", raw_used));
        let q_used_v6 = nudge_mem_used_for_thresholds(raw_used, raw_tot, raw_tot);
        assert!(q_used_v6 / raw_tot * 100.0 < 85.0);
        assert!((q_used_v6 - raw_used).abs() <= promised_bound("bytes", raw_used));

        // Volts across the tier seam at 1.0 V (`0.999 .. 1.002 V` in 1e-6 steps).
        let mut prev_q = i64::MIN;
        let mut prev_d = f64::NEG_INFINITY;
        for k in 0..=3000 {
            let v = 0.999 + (k as f64) * 1e-6;
            let q = FrameUnitKind::Volts.encode_int_code(v).unwrap();
            let d = FrameUnitKind::Volts.decode_int_code(q).unwrap();
            assert!(
                q >= prev_q && d >= prev_d,
                "non-monotonic volts at v={v}: q={q} vs {prev_q}, d={d} vs {prev_d}"
            );
            assert!(
                (d - v).abs() <= promised_bound("volts", v) + 1e-15,
                "volts error at v={v}: d={d}, err={}",
                (d - v).abs()
            );
            prev_q = q;
            prev_d = d;
        }

        // Process disk and I/O byte rates (`quantize_proc_byte_rate_u32`): monotonic and within
        // `max(step / 10, |v| * 1e-4)` across every tier boundary.
        let mut prev_pq = 0u32;
        let mut prev_pd = 0.0_f64;
        for center in [
            0.0625_f64,
            0.1,
            1.0,
            16.0,
            1_024.0,
            1_250.0,
            1_256.0,
            118_797.0,
            125_000.0,
            125_056.0,
            1_000_000.0,
            1_048_576.0,
        ] {
            let step = (center * 1e-5).max(1e-4);
            for delta in -200..=200 {
                let v = (center + (delta as f64) * step).max(0.0);
                let q = quantize_proc_byte_rate_u32(v);
                let d = dequantize_proc_byte_rate_u32(q).unwrap();
                let bound = promised_bound("bytesPerSecond", v);
                assert!(
                    (d - v).abs() <= bound + 1e-12,
                    "proc byte-rate error at v={v}: d={d}, err={} > bound={bound}",
                    (d - v).abs()
                );
                if v >= prev_pd {
                    assert!(q >= prev_pq, "proc byte rate non-monotonic at v={v}");
                }
                prev_pq = q;
                prev_pd = v;
            }
            prev_pq = 0;
            prev_pd = 0.0;
        }

        // Tiny positive values stay within `max(step / 10, |v| * 1e-4)` each, without being
        // rounded up, and 1,000 varied idle values below `step / 10` sum to within
        // `max(step / 20, true_sum * 2 %)` of their true sum, in every unit.
        for (unit, step_tenth) in [
            ("percent", 0.01),
            ("celsius", 0.1),
            ("watts", 0.01),
            ("milliwatts", 10.0),
            ("volts", 0.0001),
            ("megahertz", 1.0),
            ("rpm", 0.1),
            ("count", 0.1),
            ("milliseconds", 0.01),
            ("bytes", 0.1),
            ("bytesPerSecond", 0.0125),
        ] {
            let fk = FrameUnitKind::of_channel(unit, "x");
            let uk = UnitKind::of(unit);
            assert_eq!(canonicalize_frame(fk, 0.0), 0.0);
            assert_eq!(canonicalize(uk, 0.0), 0.0);
            for scale in [1.0, 0.05, 0.002] {
                let mut true_sum = 0.0;
                let mut f_sum = 0.0;
                let mut u_sum = 0.0;
                for i in 1..=1000 {
                    let v = step_tenth * scale * (i as f64) / 1001.0;
                    let df = canonicalize_frame(fk, v);
                    let du = canonicalize(uk, v);
                    let bound = promised_bound(unit, v);
                    assert!((df - v).abs() <= bound, "frame {unit} v={v} -> {df}");
                    assert!((du - v).abs() <= bound, "unit {unit} v={v} -> {du}");
                    true_sum += v;
                    f_sum += df;
                    u_sum += du;
                }
                let sum_bound = (step_tenth * 0.5).max(true_sum * 0.02);
                assert!(
                    (f_sum - true_sum).abs() <= sum_bound + 1e-12,
                    "frame {unit} scale={scale}: f_sum={f_sum} vs {true_sum} (bound {sum_bound})"
                );
                assert!(
                    (u_sum - true_sum).abs() <= sum_bound + 1e-12,
                    "unit {unit} scale={scale}: u_sum={u_sum} vs {true_sum} (bound {sum_bound})"
                );
            }
        }

        // Every unit, densely around every tier boundary.
        let boundaries: &[f64] = &[
            1e-308,
            1e-45,
            1e-9,
            1.0 / 1024.0,
            0.001,
            0.015625,
            0.02,
            0.1,
            0.125,
            0.25,
            0.3,
            0.8,
            1.0,
            2.0,
            8.0,
            10.0,
            16.0,
            25.0,
            75.0,
            85.0,
            90.0,
            100.0,
            128.0,
            1_000.0,
            1_024.0,
            1_248.0,
            1_250.0,
            1_256.0,
            4_096.0,
            10_000.0,
            16_384.0,
            65_536.0,
            125_000.0,
            125_056.0,
            131_072.0,
            1_000_000.0,
            1_048_576.0,
            15.0 * 1_048_576.0,
            80.0 * 1_048_576.0,
            134_217_728.0,
            268_435_456.0,
            1_073_741_824.0,
            10_737_418_240.0,
            68_719_476_736.0,
            137_438_953_472.0,
            1e15,
        ];
        let mut samples = Vec::new();
        for &b in boundaries {
            for j in -25..=25 {
                let f = 1.0 + (j as f64) * 2e-5;
                let x = b * f;
                if x > 0.0 && x.is_finite() {
                    samples.push(x);
                }
            }
        }
        samples.sort_by(|a, b| a.total_cmp(b));
        samples.dedup_by(|a, b| a.to_bits() == b.to_bits());

        for unit in [
            "bytes",
            "bytesPerSecond",
            "percent",
            "celsius",
            "watts",
            "milliwatts",
            "volts",
            "megahertz",
            "rpm",
            "count",
            "milliseconds",
        ] {
            let fk = FrameUnitKind::of_channel(unit, "ch");
            let uk = UnitKind::of(unit);
            let mut last_fq = i64::MIN;
            let mut last_fd = f64::NEG_INFINITY;
            let mut last_uq = i64::MIN;
            let mut last_ud = f64::NEG_INFINITY;
            for &v in &samples {
                let fq = fk.encode_int_code(v).unwrap();
                let fd = fk.decode_int_code(fq).unwrap();
                let uq = uk.encode_int_code(v).unwrap();
                let ud = uk.decode_int_code(uq).unwrap();
                let two_stage = canonicalize(uk, fd);
                let bound = promised_bound(unit, v) + 1e-12;
                assert!(
                    fq >= last_fq && fd >= last_fd,
                    "frame {unit} non-monotonic at {v}"
                );
                assert!(
                    uq >= last_uq && ud >= last_ud,
                    "unit {unit} non-monotonic at {v}"
                );
                assert!(
                    (fd - v).abs() <= bound,
                    "frame {unit} v={v} fd={fd} err={} > {bound}",
                    (fd - v).abs()
                );
                assert!(
                    (ud - v).abs() <= bound,
                    "unit {unit} v={v} ud={ud} err={} > {bound}",
                    (ud - v).abs()
                );
                assert!(
                    (two_stage - v).abs() <= bound,
                    "two-stage {unit} v={v} got={two_stage} err={} > {bound}",
                    (two_stage - v).abs()
                );
                last_fq = fq;
                last_fd = fd;
                last_uq = uq;
                last_ud = ud;
            }
        }

        // A constant process network rate on `(128, 1,256] B/s` re-encodes exactly from the
        // frame grid to the minute grid, within 1.25 B/s of the reading.
        for k in 128..=1256 {
            let raw_rate = (k as f64) + 0.37;
            let v5_rate =
                dequantize_proc_net_rate_u32(quantize_proc_net_rate_u32(raw_rate)).unwrap();
            let min_sum = v5_rate * 60_000.0;
            let v6_q = quantize_v6_proc_net_rate_u32(min_sum / 60_000.0);
            let v6_rate = dequantize_v6_proc_net_rate_u32(v6_q).unwrap();
            let dec_sum = v6_rate * 60_000.0;
            assert_eq!(
                dec_sum.to_bits(),
                min_sum.to_bits(),
                "second rounding on {raw_rate}"
            );
            assert!(
                (v6_rate - raw_rate).abs() <= 1.25,
                "rate err > 1.25 at {raw_rate}"
            );
        }
    }
}
