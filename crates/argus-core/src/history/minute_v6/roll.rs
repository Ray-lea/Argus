//! Quarter-hour summaries of a merged day's system channels
//! (`V6_SYS_ROLL`), which long ranges read instead of the minutes.
use super::canonical::safe_band_mean;
use super::*;

/// The summary of the minutes of one quarter hour, built while merging.
pub(super) struct V6QuarterRoll {
    qslot: i64,
    first_min: usize,
    last_min: usize,
    start_ts: i64,
    last_ts: i64,
    peak_ts: i64,
    max_val: f64,
    bands: Vec<Band>,
    /// Sums of `PendingMinute::mean_sums`: the quarter mean is quantized
    /// once from the raw frames, not again from minute means that were
    /// already quantized (that third rounding could exceed the unit's bound).
    mean_sums: Vec<f64>,
}

impl V6QuarterRoll {
    pub(super) fn new(n_ch: usize) -> Self {
        Self {
            qslot: -1,
            first_min: 0,
            last_min: 0,
            start_ts: 0,
            last_ts: 0,
            peak_ts: 0,
            max_val: f64::NEG_INFINITY,
            bands: vec![Band::default(); n_ch],
            mean_sums: vec![0.0; n_ch],
        }
    }

    /// Writes the summary of the minutes seen since the last one, if any.
    pub(super) fn flush(&mut self, catalog: &Catalog, out: &mut impl Write) -> io::Result<()> {
        if self.first_min < self.last_min {
            let mut pkt = Vec::new();
            self.encode(catalog, &mut pkt);
            out.write_all(&pkt)?;
            self.first_min = self.last_min;
            self.max_val = f64::NEG_INFINITY;
            self.bands.fill(Band::default());
            self.mean_sums.fill(0.0);
        }
        Ok(())
    }

    /// Adds minute number `min_idx` of the day, writing the summary of the
    /// previous quarter hour first when `m` starts another.
    pub(super) fn observe_minute(
        &mut self,
        min_idx: usize,
        m: &PendingMinute,
        peak_ch: Option<usize>,
        catalog: &Catalog,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let q = m.ts.div_euclid(ROLL_MS);
        if self.first_min < self.last_min && q != self.qslot {
            self.flush(catalog, out)?;
        }
        if self.first_min == self.last_min {
            self.qslot = q;
            self.first_min = min_idx;
            self.start_ts = m.ts;
            self.peak_ts = m.ts;
            self.max_val = f64::NEG_INFINITY;
        }
        self.last_min = min_idx + 1;
        self.last_ts = m.ts;
        if let Some(p) = peak_ch
            && let Some(b) = m.bands.get(p)
            && b.n > 0
            && b.high > self.max_val
        {
            self.max_val = b.high;
            self.peak_ts = m.ts;
        }
        for ((dst, mean_sum), (src, &src_mean_sum)) in self
            .bands
            .iter_mut()
            .zip(self.mean_sums.iter_mut())
            .zip(m.bands.iter().zip(&m.mean_sums))
        {
            if src.n > 0 {
                dst.n = dst.n.saturating_add(src.n);
                dst.sum += src.sum;
                dst.low = dst.low.min(src.low);
                dst.high = dst.high.max(src.high);
                *mean_sum += src_mean_sum;
            }
        }
        Ok(())
    }

    /// The `V6_SYS_ROLL` packet of the minutes `first_min..last_min`.
    /// `mean_sums[i]`, when finite, replaces `bands[i].sum` as the source of
    /// the stored mean; the bands themselves stay the stored minute bands.
    fn encode(&self, catalog: &Catalog, out: &mut Vec<u8>) {
        let (peak_ts, max_val) = if self.max_val.is_finite() {
            (self.peak_ts, self.max_val)
        } else {
            (self.start_ts, f64::NEG_INFINITY)
        };
        let count = (self.last_min - self.first_min) as u32;
        let std_n = count.saturating_mul(12);
        let mut p = Vec::with_capacity(32 + self.bands.len() * 8);
        p.extend_from_slice(&self.start_ts.to_le_bytes());
        p.extend_from_slice(&self.last_ts.to_le_bytes());
        p.extend_from_slice(&peak_ts.to_le_bytes());
        put_uvar(&mut p, self.first_min as u64);
        put_uvar(&mut p, u64::from(count));
        if max_val == f64::NEG_INFINITY {
            p.push(0);
        } else {
            p.push(1);
            put_lossless_f64(&mut p, max_val);
        }
        put_uvar(&mut p, self.bands.len() as u64);
        let mask_pos = p.len();
        let mask_len = self.bands.len().div_ceil(8);
        p.resize(mask_pos + mask_len, 0);
        for (i, b) in self.bands.iter().enumerate() {
            if b.n == 0 {
                continue;
            }
            p[mask_pos + i / 8] |= 1 << (i % 8);
            let kind = catalog
                .rows
                .get(i)
                .map_or(UnitKind::RawF32, |c| UnitKind::of_channel(&c.unit, &c.key));
            // Bit 2 of the head: `n` is the quarter's full count.
            let full_n = u8::from(b.n == std_n) << 2;
            let head = |p: &mut Vec<u8>, mode: u8| {
                p.push(full_n | mode);
                if full_n == 0 {
                    put_uvar(p, u64::from(b.n));
                }
            };
            let mul = b.low * f64::from(b.n);
            let safe_sum = if b.sum.is_finite() {
                b.sum
            } else {
                f64::MAX.copysign(b.sum)
            };
            let low_canon = canonicalize(kind, b.low).to_bits() == b.low.to_bits();
            let high_canon = canonicalize(kind, b.high).to_bits() == b.high.to_bits();
            if low_canon
                && mul.is_finite()
                && b.low.to_bits() == b.high.to_bits()
                && mul.to_bits() == safe_sum.to_bits()
            {
                head(&mut p, 0);
                put_channel_delta(&mut p, kind, b.low, f64::NEG_INFINITY);
            } else if low_canon && high_canon {
                let mean = (!matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64))
                    .then(|| {
                        let mean = match self.mean_sums.get(i) {
                            Some(&s) if s.is_finite() => s / f64::from(b.n),
                            _ => safe_band_mean(*b),
                        };
                        canonicalize(kind, mean).clamp(b.low, b.high)
                    })
                    .filter(|mean_c| (mean_c * f64::from(b.n)).is_finite());
                head(&mut p, if mean.is_some() { 1 } else { 2 });
                put_channel_delta(&mut p, kind, b.low, f64::NEG_INFINITY);
                put_channel_delta(&mut p, kind, b.high, b.low);
                match mean {
                    Some(mean_c) => put_channel_delta(&mut p, kind, mean_c, b.low),
                    None => p.extend_from_slice(&safe_sum.to_le_bytes()),
                }
            } else {
                head(&mut p, 3);
                p.extend_from_slice(&b.low.to_le_bytes());
                p.extend_from_slice(&b.high.to_le_bytes());
                p.extend_from_slice(&safe_sum.to_le_bytes());
            }
        }
        let z = deflate_compress_vec(&p, 15);
        let mut framed = Vec::with_capacity(1 + z.len().min(p.len()));
        if z.len() + 1 < p.len() {
            framed.push(1);
            framed.extend_from_slice(&z);
        } else {
            framed.push(0);
            framed.extend_from_slice(&p);
        }
        write_v5_packet(out, V6_SYS_ROLL, &framed);
    }
}

pub(in crate::history) fn parse_v6_sys_roll(raw_p: &[u8], idx: &Index) -> Option<RollRef> {
    let (&zflag, body) = raw_p.split_first()?;
    let inflated;
    let mut p: &[u8] = match zflag {
        0 => body,
        1 => {
            inflated = deflate_decompress_bounded(body, 64 * 1024)?;
            &inflated
        }
        _ => return None,
    };
    let (hdr, rest) = p.split_at_checked(24)?;
    p = rest;
    let start_ts = i64::from_le_bytes(hdr[0..8].try_into().ok()?);
    let last_ts = i64::from_le_bytes(hdr[8..16].try_into().ok()?);
    let peak = i64::from_le_bytes(hdr[16..24].try_into().ok()?);
    let first = usize::try_from(get_uvar(&mut p)?).ok()?;
    let count = u32::try_from(get_uvar(&mut p)?).ok()?;
    let (&mflag, rest) = p.split_first()?;
    p = rest;
    let max = match mflag {
        0 => f64::NEG_INFINITY,
        1 => finite(get_lossless_f64(&mut p)?)?,
        _ => return None,
    };
    let n_ch = usize::try_from(get_uvar(&mut p)?).ok()?;
    let last = first.checked_add(count as usize)?;
    if count == 0
        || last > idx.frames.len()
        || n_ch != idx.catalog.rows.len()
        || start_ts.div_euclid(DAY_MS) != idx.day
        || last_ts.div_euclid(DAY_MS) != idx.day
        || start_ts.div_euclid(ROLL_MS) != last_ts.div_euclid(ROLL_MS)
        || !(start_ts..=last_ts).contains(&peak)
    {
        return None;
    }
    if i64::from(idx.frames.get(first)?.0) != start_ts.rem_euclid(DAY_MS)
        || i64::from(idx.frames.get(last - 1)?.0) != last_ts.rem_euclid(DAY_MS)
        || idx.frames[first..last]
            .binary_search_by_key(&(peak.rem_euclid(DAY_MS) as u32), |e| e.0)
            .is_err()
        || idx.summaries.last().is_some_and(|r| r.last > first)
    {
        return None;
    }
    let std_n = count.saturating_mul(12);
    let max_samples = count.saturating_mul(MINUTE_MS as u32);
    let mask_len = n_ch.div_ceil(8);
    let (mask, rest) = p.split_at_checked(mask_len)?;
    p = rest;
    let mut bands = Vec::with_capacity(n_ch);
    for i in 0..n_ch {
        if mask[i / 8] & (1 << (i % 8)) == 0 {
            bands.push(Band::default());
            continue;
        }
        let (&bhead, rest) = p.split_first()?;
        p = rest;
        if bhead >= 8 {
            return None;
        }
        let n = if bhead & 4 != 0 {
            std_n
        } else {
            let n = u32::try_from(get_uvar(&mut p)?).ok()?;
            if n == 0 || n > max_samples {
                return None;
            }
            n
        };
        let kind = UnitKind::of_channel(&idx.catalog.rows[i].unit, &idx.catalog.rows[i].key);
        let (low, high, sum) = match bhead & 3 {
            0 => {
                let v = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let s = finite(v * f64::from(n))?;
                (v, v, s)
            }
            1 => {
                if matches!(kind, UnitKind::RawF32 | UnitKind::ExactF64) {
                    return None;
                }
                let lo = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let hi = finite(get_channel_delta(&mut p, kind, lo)?)?;
                let mean = finite(get_channel_delta(&mut p, kind, lo)?)?;
                if lo > hi || mean < lo || mean > hi {
                    return None;
                }
                let s = finite((mean * f64::from(n)).clamp(lo * f64::from(n), hi * f64::from(n)))?;
                (lo, hi, s)
            }
            2 => {
                let lo = finite(get_channel_delta(&mut p, kind, f64::NEG_INFINITY)?)?;
                let hi = finite(get_channel_delta(&mut p, kind, lo)?)?;
                if lo > hi {
                    return None;
                }
                let (sb, rest) = p.split_at_checked(8)?;
                p = rest;
                let s = finite(f64::from_le_bytes(sb.try_into().ok()?))?;
                (lo, hi, s)
            }
            _ => {
                let (lb, rest) = p.split_at_checked(24)?;
                p = rest;
                let lo = finite(f64::from_le_bytes(lb[0..8].try_into().ok()?))?;
                let hi = finite(f64::from_le_bytes(lb[8..16].try_into().ok()?))?;
                let s = finite(f64::from_le_bytes(lb[16..24].try_into().ok()?))?;
                if lo > hi {
                    return None;
                }
                (lo, hi, s)
            }
        };
        bands.push(Band { n, sum, low, high });
    }
    p.is_empty().then_some(RollRef {
        first,
        last,
        start_ts,
        last_ts,
        peak,
        max,
        bands: CompactRollBands::from_bands(std_n, bands),
    })
}
