//! Precision of merged days. A value is quantized when its frame is recorded (`v5`) and again
//! when the day is merged into minutes (`v6`) and quarter-hour rolls; the merged value must stay
//! within the documented bound of its unit (`promised_bound` in the `quant.rs` tests) of the
//! mean of the raw readings, over the whole range of every quantizer tier.
//!
//! The model tests drive the quantizers the way the merge does (mean of the `v5` values of a
//! minute, then the `v6` quantizer) with adversarial minutes: neighbouring grid values whose
//! readings all round the same way by almost half a step, mixed in every proportion so the
//! mean lands anywhere on the finer `v6` grid. Minutes stay inside one tier: a minute whose
//! readings straddle a tier boundary takes the coarser side's error, which is a property of
//! the grids, not of the merge. Not covered: the minute mean of process memory, which reuses
//! the `v5` memory grid (up to one `v5` step), and disk totals, the sum of separately
//! quantized reads and writes.

use super::super::quant::*;
use super::*;

const PRECISION_DAY: i64 = 20_772;

/// The worst `|merged - truth| / bound` seen for one quantity and tier.
#[derive(Default)]
struct Worst {
    ratio: f64,
    truth: f64,
    merged: f64,
    frames: Vec<f64>,
}

impl Worst {
    fn track(&mut self, frames: &[f64], merged: f64, truth: f64, bound: f64) {
        // A `NaN` merged value counts as the worst.
        let ratio = (merged - truth).abs() / bound;
        let ratio = if ratio.is_nan() { f64::INFINITY } else { ratio };
        if ratio > self.ratio {
            self.ratio = ratio;
            self.truth = truth;
            self.merged = merged;
            self.frames.clear();
            self.frames.extend_from_slice(frames);
            self.frames.dedup();
        }
    }
}

/// Collects every tier over its bound, so one run reports all of them.
#[derive(Default)]
struct Report(Vec<String>);

impl Report {
    fn check(&mut self, label: &str, w: &Worst) {
        // `1e-9` absorbs floating-point noise of a mean that lands exactly on the bound.
        if w.ratio > 1.0 + 1e-9 {
            self.0.push(format!(
                "{label}: error {:.4} x bound (truth {}, merged {}, readings {:?})",
                w.ratio, w.truth, w.merged, w.frames
            ));
        }
    }

    fn assert_within_bounds(self) {
        assert!(
            self.0.is_empty(),
            "merged values over their bound:\n{}",
            self.0.join("\n")
        );
    }
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// The merge's mean of `v5` values: frame rates weighted by the frame length, as in `Totals`.
fn merge_mean(v5: &[f64]) -> f64 {
    v5.iter().map(|v| v * FRAME_MS as f64).sum::<f64>() / (v5.len() as f64 * FRAME_MS as f64)
}

/// A `v5` grid: `round(x)` is the stored value of a reading `x`, `up(g)` the next grid value
/// above the grid value `g`.
struct Grid<'a> {
    round: &'a dyn Fn(f64) -> f64,
    up: &'a dyn Fn(f64) -> f64,
}

/// Minutes of `1..=12` readings inside `(lo, hi]`, passed to `f`:
/// - for points across the tier (linear and logarithmic) and around `special` values (event
///   thresholds and their guards), readings of two neighbouring grid values `g0 < g1`, all
///   offset the same way by up to half a step, `k` of `n` on `g1`;
/// - pairs of readings near each `special` value at fixed fractions of a step, which reach
///   the asymmetric rounding of guard codes;
/// - pseudo-random minutes.
fn tier_minutes(lo: f64, hi: f64, grid: &Grid, special: &[f64], mut f: impl FnMut(&[f64])) {
    const POINTS: usize = 160;
    const COUNTS: [usize; 8] = [12, 11, 8, 7, 5, 3, 2, 1];
    let inside = |r: f64| r > lo && r <= hi;
    let mut frames = Vec::with_capacity(12);
    let mut points: Vec<f64> = (0..=POINTS)
        .flat_map(|i| {
            let t = i as f64 / POINTS as f64;
            [lo + (hi - lo) * t, lo * (hi / lo).powf(t)]
        })
        .collect();
    for &s in special {
        points.extend([s * (1.0 - 1e-12), s, s * (1.0 + 1e-12)]);
    }
    for &x in points.iter().filter(|&&x| inside(x)) {
        let g0 = (grid.round)(x);
        let g1 = (grid.up)(g0);
        let s0 = g1 - g0;
        let s1 = (grid.up)(g1) - g1;
        for side in [-1.0, 1.0] {
            for frac in [0.999_999, 0.5] {
                // Offsets towards the neighbour on `side`, by up to half of that gap.
                let (d0, d1) = if side > 0.0 {
                    (frac * s0 * 0.5, frac * s1 * 0.5)
                } else {
                    let below0 = g0 - (grid.round)(g0 - s0 * 0.5 - f64::EPSILON * g0.abs());
                    (-frac * below0.min(s0) * 0.5, -frac * s0 * 0.5)
                };
                let (r0, r1) = (g0 + d0, g1 + d1);
                if !inside(r0) || !inside(r1) {
                    continue;
                }
                for n in COUNTS {
                    for k in 0..=n {
                        frames.clear();
                        frames.extend((0..n).map(|j| if j < k { r1 } else { r0 }));
                        f(&frames);
                    }
                }
            }
        }
    }
    for &s in special.iter().filter(|&&s| inside(s)) {
        let g = (grid.round)(s);
        let step = (grid.up)(g) - g;
        let raws: Vec<f64> = [
            -1.49, -0.99, -0.51, -0.5, -0.49, -0.25, -0.01, -1e-9, 0.0, 1e-9, 0.01, 0.25, 0.49,
            0.5, 0.51, 0.99,
        ]
        .iter()
        .map(|d| s + d * step)
        .filter(|&r| inside(r))
        .collect();
        for &a in &raws {
            for &b in &raws {
                for n in [12, 11, 7, 3, 2, 1] {
                    for k in 0..=n {
                        frames.clear();
                        frames.extend((0..n).map(|j| if j < k { a } else { b }));
                        f(&frames);
                    }
                }
            }
        }
    }
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15 ^ lo.to_bits() ^ hi.to_bits().rotate_left(17));
    for _ in 0..3_000 {
        let x = if rng.unit() < 0.5 {
            lo + (hi - lo) * rng.unit()
        } else {
            lo * (hi / lo).powf(rng.unit())
        };
        let g = (grid.round)(x);
        let width = ((grid.up)(g) - g) * (1.0 + 3.0 * rng.unit());
        let n = 1 + (rng.unit() * 12.0) as usize;
        frames.clear();
        for _ in 0..n.min(12) {
            frames.push((x + width * (rng.unit() - 0.5)).clamp(lo.next_up(), hi));
        }
        f(&frames);
    }
}

/// Checks the merged minute mean `v6(mean(v5(readings)))` of one quantity over tiers.
fn check_minute_means(
    report: &mut Report,
    label: &str,
    unit: &str,
    tiers: &[(f64, f64)],
    special: &[f64],
    grid: &Grid,
    v6: &dyn Fn(f64) -> f64,
) {
    for &(lo, hi) in tiers {
        let mut w = Worst::default();
        let mut v5 = Vec::with_capacity(12);
        tier_minutes(lo, hi, grid, special, |frames| {
            v5.clear();
            v5.extend(frames.iter().map(|&r| (grid.round)(r)));
            let truth = mean(frames);
            w.track(frames, v6(merge_mean(&v5)), truth, unit_bound(unit, truth));
        });
        report.check(&format!("{label} ({lo}, {hi}]"), &w);
    }
}

/// A `v5` process quantizer as a `Grid` closure pair over its integer codes.
macro_rules! code_grid {
    ($quantize:expr, $dequantize:expr) => {
        (
            |x: f64| $dequantize($quantize(x)).unwrap(),
            |g: f64| $dequantize($quantize(g) + 1).unwrap(),
        )
    };
}

#[test]
fn merged_process_rates_shares_and_power_stay_within_unit_bounds() {
    let mut report = Report::default();

    // Disk read/write and I/O rates.
    let (round, up) = code_grid!(quantize_proc_byte_rate_u32, dequantize_proc_byte_rate_u32);
    let byte_grid = Grid {
        round: &round,
        up: &up,
    };
    let byte_v6 = |m| dequantize_v6_proc_byte_rate_u32(quantize_v6_proc_byte_rate_u32(m)).unwrap();
    check_minute_means(
        &mut report,
        "process disk/I/O rate",
        "bytesPerSecond",
        &[
            (0.1, 16.0),
            (16.0, 1_256.0),
            (125_056.0, 1_048_576.0),
            (1_048_576.0, 1e11),
        ],
        &[0.95, 1.0],
        &byte_grid,
        &byte_v6,
    );
    // `(1,256, 125,056]` keeps the `v5` `20 B/s` grid in `v6` (`V6_BYTE_RATES`): up to
    // `10 + 10 B/s`, within the whole-KB/s display bound but not the `12.5 B/s` bit-rate one.
    check_minute_means(
        &mut report,
        "process disk/I/O rate",
        "procRate",
        &[(1_256.0, 125_056.0)],
        &[],
        &byte_grid,
        &byte_v6,
    );

    // Network rates.
    let (round, up) = code_grid!(quantize_proc_net_rate_u32, dequantize_proc_net_rate_u32);
    check_minute_means(
        &mut report,
        "process network rate",
        "bytesPerSecond",
        &[
            (0.1, 16.0),
            (16.0, 128.0),
            (128.0, 1_256.0),
            (1_256.0, 125_056.0),
            (125_056.0, 1_048_576.0),
            (1_048_576.0, 1e11),
        ],
        &[0.95, 1.0],
        &Grid {
            round: &round,
            up: &up,
        },
        &|m| dequantize_v6_proc_net_rate_u32(quantize_v6_proc_net_rate_u32(m)).unwrap(),
    );

    // CPU, GPU and per-adapter GPU shares (one quantizer); `cpuMax` is the one-reading case.
    let (round, up) = (
        |x: f64| dequantize_pct(quantize_pct(x)),
        |g: f64| dequantize_pct(quantize_pct(g) + 1),
    );
    check_minute_means(
        &mut report,
        "process CPU/GPU share",
        "percent",
        &[(0.015625, 10.0), (10.0, 128.0), (128.0, 1e5)],
        &[75.0, 85.0, 90.0],
        &Grid {
            round: &round,
            up: &up,
        },
        &|m| dequantize_v6_pct(quantize_v6_pct(m)),
    );

    // Power estimate, with its `0.1 / 0.3 / 0.8 / 2.0 W` classes.
    let (round, up) = code_grid!(quantize_proc_power, dequantize_proc_power);
    check_minute_means(
        &mut report,
        "process power",
        "power",
        &[(0.02, 16.0), (16.0, 1e5)],
        &[0.1, 0.3, 0.8, 2.0],
        &Grid {
            round: &round,
            up: &up,
        },
        &|m| dequantize_v6_proc_power(quantize_v6_proc_power(m)).unwrap(),
    );

    report.assert_within_bounds();
}

/// System channels, `v5` frame grid then the `v6` minute band (`canonicalize_v6_sys_band`).
const SYSTEM_TIERS: &[(&str, &str, f64, f64)] = &[
    ("cpu", "percent", 0.015625, 10.0),
    ("cpu", "percent", 10.0, 128.0),
    ("cpu", "percent", 128.0, 1e5),
    ("cpuPeak", "percent", 0.015625, 10.0),
    ("cpuPeak", "percent", 10.0, 128.0),
    ("cpuTemp", "celsius", 0.125, 128.0),
    ("cpuTemp", "celsius", 128.0, 1_024.0),
    ("cpuTemp", "celsius", 1_024.0, 1e5),
    ("cpuPower", "watts", 0.015625, 10.0),
    ("cpuPower", "watts", 10.0, 128.0),
    ("cpuPower", "watts", 128.0, 1_024.0),
    ("cpuPower", "watts", 1_024.0, 1e6),
    ("battery", "milliwatts", 1.0, 128.0),
    ("battery", "milliwatts", 128.0, 65_536.0),
    ("battery", "milliwatts", 65_536.0, 1e8),
    ("cpuVoltage", "volts", 1.0 / 1_024.0, 1.0),
    ("cpuVoltage", "volts", 1.0, 64.0),
    ("cpuClock", "megahertz", 1.0, 16_384.0),
    ("cpuClock", "megahertz", 16_384.0, 1e7),
    ("fan.0", "rpm", 0.25, 1_024.0),
    ("fan.0", "rpm", 1_024.0, 1e6),
    ("handles", "count", 0.25, 1_024.0),
    ("handles", "count", 1_024.0, 1e9),
    ("disk.0.latency", "milliseconds", 0.015625, 128.0),
    ("disk.0.latency", "milliseconds", 128.0, 1e6),
    ("memCached", "bytes", 1_024.0, 1_048_576.0),
    ("memCached", "bytes", 1_048_576.0, 134_217_728.0),
    ("memCached", "bytes", 134_217_728.0, 1_073_741_824.0),
    ("memCached", "bytes", 1_073_741_824.0, 10_737_418_240.0),
    ("memCached", "bytes", 10_737_418_240.0, 68_719_476_736.0),
    ("memCached", "bytes", 68_719_476_736.0, 1e15),
    ("nic.0.down", "bytesPerSecond", 0.1, 16.0),
    ("nic.0.down", "bytesPerSecond", 16.0, 128.0),
    ("nic.0.down", "bytesPerSecond", 128.0, 1_256.0),
    ("nic.0.down", "bytesPerSecond", 1_256.0, 125_056.0),
    ("nic.0.down", "bytesPerSecond", 125_056.0, 1_048_576.0),
    ("nic.0.down", "bytesPerSecond", 1_048_576.0, 1e11),
];

fn system_special(unit: &str) -> &'static [f64] {
    match unit {
        "percent" | "celsius" => &[75.0, 85.0, 90.0],
        "bytesPerSecond" => &[0.95, 1.0],
        _ => &[],
    }
}

fn system_grid(fk: FrameUnitKind) -> (impl Fn(f64) -> f64, impl Fn(f64) -> f64) {
    (
        move |x: f64| canonicalize_frame(fk, x),
        move |g: f64| {
            fk.decode_int_code(fk.encode_int_code(g).unwrap() + 1)
                .unwrap()
        },
    )
}

#[test]
fn merged_system_minute_bands_stay_within_unit_bounds() {
    let mut report = Report::default();
    for &(key, unit, lo, hi) in SYSTEM_TIERS {
        let fk = FrameUnitKind::of_channel(unit, key);
        let uk = UnitKind::of_channel(unit, key);
        let (round, up) = system_grid(fk);
        let grid = Grid {
            round: &round,
            up: &up,
        };
        let (mut w_mean, mut w_low, mut w_high) =
            (Worst::default(), Worst::default(), Worst::default());
        let mut v5 = Vec::with_capacity(12);
        tier_minutes(lo, hi, &grid, system_special(unit), |frames| {
            v5.clear();
            v5.extend(frames.iter().map(|&r| round(r)));
            let low = canonicalize(uk, v5.iter().copied().fold(f64::INFINITY, f64::min));
            let high =
                canonicalize(uk, v5.iter().copied().fold(f64::NEG_INFINITY, f64::max)).max(low);
            let merged_mean = canonicalize(uk, mean(&v5)).clamp(low, high);
            let truth = mean(frames);
            w_mean.track(frames, merged_mean, truth, unit_bound(unit, truth));
            let t_low = frames.iter().copied().fold(f64::INFINITY, f64::min);
            let t_high = frames.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            w_low.track(frames, low, t_low, unit_bound(unit, t_low));
            w_high.track(frames, high, t_high, unit_bound(unit, t_high));
        });
        report.check(&format!("{key} mean ({lo}, {hi}]"), &w_mean);
        report.check(&format!("{key} low ({lo}, {hi}]"), &w_low);
        report.check(&format!("{key} high ({lo}, {hi}]"), &w_high);
    }
    report.assert_within_bounds();
}

/// `V6_SYS_ROLL` stores the quarter-hour mean of the `v5` frames, quantized once: re-quantizing
/// the mean of minute means that were already quantized adds a third rounding (for `percent`
/// below `10 %`, up to `0.0078 + 0.0020 + 0.0018 %` against the `0.01 %` bound).
#[test]
fn merged_quarter_roll_means_stay_within_unit_bounds() {
    const N: usize = 15 * 12;
    let mut report = Report::default();
    for &(key, unit, lo, hi) in SYSTEM_TIERS {
        let fk = FrameUnitKind::of_channel(unit, key);
        if fk == FrameUnitKind::FinePercent {
            continue; // `cpuPeak` keeps its peak, not a mean.
        }
        let uk = UnitKind::of_channel(unit, key);
        let (round, up) = system_grid(fk);
        let mut w = Worst::default();
        let mut rng = XorShift(0x2545_f491_4f6c_dd1d ^ lo.to_bits());
        for i in 0..=400 {
            let t = i as f64 / 400.0;
            let x = if i % 2 == 0 {
                lo + (hi - lo) * t
            } else {
                lo * (hi / lo).powf(t)
            };
            let g0 = round(x);
            let g1 = up(g0);
            for frac in [0.999_999, 0.5] {
                for side in [-1.0, 1.0] {
                    let step = g1 - g0;
                    let (r0, r1) = (g0 + side * frac * step * 0.5, g1 + side * frac * step * 0.5);
                    if !(r0 > lo && r1 <= hi && round(r0) == g0 && round(r1) == g1) {
                        continue;
                    }
                    // Every share of the 180 frames on `g1`, each minute holding its own mix.
                    for c1 in 0..=N {
                        let c0 = (N - c1) as f64;
                        let c1f = c1 as f64;
                        let truth = (c1f * r1 + c0 * r0) / N as f64;
                        let low = canonicalize(uk, if c0 > 0.0 { g0 } else { g1 });
                        let high = canonicalize(uk, if c1 > 0 { g1 } else { g0 }).max(low);
                        let merged =
                            canonicalize(uk, (c1f * g1 + c0 * g0) / N as f64).clamp(low, high);
                        w.track(&[r0, r1], merged, truth, unit_bound(unit, truth));
                    }
                }
            }
        }
        for _ in 0..200 {
            let x = lo + (hi - lo) * rng.unit();
            let g = round(x);
            let width = (up(g) - g) * 3.0;
            let frames: Vec<f64> = (0..N)
                .map(|_| (x + width * (rng.unit() - 0.5)).clamp(lo.next_up(), hi))
                .collect();
            let v5: Vec<f64> = frames.iter().map(|&r| round(r)).collect();
            let low = canonicalize(uk, v5.iter().copied().fold(f64::INFINITY, f64::min));
            let high =
                canonicalize(uk, v5.iter().copied().fold(f64::NEG_INFINITY, f64::max)).max(low);
            let truth = mean(&frames);
            let merged = canonicalize(uk, mean(&v5)).clamp(low, high);
            w.track(&[x], merged, truth, unit_bound(unit, truth));
        }
        report.check(&format!("{key} quarter mean ({lo}, {hi}]"), &w);
    }
    report.assert_within_bounds();
}

/// `memUsed` takes threshold nudges on both stages (`75 / 85 / 90 %` of `memTotal`).
#[test]
fn merged_memory_used_near_event_thresholds_stays_within_bound() {
    let mut report = Report::default();
    for total in [
        8.0 * 1_073_741_824.0,
        16.0 * 1_073_741_824.0,
        12_884_901_888.0 + 4_096.0,
    ] {
        let v5 = |r: f64| nudge_frame_mem_used_for_thresholds(r, total, total);
        let up = |g: f64| {
            let fk = FrameUnitKind::Bytes;
            fk.decode_int_code(fk.encode_int_code(g).unwrap() + 1)
                .unwrap()
        };
        let mut w = Worst::default();
        let mut v5s = Vec::with_capacity(12);
        for pct in [75.0, 85.0, 90.0] {
            let t = total * pct / 100.0;
            let grid = Grid {
                round: &v5,
                up: &up,
            };
            tier_minutes(
                t - 8.0 * 1_048_576.0,
                t + 8.0 * 1_048_576.0,
                &grid,
                &[t],
                |frames| {
                    v5s.clear();
                    v5s.extend(frames.iter().map(|&r| v5(r)));
                    let low = nudge_mem_used_for_thresholds(
                        v5s.iter().copied().fold(f64::INFINITY, f64::min),
                        total,
                        total,
                    );
                    let high = nudge_mem_used_for_thresholds(
                        v5s.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        total,
                        total,
                    )
                    .max(low);
                    let merged =
                        nudge_mem_used_for_thresholds(mean(&v5s), total, total).clamp(low, high);
                    let truth = mean(frames);
                    w.track(frames, merged, truth, unit_bound("bytes", truth));
                },
            );
        }
        report.check(&format!("memUsed near thresholds of {total} B"), &w);
    }
    report.assert_within_bounds();
}

/// Idle values diffuse their rounding error per program, across frames (`v5`, in the writer)
/// and across minutes (`v6`, in `take_minute`); each merged minute still stays within the bound.
#[test]
fn merged_idle_values_with_error_diffusion_stay_within_unit_bounds() {
    struct Quantity<'a> {
        label: &'a str,
        unit: &'a str,
        threshold: f64,
        v5: &'a dyn Fn(f64) -> f64,
        v6: &'a dyn Fn(f64) -> f64,
    }
    fn diffuse(v: f64, res: &mut f64, threshold: f64, q: &dyn Fn(f64) -> f64) -> f64 {
        if v > 0.0 && v < threshold {
            diffuse_idle_val(v, res, threshold, q)
        } else {
            q(v)
        }
    }
    let quantities = [
        Quantity {
            label: "CPU/GPU share",
            unit: "percent",
            threshold: 0.01,
            v5: &|x| dequantize_pct(quantize_pct(x)),
            v6: &|x| dequantize_v6_pct(quantize_v6_pct(x)),
        },
        Quantity {
            label: "disk/I/O rate",
            unit: "bytesPerSecond",
            threshold: 0.1,
            v5: &|x| dequantize_proc_byte_rate_u32(quantize_proc_byte_rate_u32(x)).unwrap(),
            v6: &|x| dequantize_v6_proc_byte_rate_u32(quantize_v6_proc_byte_rate_u32(x)).unwrap(),
        },
        Quantity {
            label: "network rate",
            unit: "bytesPerSecond",
            threshold: 0.0125,
            v5: &|x| dequantize_proc_net_rate_u32(quantize_proc_net_rate_u32(x)).unwrap(),
            v6: &|x| dequantize_v6_proc_net_rate_u32(quantize_v6_proc_net_rate_u32(x)).unwrap(),
        },
        Quantity {
            label: "power",
            unit: "power",
            threshold: 0.01,
            v5: &|x| dequantize_proc_power(quantize_proc_power(x)).unwrap(),
            v6: &|x| dequantize_v6_proc_power(quantize_v6_proc_power(x)).unwrap(),
        },
    ];
    let mut report = Report::default();
    for q in &quantities {
        let mut w = Worst::default();
        let mut rng = XorShift(0x6a09_e667_f3bc_c909 ^ q.threshold.to_bits());
        for run in 0..400 {
            // A program idling at a level, sometimes jittering, sometimes briefly busier.
            let level = q.threshold * rng.unit() * if run % 4 == 0 { 0.1 } else { 1.0 };
            let (mut res5, mut res6) = (0.0, 0.0);
            let mut frames = Vec::with_capacity(12);
            let mut v5 = Vec::with_capacity(12);
            for _ in 0..30 {
                let n = 1 + (rng.unit() * 12.0) as usize;
                frames.clear();
                v5.clear();
                for _ in 0..n {
                    let r = match run % 3 {
                        0 => level,
                        1 => level * 2.0 * rng.unit(),
                        _ if rng.unit() < 0.1 => q.threshold * (1.0 + 20.0 * rng.unit()),
                        _ => level * rng.unit(),
                    };
                    frames.push(r);
                    v5.push(diffuse(r, &mut res5, q.threshold, q.v5));
                }
                let merged = diffuse(merge_mean(&v5), &mut res6, q.threshold, q.v6);
                let truth = mean(&frames);
                w.track(&frames, merged, truth, unit_bound(q.unit, truth));
            }
        }
        report.check(&format!("idle {}", q.label), &w);
    }
    report.assert_within_bounds();
}

#[test]
fn guard_codes_keep_readings_below_thresholds_with_half_step_error() {
    let rate = |x: f64| dequantize_proc_byte_rate_u32(quantize_proc_byte_rate_u32(x)).unwrap();
    let rate6 =
        |x: f64| dequantize_v6_proc_byte_rate_u32(quantize_v6_proc_byte_rate_u32(x)).unwrap();
    let net = |x: f64| dequantize_proc_net_rate_u32(quantize_proc_net_rate_u32(x)).unwrap();
    let net6 = |x: f64| dequantize_v6_proc_net_rate_u32(quantize_v6_proc_net_rate_u32(x)).unwrap();
    for q in [&rate as &dyn Fn(f64) -> f64, &rate6, &net, &net6] {
        assert_eq!(q(0.94), 0.9);
        assert_eq!(q(0.95), 0.95);
        assert_eq!(q(0.999_999), 0.95);
        assert_eq!(q(1.0), 1.0);
        assert_eq!(q(1.04), 1.0);
        assert_eq!(q(1.06), 1.1);
    }
    let celsius = |x: f64| canonicalize(UnitKind::Celsius, x);
    for t in [75.0, 85.0, 90.0] {
        assert_eq!(celsius(t), t);
        assert_eq!(celsius(t - 0.01), t - 1.0 / 32.0);
        assert_eq!(celsius(t + 0.01), t + 1.0 / 32.0);
        assert_eq!(celsius(t - 0.04), t - 1.0 / 16.0);
        assert_eq!(celsius(t + 0.04), t + 1.0 / 16.0);
        assert_eq!(celsius(-t), -t);
        for g in [t - 1.0 / 32.0, t + 1.0 / 32.0, t - 1.0 / 16.0] {
            assert_eq!(celsius(g), g, "guard value {g} re-encodes exactly");
        }
    }
    let power = |x: f64| dequantize_proc_power(quantize_proc_power(x)).unwrap();
    let power6 = |x: f64| dequantize_v6_proc_power(quantize_v6_proc_power(x)).unwrap();
    for (b, guard, below) in [
        (0.1, 0.095, 0.09),
        (0.3, 0.295, 0.29),
        (0.8, 0.795, 0.79),
        (2.0, 1.995, 1.99),
    ] {
        assert_eq!(power(b), b, "a threshold decodes to its literal");
        assert_eq!(power6(b), b);
        assert_eq!(power(b - 0.004_9), guard);
        assert_eq!(power(b - 0.000_1), guard);
        assert_eq!(power(b - 0.005_1), below);
        assert_eq!(power6(guard), guard, "the v6 grid holds the v5 guard");
    }
}

/// Records one minute of the process `frames(f)` (`f` in `0..12`), merges the day and
/// returns `pick` of the merged table over that minute.
fn merged_process_minute(
    tag: &str,
    frames: impl Fn(i64) -> crate::process::ProcessRow,
    groups: RecordGroups,
    trend_key: &str,
    pick: impl Fn(&HistoryTable) -> f64,
) -> f64 {
    let dir = temp_dir(&format!("merged-precision-{tag}"));
    let base = PRECISION_DAY * DAY_MS + 7_200_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        groups,
        processes: 0,
        ..Default::default()
    });
    // The 13th frame closes the minute.
    for f in 0..=12i64 {
        rec.record(&snapshot(base + f * FRAME_MS, 10.0, vec![frames(f)]));
    }
    drop(rec);
    forget(&dir);
    minute::merge(&dir, PRECISION_DAY, 0).unwrap();
    forget(&dir);
    let merged = table(&dir, base, base + MINUTE_MS, trend_key, 1);
    let _ = fs::remove_dir_all(&dir);
    pick(&merged)
}

#[test]
fn merged_disk_read_rate_keeps_bound_in_upper_tier() {
    // Readings 63 B/s above `v5` grid values (`128 B/s` step), alternating so the minute mean
    // of the stored values falls halfway between two of them: re-quantizing it on the `v5`
    // grid gave `-127 B/s` against the `100 B/s` bound.
    for (lo, hi) in [(125_119u64, 125_247u64), (599_999, 600_127)] {
        let rate = move |f: i64| if f % 2 == 0 { lo } else { hi };
        let truth = (0..12).map(|f| rate(f) as f64).sum::<f64>() / 12.0;
        let merged = merged_process_minute(
            &format!("disk-{lo}"),
            |f| {
                let mut p = proc(9, "Contoso.exe", 1.0, 1 << 20);
                p.disk_read = Some(rate(f));
                p.disk_write = Some(0);
                p
            },
            RecordGroups {
                process_disk: true,
                ..Default::default()
            },
            "cpu",
            |t| t.processes[0].disk_read.unwrap() as f64 * 1_000.0 / t.recorded as f64,
        );
        // The table rounds the minute's bytes to whole bytes: `1,000 / 60,000 B/s`.
        let slack = 1_000.0 / MINUTE_MS as f64;
        assert!(
            (merged - truth).abs() <= unit_bound("bytesPerSecond", truth) + slack,
            "{lo}/{hi} B/s: merged {merged} vs truth {truth}"
        );
    }
}

#[test]
fn merged_quarter_roll_mean_keeps_bound() {
    // `cpu` readings just below the `1/64 %` midpoints so every frame stores `5.0` or
    // `5.015625` (`-0.0077 %` each); 8 of 15 minutes hold 2 of 12 frames on the upper value.
    // The minutes store `5.0` and `5.00390625` (`1/256 %` grid); re-quantizing their mean
    // `5.00208` gave `5.00390625`, `0.0103 %` above the frames' mean `4.99358`.
    let dir = temp_dir("merged-precision-roll");
    let base = PRECISION_DAY * DAY_MS + 3 * 900_000;
    let mut rec = HistoryRecorder::new(dir.clone());
    rec.configure(Recording {
        groups: RecordGroups::default(),
        processes: 0,
        ..Default::default()
    });
    let half = 1.0 / 128.0 - 1e-4;
    let reading = |f: i64| {
        let (minute, frame) = (f / 12, f % 12);
        let upper = minute < 8 && frame < 2;
        if upper {
            5.0 + 1.0 / 64.0 - half
        } else {
            5.0 - half
        }
    };
    let mut truth = 0.0;
    for f in 0..=180i64 {
        let cpu = reading(f) as f32;
        if f < 180 {
            truth += f64::from(cpu) / 180.0;
        }
        rec.record(&snapshot(base + f * FRAME_MS, cpu, Vec::new()));
    }
    drop(rec);
    forget(&dir);
    minute::merge(&dir, PRECISION_DAY, 0).unwrap();
    forget(&dir);
    let s = series(
        &dir,
        base,
        base + 900_000 - 1,
        900_000,
        0,
        &["cpu".to_string()],
    );
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(s.ts.first(), Some(&base), "one quarter-hour bucket");
    let merged = s.series["cpu"].mean[0].expect("quarter mean");
    assert!(
        (merged - truth).abs() <= unit_bound("percent", truth),
        "quarter mean {merged} vs truth {truth}"
    );
}
