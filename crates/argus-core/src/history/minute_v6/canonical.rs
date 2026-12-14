//! Minute values as the merged format stores them: what merging writes
//! and decoding gives back agree to the bit, so blocks can be verified and
//! repeated minutes left out.
use super::*;

/// A process percentage as a merged day stores it.
pub(super) fn round_pct(x: f64) -> f64 {
    dequantize_v6_pct(quantize_v6_pct(x))
}

/// A process byte rate as a merged day stores it.
pub(super) fn round_byte_rate(x: f64) -> f64 {
    dequantize_v6_proc_byte_rate_u32(quantize_v6_proc_byte_rate_u32(x)).unwrap_or(0.0)
}

/// A process network rate as a merged day stores it.
pub(super) fn round_net_rate(x: f64) -> f64 {
    dequantize_v6_proc_net_rate_u32(quantize_v6_proc_net_rate_u32(x)).unwrap_or(0.0)
}

/// A process power as a merged day stores it.
pub(super) fn round_power(x: f64) -> f64 {
    dequantize_v6_proc_power(quantize_v6_proc_power(x)).unwrap_or(0.0)
}

/// `mp` as decoding its stored form gives it back.
pub(super) fn canonicalize_v6_minute_proc(mp: V6MinuteProcess) -> V6MinuteProcess {
    let mut t = mp.totals;
    let seen_f = (t.seen.max(1)) as f64;
    let told = t.gpu_shares.told(t.gpu);
    let raw_const_mem = (t.mem as f64 * seen_f).to_bits() == t.mem_sum.to_bits();
    let q_mem = quantize_mem_u64(t.mem);
    t.mem = dequantize_mem_u64(q_mem).unwrap_or(t.mem);
    t.gpu_mem = t
        .gpu_mem
        .map(|gm| dequantize_mem_u64(quantize_mem_u64(gm)).unwrap_or(gm));
    if raw_const_mem || t.seen <= 0 {
        t.mem_sum = (t.mem as f64) * (t.seen as f64);
    } else {
        let raw_mean = (t.mem_sum / seen_f).max(0.0);
        let q_mean = quantize_mem_u64(raw_mean.round_ties_even() as u64).min(q_mem);
        let mean_mem = dequantize_mem_u64(q_mean).unwrap_or(t.mem).min(t.mem);
        t.mem_sum = (mean_mem as f64) * seen_f;
    }
    if t.cpu != 0.0 {
        t.cpu = round_pct(t.cpu / seen_f) * seen_f;
    }
    if t.cpu_max != 0.0 {
        t.cpu_max = round_pct(t.cpu_max);
    }
    if t.gpu != 0.0 {
        t.gpu = round_pct(t.gpu / seen_f) * seen_f;
    }
    if t.io != 0.0 {
        t.io = round_byte_rate(t.io / seen_f) * seen_f;
    }
    if !t.net.is_nan() && t.net != 0.0 && t.net_ms > 0 {
        let nf = t.net_ms as f64;
        t.net = round_net_rate(t.net / nf) * nf;
    }
    if t.power != 0.0 && t.power_ms > 0 {
        let pf = t.power_ms as f64;
        t.power = round_power(t.power / pf) * pf;
    }
    let round_disk = |v: f64, ms: i64| {
        if v == 0.0 || ms <= 0 {
            0.0
        } else {
            round_byte_rate(v / ms as f64) * ms as f64
        }
    };
    t.read = t.read.map(|v| round_disk(v, mp.read_ms));
    t.write = t.write.map(|v| round_disk(v, mp.write_ms));
    let expected_disk = match (t.read, t.write) {
        (Some(r), Some(w)) => r + w,
        _ => 0.0,
    };
    let same_rw_window = t.read.is_some()
        && t.write.is_some()
        && t.disk_ms == mp.read_ms
        && t.disk_ms == mp.write_ms;
    let disk_explicit = if same_rw_window {
        let orig_expected = mp.totals.read.unwrap_or(0.0) + mp.totals.write.unwrap_or(0.0);
        let sum_exceeds_bound = if t.disk_ms > 0 {
            let df = t.disk_ms as f64;
            let disk_bps = mp.totals.disk / df;
            let exp_bps = expected_disk / df;
            let a = disk_bps.abs();
            let step: f64 = if a <= 16.0 {
                0.1
            } else if a < 1_250.0 {
                1.25
            } else if a < 125_000.0 {
                12.5
            } else if a < 1_000_000.0 {
                100.0
            } else {
                1_250.0
            };
            (exp_bps - disk_bps).abs() > step.max(a * 1e-4) * 0.999
        } else {
            false
        };
        (mp.totals.disk - orig_expected).abs() > orig_expected.abs().max(1.0) * 1e-9
            || sum_exceeds_bound
    } else {
        mp.totals.disk.to_bits() != expected_disk.to_bits()
    };
    t.disk = if disk_explicit && t.disk_ms > 0 {
        let df = t.disk_ms as f64;
        round_byte_rate(t.disk / df) * df
    } else {
        expected_disk
    };
    t.gpu_shares = if told {
        let mut s = GpuShares::default();
        for (ch, sum) in t.gpu_shares.iter() {
            s.add(ch, round_pct(sum / seen_f) * seen_f);
        }
        s.untold = round_pct(t.gpu_shares.untold / seen_f) * seen_f;
        s
    } else {
        GpuShares::untold(t.gpu)
    };
    V6MinuteProcess {
        totals: t,
        read_ms: mp.read_ms,
        write_ms: mp.write_ms,
    }
}

#[inline]
pub(super) fn safe_band_mean(b: Band) -> f64 {
    if b.n == 0 {
        0.0
    } else if b.sum.is_finite() {
        b.sum / f64::from(b.n)
    } else {
        b.low * 0.5 + b.high * 0.5
    }
}

/// The integer code of `v` in `kind`, if it decodes back to `v` exactly.
#[inline]
pub(super) fn exact_unit_int_code(kind: UnitKind, v: f64) -> Option<i64> {
    let q = kind.encode_int_code(v)?;
    let d = kind.decode_int_code(q)?;
    (d.to_bits() == v.to_bits()).then_some(q)
}

/// A minute's band of a system channel as its block stores it. Used memory
/// is rounded against the minute's total (`mem_total_raw_and_q`: its raw and
/// stored mean), so that thresholds on the used share hold after merging.
pub(super) fn canonicalize_v6_sys_band(
    kind: UnitKind,
    is_peak: bool,
    mem_total_raw_and_q: Option<(f64, f64)>,
    b: Band,
) -> Band {
    if b.n == 0 {
        return b;
    }
    let safe_sum = if b.sum.is_finite() {
        b.sum
    } else {
        f64::MAX.copysign(b.sum)
    };
    let n = f64::from(b.n);
    let finite_or_safe = |s: f64| if s.is_finite() { s } else { safe_sum };
    let mem_total = mem_total_raw_and_q.filter(|_| kind == UnitKind::Bytes);
    let canon = |v: f64| match mem_total {
        Some((raw_tot, q_tot)) => nudge_mem_used_for_thresholds(v, raw_tot, q_tot),
        None => canonicalize(kind, v),
    };
    let low = canon(b.low);
    let high = canon(b.high).max(low);
    let sum = if is_peak {
        finite_or_safe(high * n)
    } else if low.to_bits() == high.to_bits() {
        finite_or_safe(low * n)
    } else if mem_total.is_some() {
        finite_or_safe(canon(safe_band_mean(b)).clamp(low, high) * n)
    } else if !matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64) {
        let mean = canon(safe_band_mean(b)).clamp(low, high);
        let s = mean * n;
        let exact = [low, high, mean]
            .into_iter()
            .all(|v| exact_unit_int_code(kind, v).is_some());
        if exact && s.is_finite() { s } else { safe_sum }
    } else {
        safe_sum
    };
    Band {
        n: b.n,
        low,
        high,
        sum,
    }
}
