//! Merged days. The current format is in `minute_v6`; this reads the v4
//! merged days that 0.8.0 and earlier wrote (`ARGH\x04`): the dictionaries
//! of v3, then per minute zlib streams of its system bands and process
//! totals, each with its own checksum, so that curves never inflate the
//! processes.
use super::minute_v6::V6MinuteProcess;
use super::*;
use miniz_oxide::inflate::{decompress_slice_iter_to_slice, decompress_to_vec_zlib_with_limit};

#[cfg(test)]
mod legacy_v4;
#[cfg(test)]
pub(super) use legacy_v4::merge_legacy_v4;

pub(super) const V4_MAGIC: &[u8; 5] = b"ARGH\x04";
pub(super) const V4_VERSION: u8 = V4_MAGIC[4];
pub(super) const MINUTE_MAGIC: &[u8; 5] = super::minute_v6::MINUTE_V6_MAGIC;
pub(super) const MINUTE_VERSION: u8 = MINUTE_MAGIC[4];
pub(super) const MINUTE_MS: i64 = 60_000;
pub(super) const MINUTE: u8 = 10;
pub(super) const GAP: u8 = 11;
pub(super) const SEALED: u8 = 12;
pub(super) const EDGES: u8 = 13;
pub(super) const SEAL: &[u8] = b"minute-day";

/// Whether a day file is a raw day eligible to be merged into a minute day
/// (current v5 `ARGH\x05` or legacy v3 `ARGH\x03`).
pub(super) fn is_current(path: &Path) -> bool {
    let mut magic = [0; 5];
    fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && (&magic == MAGIC || &magic == V3_MAGIC)
}

pub(super) fn is_merged(path: &Path) -> io::Result<bool> {
    let mut magic = [0; 5];
    let mut f = fs::File::open(path)?;
    if f.read_exact(&mut magic).is_err() {
        return Ok(false);
    }
    // A merged day ends with its seal packet.
    let mut seal = Vec::new();
    if &magic == MINUTE_MAGIC {
        super::v5::write_v5_packet(
            &mut seal,
            super::minute_v6::V6_SEALED,
            super::minute_v6::V6_SEAL,
        );
    } else if &magic == V4_MAGIC {
        packet(&mut seal, SEALED, SEAL)?;
    } else {
        return Ok(false);
    }
    f.seek(SeekFrom::End(-(seal.len() as i64)))?;
    let mut tail = vec![0; seal.len()];
    f.read_exact(&mut tail)?;
    if tail != seal {
        return Err(invalid());
    }
    Ok(true)
}

pub(super) struct Minute<'a> {
    pub ts: i64,
    coverage: &'a [u8],
    system: &'a [u8],
    processes: &'a [u8],
}
impl<'a> Minute<'a> {
    pub(super) fn parse(p: &'a [u8], day: i64) -> Option<Self> {
        let ts = i64::from_le_bytes(field(p, 0)?);
        let count = usize::from(u16::from_le_bytes(field(p, 8)?));
        let system_len = u32::from_le_bytes(field(p, 10)?) as usize;
        if ts.div_euclid(DAY_MS) != day || ts.rem_euclid(MINUTE_MS) != 0 || count == 0 {
            return None;
        }
        let (coverage, tail) = p.get(14..)?.split_at_checked(count * 4)?;
        let (system, processes) = tail.split_at_checked(system_len)?;
        let m = Self {
            ts,
            coverage,
            system,
            processes,
        };
        let mut end = ts;
        for (a, b) in m.intervals() {
            if a < end || a >= b || b > ts + MINUTE_MS {
                return None;
            }
            end = b;
        }
        Some(m)
    }
    pub(super) fn process_bytes(&self) -> u64 {
        self.processes.len() as u64
    }
    pub(super) fn intervals(&self) -> impl Iterator<Item = (i64, i64)> + '_ {
        self.coverage
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[a, b, c, d]| {
                (
                    self.ts + i64::from(u16::from_le_bytes([a, b])),
                    self.ts + i64::from(u16::from_le_bytes([c, d])),
                )
            })
    }
    pub(super) fn bands(&self, count: usize) -> Option<Vec<Band>> {
        // The catalog gives the exact output size. A month contains tens of
        // thousands of these short streams. Avoid repeatedly growing each one.
        let mut bytes = vec![0; count * 28];
        let len =
            decompress_slice_iter_to_slice(&mut bytes, std::iter::once(self.system), true, false)
                .ok()?;
        if len != bytes.len() {
            return None;
        }
        bytes
            .as_chunks::<28>()
            .0
            .iter()
            .map(|b| {
                let n = u32::from_le_bytes(field(b, 0)?);
                let sum = f64::from_le_bytes(field(b, 4)?);
                let low = f64::from_le_bytes(field(b, 12)?);
                let high = f64::from_le_bytes(field(b, 20)?);
                if n > MINUTE_MS as u32
                    || !sum.is_finite()
                    || (n > 0 && (!low.is_finite() || !high.is_finite() || low > high))
                {
                    return None;
                }
                Some(Band { n, sum, low, high })
            })
            .collect()
    }
    fn rows(&self, idx: &Index) -> Option<Vec<(usize, V6MinuteProcess)>> {
        // At most 176 bytes a row, and 56 more for its GPU shares.
        let bytes = decompress_to_vec_zlib_with_limit(
            self.processes,
            idx.ids.len().min(MAX_FRAME_ROWS) * (176 + 56),
        )
        .ok()?;
        let mut raw = bytes.as_slice();
        let mut rows = Vec::new();
        let recorded: i64 = self.intervals().map(|(a, b)| b - a).sum();
        while !raw.is_empty() {
            let (id, told) = take_row_id(&mut raw)?;
            let mut t = Totals::decode(&mut raw)?;
            t.first = self.ts.checked_add(t.first)?;
            t.last = self.ts.checked_add(t.last)?;
            let read_ms = i64::try_from(take_var(&mut raw)?).ok()?;
            let write_ms = i64::try_from(take_var(&mut raw)?).ok()?;
            t.net_ms = i64::try_from(take_var(&mut raw)?).ok()?;
            if told {
                t.gpu_shares = GpuShares::decode_sums(&mut raw)?;
            }
            if id >= idx.ids.len()
                || rows.last().is_some_and(|&(last, _)| last >= id)
                || !(1..=recorded).contains(&t.seen)
                || t.first < self.ts
                || t.last < t.first
                || t.last >= self.ts + MINUTE_MS
                || t.read.is_some() != (read_ms > 0)
                || t.write.is_some() != (write_ms > 0)
                || t.net.is_finite() != (t.net_ms > 0)
                || [read_ms, write_ms, t.disk_ms, t.power_ms, t.net_ms]
                    .iter()
                    .any(|v| !(0..=t.seen).contains(v))
            {
                return None;
            }
            rows.push((
                id,
                V6MinuteProcess {
                    totals: t,
                    read_ms,
                    write_ms,
                },
            ));
        }
        Some(rows)
    }
    pub(super) fn processes(&self, idx: &Index) -> Vec<FrameProcess> {
        let adapters = adapter_ids(&idx.catalog);
        self.rows(idx)
            .unwrap_or_default()
            .into_iter()
            .map(|(id, p)| p.metrics().process(&idx.ids[id], &adapters))
            .collect()
    }
    pub(super) fn table(&self, q: &mut TableQuery<'_>, idx: &Index, start: i64, end: i64) {
        let rows = self.rows(idx).unwrap_or_default();
        let recorded: i64 = self.intervals().map(|(a, b)| b - a).sum();
        let mut covered = 0;
        for (a, b) in self.intervals() {
            let mut t = a.max(start);
            let finish = b.min(end);
            while t < finish {
                let bin = q.bin(t);
                let next = q.bin_end(bin, finish);
                let offset = covered + t - a;
                q.recorded += next - t;
                for &(id, p) in &rows {
                    let totals = minute_part(p.totals, recorded, offset, next - t);
                    if totals.seen > 0 {
                        q.add(&idx.ids[id], totals, bin);
                    }
                }
                t = next;
            }
            covered += b - a;
        }
    }
}

/// The part of a process's minute `totals` in `len` ms of the `recorded`
/// ms of its minute, `offset` ms into them. Durations are differences of
/// cumulative integer shares, so that the parts add up to the minute.
#[inline]
pub(super) fn minute_part(mut totals: Totals, recorded: i64, offset: i64, len: i64) -> Totals {
    let fraction = len as f64 / recorded as f64;
    let scale = |ms| (offset + len) * ms / recorded - offset * ms / recorded;
    totals.seen = scale(totals.seen);
    totals.net_ms = scale(totals.net_ms);
    totals.disk_ms = scale(totals.disk_ms);
    totals.power_ms = scale(totals.power_ms);
    for v in [
        &mut totals.cpu,
        &mut totals.gpu,
        &mut totals.io,
        &mut totals.net,
        &mut totals.mem_sum,
        &mut totals.power,
        &mut totals.disk,
    ] {
        *v *= fraction;
    }
    totals.gpu_shares.scale(fraction);
    totals.read = totals.read.map(|v| v * fraction);
    totals.write = totals.write.map(|v| v * fraction);
    totals
}

pub(super) fn parse_gap(p: &[u8], day: i64) -> Option<Gap> {
    let from = i64::from_le_bytes(field(p, 0)?);
    let to = i64::from_le_bytes(field(p, 8)?);
    if p.len() != 17 || from.div_euclid(DAY_MS) != day || to.div_euclid(DAY_MS) != day || from >= to
    {
        return None;
    }
    let reason = *["off", "unknown", "shutdown", "sleep", "notRunning"].get(usize::from(p[16]))?;
    Some(Gap { from, to, reason })
}

pub(super) fn merge(dir: &Path, day: i64, cap: u32) -> io::Result<()> {
    super::minute_v6::merge_day_v6(dir, day, cap)
}
