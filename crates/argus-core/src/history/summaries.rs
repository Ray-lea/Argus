//! Summaries that accelerate broad queries: quarter-hour system statistics
//! in the main file (`SystemRoll`), and process totals of up to five
//! minutes in `.roll` (`Roll`, `Totals`).
use super::*;

#[derive(Default, Clone, Copy)]
pub(super) struct Totals {
    pub(super) first: i64,
    pub(super) last: i64,
    pub(super) seen: i64,
    pub(super) cpu: f64,
    pub(super) gpu: f64,
    /// `gpu` by adapter, summed like it: in the file's channel numbers, or
    /// in a table query's own (`TableQuery::add`).
    pub(super) gpu_shares: GpuShares,
    pub(super) cpu_max: f64,
    pub(super) mem: u64,
    pub(super) mem_sum: f64,
    pub(super) io: f64,
    pub(super) net: f64,
    pub(super) net_ms: i64,
    pub(super) read: Option<f64>,
    pub(super) write: Option<f64>,
    pub(super) disk: f64,
    pub(super) disk_ms: i64,
    pub(super) gpu_mem: Option<u64>,
    pub(super) power: f64,
    pub(super) power_ms: i64,
    pub(super) threads: Option<u32>,
    pub(super) handles: Option<u32>,
}
impl Totals {
    pub(super) fn observation(m: Metrics, ts: i64, span: i64) -> Self {
        let ms = span as f64;
        Self {
            first: ts,
            last: ts,
            seen: span,
            cpu: m.cpu * ms,
            gpu: m.gpu * ms,
            gpu_shares: {
                let mut shares = m.gpu_shares;
                shares.scale(ms);
                shares
            },
            cpu_max: m.cpu,
            mem: m.mem,
            mem_sum: m.mem as f64 * ms,
            io: m.io * ms,
            net: m.net * ms,
            net_ms: if m.net.is_finite() { span } else { 0 },
            read: m.disk_read.map(|v| v * ms),
            write: m.disk_write.map(|v| v * ms),
            disk: m
                .disk_read
                .zip(m.disk_write)
                .map_or(0., |(r, w)| (r + w) * ms),
            disk_ms: if m.disk_read.is_some() && m.disk_write.is_some() {
                span
            } else {
                0
            },
            gpu_mem: m.gpu_mem,
            power: m.power.unwrap_or_default() * ms,
            power_ms: if m.power.is_some() { span } else { 0 },
            threads: m.threads,
            handles: m.handles,
        }
    }
    pub(super) fn merge(&mut self, b: Self) {
        if self.seen == 0 {
            *self = b;
            return;
        }
        self.first = self.first.min(b.first);
        self.last = self.last.max(b.last);
        self.seen += b.seen;
        self.cpu += b.cpu;
        self.gpu += b.gpu;
        self.gpu_shares.merge(&b.gpu_shares);
        self.cpu_max = self.cpu_max.max(b.cpu_max);
        self.mem = self.mem.max(b.mem);
        self.mem_sum += b.mem_sum;
        self.io += b.io;
        self.net_ms += b.net_ms;
        if b.net.is_finite() {
            self.net = if self.net.is_finite() {
                self.net + b.net
            } else {
                b.net
            };
        }
        for (sum, v) in [(&mut self.read, b.read), (&mut self.write, b.write)] {
            if let Some(v) = v {
                *sum.get_or_insert(0.) += v;
            }
        }
        self.disk += b.disk;
        self.disk_ms += b.disk_ms;
        self.gpu_mem = self.gpu_mem.max(b.gpu_mem);
        self.power += b.power;
        self.power_ms += b.power_ms;
        self.threads = self.threads.max(b.threads);
        self.handles = self.handles.max(b.handles);
    }
    pub(super) fn trend(&self, key: &str) -> (f64, i64) {
        match key {
            "mem" => (self.mem_sum, self.seen),
            "disk" => (self.disk, self.disk_ms),
            "net" if self.net.is_nan() => (0., 0),
            "net" => (self.net, self.net_ms),
            "gpu" => (self.gpu, self.seen),
            _ => (self.cpu, self.seen),
        }
    }
    pub(super) fn encode(self, out: &mut Vec<u8>) {
        for v in [
            self.first,
            self.last,
            self.seen,
            self.disk_ms,
            self.power_ms,
        ] {
            var(out, v as u64);
        }
        for v in [
            self.mem,
            self.gpu_mem.map_or(0, |v| v.saturating_add(1)),
            self.threads.map_or(0, |v| u64::from(v) + 1),
            self.handles.map_or(0, |v| u64::from(v) + 1),
        ] {
            var(out, v);
        }
        for v in [
            self.cpu,
            self.gpu,
            self.cpu_max,
            self.mem_sum,
            self.io,
            self.net,
            self.read.unwrap_or(f64::NAN),
            self.write.unwrap_or(f64::NAN),
            self.disk,
            self.power,
        ] {
            out.extend(v.to_le_bytes());
        }
    }
    pub(super) fn decode(raw: &mut &[u8]) -> Option<Self> {
        let mut n = || take_var(raw);
        let first = n()? as i64;
        let last = n()? as i64;
        let seen = n()? as i64;
        let disk_ms = n()? as i64;
        let power_ms = n()? as i64;
        let mem = n()?;
        let gpu_mem = n()?.checked_sub(1);
        let threads = n()?.checked_sub(1).map(u32::try_from).transpose().ok()?;
        let handles = n()?.checked_sub(1).map(u32::try_from).transpose().ok()?;
        let mut f = || {
            let (v, r) = raw.split_at_checked(8)?;
            *raw = r;
            Some(f64::from_le_bytes(v.try_into().ok()?))
        };
        let mut totals = Self {
            net_ms: 0,
            first,
            last,
            seen,
            disk_ms,
            power_ms,
            mem,
            gpu_mem,
            threads,
            handles,
            cpu: finite(f()?)?,
            gpu: finite(f()?)?,
            cpu_max: finite(f()?)?,
            mem_sum: finite(f()?)?,
            io: finite(f()?)?,
            net: f()?,
            read: finite(f()?),
            write: finite(f()?),
            disk: finite(f()?)?,
            power: finite(f()?)?,
            gpu_shares: GpuShares::default(),
        };
        // Its shares follow when the row's identity number says so (`take_row_id`).
        totals.gpu_shares = GpuShares::untold(totals.gpu);
        if totals.net.is_infinite() {
            return None;
        }
        if totals.net.is_finite() {
            totals.net_ms = seen;
        }
        Some(totals)
    }
}

/// A summary row's identity number (`.roll`, v4 minutes), flagged when the
/// row's GPU shares follow its totals: what they hold is not all untold.
pub(super) fn put_row_id(out: &mut Vec<u8>, id: usize, t: &Totals) -> bool {
    let told = t.gpu_shares.told(t.gpu);
    var(
        out,
        (id + if told { MAX_INSTANCES * SHARES_FLAG } else { 0 }) as u64,
    );
    told
}

/// A summary row's identity and whether its GPU shares follow.
pub(super) fn take_row_id(raw: &mut &[u8]) -> Option<(usize, bool)> {
    let encoded = usize::try_from(take_var(raw)?).ok()?;
    match encoded / MAX_INSTANCES {
        0 => Some((encoded, false)),
        SHARES_FLAG => Some((encoded % MAX_INSTANCES, true)),
        _ => None,
    }
}

pub(super) const ROLL_MS: i64 = 900_000;
pub(super) const PROCESS_ROLL_MS: i64 = 300_000;
#[derive(Default)]
pub(super) struct Roll {
    pub(super) first: i64,
    pub(super) end: i64,
    pub(super) recorded: i64,
    pub(super) rows: HashMap<usize, Totals>,
}
impl Roll {
    pub(super) fn header(p: &[u8], idx: &Index) -> Option<Self> {
        let first = i64::from_le_bytes(field(p, 0)?);
        let end = i64::from_le_bytes(field(p, 8)?);
        let recorded = i64::from_le_bytes(field(p, 16)?);
        if idx.disordered
            || first.div_euclid(DAY_MS) != idx.day
            || end <= first
            || first.div_euclid(PROCESS_ROLL_MS) != (end - 1).div_euclid(PROCESS_ROLL_MS)
            || !(1..=end.checked_sub(first)?).contains(&recorded)
            || first < idx.first?.ts
            || end > idx.last?.ts.checked_add(idx.last?.span)?
            || idx
                .frames
                .binary_search_by_key(&(first.rem_euclid(DAY_MS) as u32), |r| r.0)
                .is_err()
        {
            return None;
        }
        Some(Self {
            first,
            end,
            recorded,
            ..Default::default()
        })
    }
    pub(super) fn read_rows(&mut self, p: &[u8], idx: &Index) -> Option<()> {
        let mut raw = p.get(24..)?;
        while !raw.is_empty() {
            let (id, told) = take_row_id(&mut raw)?;
            let mut t = Totals::decode(&mut raw)?;
            if told {
                t.gpu_shares = GpuShares::decode_sums(&mut raw)?;
            }
            if id >= idx.ids.len()
                || !(1..=self.recorded).contains(&t.seen)
                || !(0..=t.seen).contains(&t.disk_ms)
                || !(0..=t.seen).contains(&t.power_ms)
                || t.first < self.first
                || t.last < t.first
                || t.last >= self.end
                || self.rows.insert(id, t).is_some()
            {
                return None;
            }
        }
        Some(())
    }
    pub(super) fn write(&mut self, out: &mut impl Write) -> io::Result<u64> {
        if self.recorded == 0 {
            return Ok(0);
        }
        let mut p = Vec::new();
        for v in [self.first, self.end, self.recorded] {
            p.extend(v.to_le_bytes());
        }
        for (&id, t) in &self.rows {
            let told = put_row_id(&mut p, id, t);
            t.encode(&mut p);
            if told {
                t.gpu_shares.encode_sums(&mut p);
            }
        }
        packet(out, 1, &p)?;
        out.flush()?;
        self.recorded = 0;
        let prev_len = self.rows.len();
        self.rows.clear();
        let reserve = prev_len + 64;
        if self.rows.capacity() > reserve * 2 {
            self.rows.shrink_to(reserve);
        }
        Ok((5 + p.len()) as u64)
    }
}

/// Compact 120-byte per-instance accumulator for `DenseRoll` (vs 224 bytes for `(usize, Totals)`).
struct CompactRollRow {
    id: u32,
    first_off: u32,
    last_off: u32,
    seen: u32,
    net_ms: u32,
    disk_ms: u32,
    power_ms: u32,
    threads: u32,
    handles: u32,
    mem: u64,
    gpu_mem: u64,
    cpu: f64,
    gpu: f64,
    gpu_untold: f64,
    cpu_max: f64,
    mem_sum: f64,
    io: f64,
    net: f64,
    read: f64,
    write: f64,
    disk: f64,
    power: f64,
    gpu_box: Option<Box<GpuShares>>,
}

impl CompactRollRow {
    fn from_obs(id: usize, roll_first: i64, obs: Totals) -> Self {
        let has_adapters = obs.gpu_shares.iter().next().is_some();
        Self {
            id: id as u32,
            first_off: (obs.first - roll_first).max(0) as u32,
            last_off: (obs.last - roll_first).max(0) as u32,
            seen: obs.seen as u32,
            net_ms: obs.net_ms as u32,
            disk_ms: obs.disk_ms as u32,
            power_ms: obs.power_ms as u32,
            threads: obs.threads.unwrap_or(u32::MAX),
            handles: obs.handles.unwrap_or(u32::MAX),
            mem: obs.mem,
            gpu_mem: obs.gpu_mem.unwrap_or(u64::MAX),
            cpu: obs.cpu,
            gpu: obs.gpu,
            gpu_untold: obs.gpu_shares.untold,
            cpu_max: obs.cpu_max,
            mem_sum: obs.mem_sum,
            io: obs.io,
            net: obs.net,
            read: obs.read.unwrap_or(f64::NAN),
            write: obs.write.unwrap_or(f64::NAN),
            disk: obs.disk,
            power: obs.power,
            gpu_box: has_adapters.then(|| Box::new(obs.gpu_shares)),
        }
    }

    #[inline]
    fn merge(&mut self, roll_first: i64, b: Totals) {
        let fo = (b.first - roll_first).max(0) as u32;
        let lo = (b.last - roll_first).max(0) as u32;
        self.first_off = self.first_off.min(fo);
        self.last_off = self.last_off.max(lo);
        self.seen += b.seen as u32;
        self.cpu += b.cpu;
        self.gpu += b.gpu;
        self.gpu_untold += b.gpu_shares.untold;
        if b.gpu_shares.iter().next().is_some() {
            if let Some(existing) = &mut self.gpu_box {
                existing.untold = self.gpu_untold - b.gpu_shares.untold;
                existing.merge(&b.gpu_shares);
                self.gpu_untold = existing.untold;
            } else {
                let mut gs = b.gpu_shares;
                gs.untold = self.gpu_untold;
                self.gpu_box = Some(Box::new(gs));
            }
        } else if let Some(existing) = &mut self.gpu_box {
            existing.untold = self.gpu_untold;
        }
        self.cpu_max = self.cpu_max.max(b.cpu_max);
        self.mem = self.mem.max(b.mem);
        self.mem_sum += b.mem_sum;
        self.io += b.io;
        self.net_ms += b.net_ms as u32;
        if b.net.is_finite() {
            self.net = if self.net.is_finite() {
                self.net + b.net
            } else {
                b.net
            };
        }
        if let Some(rv) = b.read {
            self.read = if self.read.is_finite() {
                self.read + rv
            } else {
                rv
            };
        }
        if let Some(wv) = b.write {
            self.write = if self.write.is_finite() {
                self.write + wv
            } else {
                wv
            };
        }
        self.disk += b.disk;
        self.disk_ms += b.disk_ms as u32;
        if let Some(gm) = b.gpu_mem {
            self.gpu_mem = if self.gpu_mem == u64::MAX {
                gm
            } else {
                self.gpu_mem.max(gm)
            };
        }
        self.power += b.power;
        self.power_ms += b.power_ms as u32;
        if let Some(th) = b.threads {
            self.threads = if self.threads == u32::MAX {
                th
            } else {
                self.threads.max(th)
            };
        }
        if let Some(ha) = b.handles {
            self.handles = if self.handles == u32::MAX {
                ha
            } else {
                self.handles.max(ha)
            };
        }
    }

    fn to_totals(&self, roll_first: i64) -> (usize, Totals) {
        let gpu_shares = match &self.gpu_box {
            Some(b) => {
                let mut gs = **b;
                gs.untold = self.gpu_untold;
                gs
            }
            None => GpuShares::untold(self.gpu_untold),
        };
        (
            self.id as usize,
            Totals {
                first: roll_first + i64::from(self.first_off),
                last: roll_first + i64::from(self.last_off),
                seen: i64::from(self.seen),
                cpu: self.cpu,
                gpu: self.gpu,
                gpu_shares,
                cpu_max: self.cpu_max,
                mem: self.mem,
                mem_sum: self.mem_sum,
                io: self.io,
                net: self.net,
                net_ms: i64::from(self.net_ms),
                read: self.read.is_finite().then_some(self.read),
                write: self.write.is_finite().then_some(self.write),
                disk: self.disk,
                disk_ms: i64::from(self.disk_ms),
                gpu_mem: (self.gpu_mem != u64::MAX).then_some(self.gpu_mem),
                power: self.power,
                power_ms: i64::from(self.power_ms),
                threads: (self.threads != u32::MAX).then_some(self.threads),
                handles: (self.handles != u32::MAX).then_some(self.handles),
            },
        )
    }
}

/// The process summary a v5 day accumulates over a quarter hour: rows found by instance ID
/// through an array instead of a hash map, each a 120-byte `CompactRollRow`.
#[derive(Default)]
pub(super) struct DenseRoll {
    pub(super) first: i64,
    pub(super) end: i64,
    pub(super) recorded: i64,
    slot_of_id: Vec<u32>,
    entries: Vec<CompactRollRow>,
}

impl DenseRoll {
    #[inline]
    pub(super) fn merge_obs(&mut self, id: usize, obs: Totals) {
        if id >= self.slot_of_id.len() {
            let need = (id + 1 - self.slot_of_id.len()).max(64);
            if self.slot_of_id.capacity() < id + 1 {
                self.slot_of_id.reserve_exact(need);
            }
            self.slot_of_id.resize(id + 1, u32::MAX);
        }
        let slot = self.slot_of_id[id];
        if slot == u32::MAX {
            self.slot_of_id[id] = self.entries.len() as u32;
            if self.entries.len() == self.entries.capacity() {
                // An eighth more, not a fixed step: a burst of new processes would otherwise copy
                // the rows over and over.
                self.entries.reserve_exact((self.entries.len() / 8).max(64));
            }
            self.entries
                .push(CompactRollRow::from_obs(id, self.first, obs));
        } else {
            self.entries[slot as usize].merge(self.first, obs);
        }
    }

    /// Makes room, before a window's first frame, for that frame's `rows` instances with IDs
    /// below `ids`, and the usual step (64) of new ones: the frame brings every running
    /// instance, and growing step by step would copy the rows again and again within it.
    pub(super) fn reserve_first_frame(&mut self, rows: usize, ids: usize) {
        if self.entries.is_empty() {
            self.entries.reserve_exact(rows + 64);
            self.slot_of_id
                .reserve_exact(ids.saturating_sub(self.slot_of_id.len()));
        }
    }

    pub(super) fn write_v5(&mut self, tag: u8, out: &mut impl Write) -> io::Result<u64> {
        if self.recorded == 0 {
            return Ok(0);
        }
        self.entries.sort_unstable_by_key(|r| r.id);
        let roll_first = self.first;
        let count = self.entries.len();
        let mut pkt = Vec::new();
        super::v5::encode_v5_totals_iter(
            tag,
            self.first,
            self.end,
            self.recorded,
            count,
            self.entries.iter().map(|r| r.to_totals(roll_first)),
            &mut pkt,
        );
        out.write_all(&pkt)?;
        out.flush()?;
        self.recorded = 0;
        self.slot_of_id = Vec::new();
        self.entries = Vec::new();
        Ok(pkt.len() as u64)
    }

    /// The instances' totals in packet order.
    #[cfg(test)]
    pub(super) fn totals_for_test(&self) -> Vec<(usize, Totals)> {
        let mut rows: Vec<_> = self
            .entries
            .iter()
            .map(|r| r.to_totals(self.first))
            .collect();
        rows.sort_unstable_by_key(|r| r.0);
        rows
    }

    /// The packet rows before Deflate (`RawRoll`), dropping the accumulator.
    pub(super) fn into_raw(mut self) -> RawRoll {
        let mut raw = RawRoll {
            first: self.first,
            end: self.end,
            recorded: self.recorded,
            rows: None,
        };
        if self.recorded == 0 {
            return raw;
        }
        self.entries.sort_unstable_by_key(|r| r.id);
        let roll_first = self.first;
        let mut rows = Vec::new();
        let complete = super::v5::encode_v5_totals_rows(
            self.first,
            self.end,
            self.recorded,
            self.entries.len(),
            self.entries.iter().map(|r| r.to_totals(roll_first)),
            &mut |piece: &[u8]| rows.extend_from_slice(piece),
        );
        drop(self);
        if complete {
            rows.shrink_to_fit();
            raw.rows = Some(rows);
        }
        raw
    }
}

/// A process summary as the rows of its packet before Deflate: a fraction of the `DenseRoll`
/// it came from. The sealing worker turns the quarter's roll into this before it seals the
/// chunk, and compresses it once the chunk's buffers are gone, so the summary's compressor
/// never runs next to them.
pub(super) struct RawRoll {
    pub(super) first: i64,
    recorded: i64,
    end: i64,
    /// `None`: nothing to write (an empty roll, or one with a row a packet cannot store).
    rows: Option<Vec<u8>>,
}

impl RawRoll {
    pub(super) fn is_empty(&self) -> bool {
        self.recorded == 0
    }

    pub(super) fn write_v5(self, tag: u8, out: &mut impl Write) -> io::Result<u64> {
        let Some(rows) = self.rows else {
            return Ok(0);
        };
        let mut pkt = Vec::new();
        super::v5::put_v5_totals_packet(
            tag,
            self.first,
            self.end,
            self.recorded,
            &mut pkt,
            |sink| {
                sink(&rows);
                true
            },
        );
        drop(rows);
        out.write_all(&pkt)?;
        out.flush()?;
        Ok(pkt.len() as u64)
    }
}

// Embedded quarter-hour statistics cover finished groups of five-second frames.
// They accelerate broad queries without changing retention or frame detail.

#[derive(Default)]
pub(super) struct SystemRoll {
    pub(super) start: i64,
    pub(super) last: i64,
    pub(super) count: u32,
    pub(super) peak: i64,
    pub(super) max: f64,
    pub(super) bands: Vec<Band>,
}
impl SystemRoll {
    pub(super) fn add(&mut self, ts: i64, values: &[f64], peak: f32) {
        if self.count == 0 {
            self.start = ts;
            self.max = f64::NEG_INFINITY;
        }
        self.count += 1;
        self.last = ts;
        if f64::from(peak) > self.max {
            self.max = f64::from(peak);
            self.peak = ts;
        }
        self.bands.resize(values.len(), Band::default());
        for (b, &v) in self.bands.iter_mut().zip(values) {
            b.add(v);
        }
    }
    pub(super) fn finish(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        let mut bytes = Vec::new();
        for v in [self.start, self.last, self.peak] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(self.count.to_le_bytes());
        bytes.extend(self.max.to_le_bytes());
        for b in &self.bands {
            bytes.extend(b.n.to_le_bytes());
            for v in [b.sum, b.low, b.high] {
                bytes.extend(v.to_le_bytes());
            }
        }
        packet(out, SYSTEM_ROLL, &bytes)?;
        self.count = 0;
        self.bands.clear();
        Ok(())
    }
    pub(super) fn finish_v5_raw(&mut self, catalog: &Catalog, out_raw: &mut Vec<u8>) {
        if self.count == 0 {
            return;
        }
        super::v5::encode_v5_sys_roll_raw(self, catalog, out_raw);
        self.count = 0;
        self.bands.clear();
    }

    #[cfg(test)]
    pub(super) fn finish_v5(&mut self, catalog: &Catalog, out: &mut Vec<u8>) {
        let mut raw = Vec::new();
        self.finish_v5_raw(catalog, &mut raw);
        super::v5::finish_v5_sys_roll_packet(&raw, out);
    }
}

#[derive(Clone, Default)]
pub(super) struct CompactRollBands {
    count: u32,
    /// Per-channel `(mode: 3 bits, pool_idx: 13 bits)`:
    /// `0` => absent (`Band::default()`), 0 `u64`s
    /// `1` => constant full-count (`n == count`, `low == high`, `sum == low * count`), 1 `u64` (`low`)
    /// `2` => `f32`-exact `low/high` full-count (`n == count`), 2 `u64`s (`sum`, `low_f32 | (high_f32 << 32)`)
    /// `3` => `/100`-exact `i32` `low/high` full-count (`n == count`), 2 `u64`s (`sum`, `ql_u32 | (qh_u32 << 32)`)
    /// `4` => general full-count (`n == count`), 3 `u64`s (`sum`, `low`, `high`)
    /// `5` => general partial-count (`n != count`), 4 `u64`s (`n`, `sum`, `low`, `high`)
    desc: Box<[u16]>,
    pool: Box<[u64]>,
}

impl CompactRollBands {
    pub(super) fn from_bands(count: u32, bands: Vec<Band>) -> Self {
        let mut desc = Vec::with_capacity(bands.len());
        let mut pool = Vec::with_capacity(bands.len() * 2);
        for b in bands {
            if b.n == 0 {
                desc.push(0);
                continue;
            }
            let off = pool.len() as u16;
            if b.n == count && off <= 8191 {
                if b.low.to_bits() == b.high.to_bits()
                    && (b.low * f64::from(count)).to_bits() == b.sum.to_bits()
                {
                    pool.push(b.low.to_bits());
                    desc.push((off << 3) | 1);
                    continue;
                }
                let lf = b.low as f32;
                let hf = b.high as f32;
                if (f64::from(lf)).to_bits() == b.low.to_bits()
                    && (f64::from(hf)).to_bits() == b.high.to_bits()
                {
                    pool.push(b.sum.to_bits());
                    pool.push(u64::from(lf.to_bits()) | (u64::from(hf.to_bits()) << 32));
                    desc.push((off << 3) | 2);
                    continue;
                }
                let ql_f = (b.low * 100.0).round_ties_even();
                let qh_f = (b.high * 100.0).round_ties_even();
                if ql_f.abs() <= 2.0e9 && qh_f.abs() <= 2.0e9 {
                    let ql = ql_f as i32;
                    let qh = qh_f as i32;
                    if (f64::from(ql) / 100.0).to_bits() == b.low.to_bits()
                        && (f64::from(qh) / 100.0).to_bits() == b.high.to_bits()
                    {
                        pool.push(b.sum.to_bits());
                        pool.push(u64::from(ql as u32) | (u64::from(qh as u32) << 32));
                        desc.push((off << 3) | 3);
                        continue;
                    }
                }
                pool.push(b.sum.to_bits());
                pool.push(b.low.to_bits());
                pool.push(b.high.to_bits());
                desc.push((off << 3) | 4);
            } else {
                pool.push(u64::from(b.n));
                pool.push(b.sum.to_bits());
                pool.push(b.low.to_bits());
                pool.push(b.high.to_bits());
                desc.push((off << 3) | 5);
            }
        }
        Self {
            count,
            desc: desc.into_boxed_slice(),
            pool: pool.into_boxed_slice(),
        }
    }

    #[inline]
    pub(super) fn get(&self, i: usize) -> Option<Band> {
        let d = *self.desc.get(i)?;
        let mode = d & 7;
        let off = usize::from(d >> 3);
        Some(match mode {
            0 => Band::default(),
            1 => {
                let v = f64::from_bits(self.pool[off]);
                Band {
                    n: self.count,
                    sum: v * f64::from(self.count),
                    low: v,
                    high: v,
                }
            }
            2 => {
                let sum = f64::from_bits(self.pool[off]);
                let pair = self.pool[off + 1];
                let low = f64::from(f32::from_bits(pair as u32));
                let high = f64::from(f32::from_bits((pair >> 32) as u32));
                Band {
                    n: self.count,
                    sum,
                    low,
                    high,
                }
            }
            3 => {
                let sum = f64::from_bits(self.pool[off]);
                let pair = self.pool[off + 1];
                let low = f64::from(pair as u32 as i32) / 100.0;
                let high = f64::from(((pair >> 32) as u32) as i32) / 100.0;
                Band {
                    n: self.count,
                    sum,
                    low,
                    high,
                }
            }
            4 => Band {
                n: self.count,
                sum: f64::from_bits(self.pool[off]),
                low: f64::from_bits(self.pool[off + 1]),
                high: f64::from_bits(self.pool[off + 2]),
            },
            _ => Band {
                n: self.pool[off] as u32,
                sum: f64::from_bits(self.pool[off + 1]),
                low: f64::from_bits(self.pool[off + 2]),
                high: f64::from_bits(self.pool[off + 3]),
            },
        })
    }

    pub(super) fn heap_cost(&self) -> usize {
        self.desc.len() * 2 + self.pool.len() * 8
    }
}

#[derive(Clone)]
pub(super) struct RollRef {
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) start_ts: i64,
    pub(super) last_ts: i64,
    pub(super) peak: i64,
    pub(super) max: f64,
    pub(super) bands: CompactRollBands,
}
impl RollRef {
    pub(super) fn parse(p: &[u8], idx: &Index) -> Option<Self> {
        let start_ts = i64::from_le_bytes(field(p, 0)?);
        let last_ts = i64::from_le_bytes(field(p, 8)?);
        let peak = i64::from_le_bytes(field(p, 16)?);
        let count = u32::from_le_bytes(field(p, 24)?);
        let max = finite(f64::from_le_bytes(field(p, 28)?))?;
        let last = idx.frames.len();
        let first = last.checked_sub(count as usize)?;
        let frames = idx.frames.get(first..last)?;
        let (values, tail) = p.get(36..)?.as_chunks::<28>();
        if !tail.is_empty()
            || values.len() != idx.catalog.rows.len()
            || start_ts.div_euclid(DAY_MS) != idx.day
            || last_ts.div_euclid(DAY_MS) != idx.day
            || start_ts.div_euclid(ROLL_MS) != last_ts.div_euclid(ROLL_MS)
            || !(start_ts..=last_ts).contains(&peak)
            || i64::from(frames.first()?.0) != start_ts.rem_euclid(DAY_MS)
            || i64::from(frames.last()?.0) != last_ts.rem_euclid(DAY_MS)
            || frames
                .binary_search_by_key(&(peak.rem_euclid(DAY_MS) as u32), |e| e.0)
                .is_err()
            || idx.summaries.last().is_some_and(|r| r.last > first)
        {
            return None;
        }
        let mut bands = Vec::with_capacity(values.len());
        for v in values {
            let n = u32::from_le_bytes(field(v, 0)?);
            let sum = finite(f64::from_le_bytes(field(v, 4)?))?;
            let low = f64::from_le_bytes(field(v, 12)?);
            let high = f64::from_le_bytes(field(v, 20)?);
            if n > count
                || (n > 0 && (!low.is_finite() || !high.is_finite() || low > high))
                || (n == 0 && (sum != 0. || low != f64::INFINITY || high != f64::NEG_INFINITY))
            {
                return None;
            }
            bands.push(Band { n, sum, low, high });
        }
        Some(Self {
            first,
            last,
            start_ts,
            last_ts,
            peak,
            max,
            bands: CompactRollBands::from_bands(count, bands),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn system_summaries_match_frames_and_skip_process_file() {
        let dir = temp_dir("system-roll");
        let base = 20_737 * DAY_MS;
        let mut r = HistoryRecorder::new(dir.clone());
        for i in 0..400 {
            let mut s = snapshot(
                base + i * 5000,
                (i % 19) as f32,
                vec![proc(17, "busy", 12., 1 << 20)],
            );
            s.system.mem_used = (1u64 << 35) + (i as u64) * (4 << 20);
            r.record(&s);
        }
        drop(r);
        fs::remove_file(day_path(&dir, 20_737).with_extension("proc")).unwrap();
        let keys = ["cpuPeak".into(), "memUsed".into(), "missing".into()];
        let result = series(&dir, base, base + 2 * ROLL_MS - 1, ROLL_MS, base, &keys);
        assert_eq!(result.ts, [base, base + ROLL_MS]);
        assert_eq!(result.peak[0], base + 18 * FRAME_MS);
        let memory = &result.series["memUsed"];
        let raw_low = (1u64 << 35) as f64;
        let raw_high = raw_low + 179.0 * ((4u64 << 20) as f64);
        let raw_mean = raw_low + 89.5 * ((4u64 << 20) as f64);
        assert!((memory.low[0].unwrap() - raw_low).abs() <= (raw_low * 1e-4).max(1_000_000.0));
        assert!((memory.high[0].unwrap() - raw_high).abs() <= (raw_high * 1e-4).max(1_000_000.0));
        assert!((memory.mean[0].unwrap() - raw_mean).abs() <= (raw_mean * 1e-4).max(1_000_000.0));
        assert!(memory.low[0].unwrap() < memory.mean[0].unwrap());
        assert!(memory.mean[0].unwrap() < memory.high[0].unwrap());
        assert_eq!(result.series["missing"].high, [None, None]);
        let offset = series(
            &dir,
            base + 1000,
            base + ROLL_MS + 999,
            ROLL_MS,
            base + 1000,
            &keys,
        );
        let raw_offset_mean = raw_low + 90.5 * ((4u64 << 20) as f64);
        assert!(
            (offset.series["memUsed"].mean[0].unwrap() - raw_offset_mean).abs()
                <= (raw_offset_mean * 1e-4).max(1_000_000.0)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
