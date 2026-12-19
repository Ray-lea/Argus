//! The last ten minutes of samples, published for the readers (`live`) without touching the
//! history files.
use super::*;

const LIVE_CHUNK_CAP: usize = 60;

#[inline]
fn is_f32_lossless(v: f64) -> bool {
    (v.is_nan() && (v as f32).is_nan()) || ((v as f32) as f64).to_bits() == v.to_bits()
}

/// A fractional reading (such as a rate) may lose its last bits to `f32`: the error is far
/// below anything shown. Zero, NaN, infinities and whole numbers stay exact.
#[inline]
fn is_f32_acceptable(v: f64) -> bool {
    if is_f32_lossless(v) {
        return true;
    }
    if !v.is_finite() || v == 0.0 || v.fract() == 0.0 {
        return false;
    }
    let f = v as f32;
    f.is_finite() && f != 0.0 && ((f64::from(f) - v).abs() <= v.abs() * 1e-6)
}

#[inline]
fn same_f64_bits(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

/// Up to `LIVE_CHUNK_CAP` consecutive live samples sharing one `catalog`. Once full the
/// chunk is sealed: a constant channel keeps one value, evenly spaced samples drop their
/// times, and the other channels shrink to 2-4 bytes a sample (`Pools::store`).
#[derive(Clone)]
pub(in crate::history) struct LiveSampleChunk {
    pub(in crate::history) catalog: Arc<Vec<HistoryChannel>>,
    base_ts: i64,
    base_slot: i64,
    count: u8,
    /// Non-zero when sealed with uniform step `ts = base_ts + idx * uniform_span`,
    /// `span = uniform_span`, `slot = align(ts, 0, FRAME_MS)`; `meta` is then empty.
    uniform_span: u32,
    /// `(dt_ts, span_u32, dt_slot)` per sample when open or non-uniform.
    meta: Vec<(i32, u32, i32)>,
    n_ch: u16,
    sealed: bool,
    /// Open-chunk flat buffer (`len * n_ch` `f64`s); freed on `seal()`.
    raw_values: Vec<f64>,
    /// Sealed per-channel descriptor: `(mode, pool_offset, f64_offset)`.
    /// Modes: `0` const f32, `1` const f64, `2` array f32, `3` base f64 + delta f32,
    /// `4` array f64, `5`/`6`/`10` base f64 + delta i16 in units of 1, 4096 or 65,536,
    /// `8`/`7`/`9` base f64 + delta i16 in tenths, hundredths or thousandths, read back
    /// through `f32`.
    ch_desc: Vec<(u8, u16, u16)>,
    i16_pool: Vec<i16>,
    f32_pool: Vec<f32>,
    f64_pool: Vec<f64>,
}

impl LiveSampleChunk {
    fn new(
        ts: i64,
        span: i64,
        slot: i64,
        catalog: Arc<Vec<HistoryChannel>>,
        values: &[f64],
    ) -> Self {
        let n_ch = values.len();
        let mut meta = Vec::with_capacity(8);
        meta.push((0, u32::try_from(span).unwrap_or(u32::MAX), 0));
        let mut raw_values = Vec::with_capacity(8 * n_ch);
        raw_values.extend_from_slice(values);
        Self {
            catalog,
            base_ts: ts,
            base_slot: slot,
            count: 1,
            uniform_span: 0,
            meta,
            n_ch: n_ch as u16,
            sealed: false,
            raw_values,
            ch_desc: Vec::new(),
            i16_pool: Vec::new(),
            f32_pool: Vec::new(),
            f64_pool: Vec::new(),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        usize::from(self.count)
    }

    fn try_append(
        &mut self,
        ts: i64,
        span: i64,
        slot: i64,
        catalog: &Arc<Vec<HistoryChannel>>,
        values: &[f64],
    ) -> bool {
        if self.sealed
            || usize::from(self.count) >= LIVE_CHUNK_CAP
            || values.len() != usize::from(self.n_ch)
            || !Arc::ptr_eq(&self.catalog, catalog)
        {
            return false;
        }
        let (Some(dt), Some(ds), Ok(sp)) = (
            ts.checked_sub(self.base_ts)
                .and_then(|d| i32::try_from(d).ok()),
            slot.checked_sub(self.base_slot)
                .and_then(|d| i32::try_from(d).ok()),
            u32::try_from(span),
        ) else {
            return false;
        };
        if self.meta.len() == self.meta.capacity() {
            self.meta.reserve_exact(12);
        }
        self.meta.push((dt, sp, ds));
        if self.raw_values.len() + values.len() > self.raw_values.capacity() {
            self.raw_values.reserve_exact(12 * values.len());
        }
        self.raw_values.extend_from_slice(values);
        self.count += 1;
        if usize::from(self.count) == LIVE_CHUNK_CAP {
            self.seal();
        }
        true
    }

    fn seal(&mut self) {
        if self.sealed {
            return;
        }
        let len = usize::from(self.count);
        let n_ch = usize::from(self.n_ch);
        let mut pools = Pools::default();
        let mut ch_desc = Vec::with_capacity(n_ch);
        for c in 0..n_ch {
            ch_desc.push(pools.store(len, |s| self.raw_values[s * n_ch + c]));
        }

        let sp0 = self.meta.first().map_or(0, |m| m.1);
        let is_uniform = sp0 > 0
            && self.meta.iter().enumerate().all(|(idx, &(dt, sp, ds))| {
                sp == sp0
                    && i64::from(dt) == (idx as i64) * i64::from(sp0)
                    && self.base_slot + i64::from(ds)
                        == align(self.base_ts + i64::from(dt), 0, FRAME_MS)
            });
        if is_uniform {
            self.uniform_span = sp0;
            self.meta = Vec::new();
        } else {
            self.meta.shrink_to_fit();
        }

        self.raw_values = Vec::new();
        ch_desc.shrink_to_fit();
        pools.i16.shrink_to_fit();
        pools.f32.shrink_to_fit();
        pools.f64.shrink_to_fit();
        self.ch_desc = ch_desc;
        self.i16_pool = pools.i16;
        self.f32_pool = pools.f32;
        self.f64_pool = pools.f64;
        self.sealed = true;
    }

    #[inline]
    fn sample_ref(&self, idx: usize) -> SampleRef<'_> {
        if self.uniform_span != 0 {
            let ts = self.base_ts + (idx as i64) * i64::from(self.uniform_span);
            SampleRef {
                ts,
                span: i64::from(self.uniform_span),
                slot: align(ts, 0, FRAME_MS),
                catalog: &self.catalog,
                chunk: self,
                idx,
            }
        } else {
            let (dt, sp, ds) = self.meta[idx];
            SampleRef {
                ts: self.base_ts + i64::from(dt),
                span: i64::from(sp),
                slot: self.base_slot + i64::from(ds),
                catalog: &self.catalog,
                chunk: self,
                idx,
            }
        }
    }

    #[inline]
    fn get_val(&self, sample_idx: usize, channel: usize) -> Option<f64> {
        let n_ch = usize::from(self.n_ch);
        if channel >= n_ch {
            return None;
        }
        if !self.sealed {
            return Some(self.raw_values[sample_idx * n_ch + channel]);
        }
        let (mode, off, base) = self.ch_desc[channel];
        let (off, base) = (usize::from(off), usize::from(base));
        let delta = || f64::from(self.i16_pool[off + sample_idx]);
        let v = match mode {
            0 => f64::from(self.f32_pool[off]),
            1 => self.f64_pool[base],
            2 => f64::from(self.f32_pool[off + sample_idx]),
            3 => self.f64_pool[base] + f64::from(self.f32_pool[off + sample_idx]),
            5 => self.f64_pool[base] + delta(),
            6 => self.f64_pool[base] + delta() * 4096.0,
            10 => self.f64_pool[base] + delta() * 65_536.0,
            7 => f64::from(((self.f64_pool[base] + delta()) / 100.0) as f32),
            8 => f64::from(((self.f64_pool[base] + delta()) / 10.0) as f32),
            9 => f64::from(((self.f64_pool[base] + delta()) / 1000.0) as f32),
            _ => self.f64_pool[base + sample_idx],
        };
        Some(v)
    }

    fn heap_bytes(&self) -> usize {
        self.meta.capacity() * std::mem::size_of::<(i32, u32, i32)>()
            + self.raw_values.capacity() * 8
            + self.ch_desc.capacity() * std::mem::size_of::<(u8, u16, u16)>()
            + self.i16_pool.capacity() * 2
            + self.f32_pool.capacity() * 4
            + self.f64_pool.capacity() * 8
    }
}

const POOL_MAX: usize = u16::MAX as usize;

/// A sealed chunk's values, filled channel by channel. A form is checked on every sample
/// before anything is stored, so the pools only grow by what they keep.
#[derive(Default)]
struct Pools {
    i16: Vec<i16>,
    f32: Vec<f32>,
    f64: Vec<f64>,
}

/// Whether `ok` holds for each of the `len` samples `value(s)`.
#[inline]
fn every(len: usize, value: &impl Fn(usize) -> f64, ok: impl Fn(f64) -> bool) -> bool {
    (0..len).all(|s| ok(value(s)))
}

impl Pools {
    /// Stores the `len` samples of one channel (`value(s)`) in the smallest form that gives
    /// each back bit for bit (fractional readings: within `is_f32_acceptable`) and returns
    /// the channel's descriptor (see `LiveSampleChunk::ch_desc`).
    fn store(&mut self, len: usize, value: impl Fn(usize) -> f64) -> (u8, u16, u16) {
        let v0 = value(0);
        let all_f32 = every(len, &value, is_f32_lossless);
        let all_finite = every(len, &value, f64::is_finite);
        if every(len, &value, |v| same_f64_bits(v, v0)) {
            if all_f32 && self.f32.len() < POOL_MAX {
                let off = self.f32.len() as u16;
                self.f32.push(v0 as f32);
                return (0, off, 0);
            }
            let off = self.f64.len() as u16;
            self.f64.push(v0);
            return (1, 0, off);
        }
        if all_finite && self.i16.len() + len <= POOL_MAX && self.f64.len() < POOL_MAX {
            // Whole steps of one, a page or 64 KiB away from the first sample. Whole units
            // are truncated, the larger steps rounded.
            for (mode, step) in [(5, 1.0), (6, 4096.0), (10, 65_536.0)] {
                let delta = |v: f64| {
                    let d = (v - v0) * (1.0 / step);
                    if !(-32_768.0..=32_767.0).contains(&d) {
                        return None;
                    }
                    let d = if step == 1.0 { d } else { d.round_ties_even() };
                    let d16 = d as i16;
                    ((v0 + f64::from(d16) * step).to_bits() == v.to_bits()).then_some(d16)
                };
                if every(len, &value, |v| delta(v).is_some()) {
                    return self.i16_deltas(mode, v0, len, |s| delta(value(s)));
                }
            }
            // Readings with one to three decimals, read back through `f32`.
            if all_f32 {
                for (mode, scale) in [(8, 10.0), (7, 100.0), (9, 1000.0)] {
                    let base = (v0 * scale).round_ties_even();
                    let delta = |v: f64| {
                        let d = (v * scale).round_ties_even() - base;
                        if !(-32_768.0..=32_767.0).contains(&d) {
                            return None;
                        }
                        let d16 = d as i16;
                        let back = ((base + f64::from(d16)) / scale) as f32;
                        (f64::from(back).to_bits() == v.to_bits()).then_some(d16)
                    };
                    if base.abs() <= 1.0e11 && every(len, &value, |v| delta(v).is_some()) {
                        return self.i16_deltas(mode, base, len, |s| delta(value(s)));
                    }
                }
            }
        }
        if every(len, &value, is_f32_acceptable) && self.f32.len() + len <= POOL_MAX {
            let off = self.f32.len() as u16;
            for s in 0..len {
                self.f32.push(value(s) as f32);
            }
            return (2, off, 0);
        }
        let f32_delta_exact = |v: f64| (v0 + f64::from((v - v0) as f32)).to_bits() == v.to_bits();
        if all_finite
            && self.f32.len() + len <= POOL_MAX
            && self.f64.len() < POOL_MAX
            && every(len, &value, f32_delta_exact)
        {
            let (off, base) = (self.f32.len() as u16, self.f64.len() as u16);
            self.f64.push(v0);
            for s in 0..len {
                self.f32.push((value(s) - v0) as f32);
            }
            return (3, off, base);
        }
        let off = self.f64.len() as u16;
        for s in 0..len {
            self.f64.push(value(s));
        }
        (4, 0, off)
    }

    /// Stores `base` and the `i16` delta of every sample (all known to have one).
    fn i16_deltas(
        &mut self,
        mode: u8,
        base: f64,
        len: usize,
        delta: impl Fn(usize) -> Option<i16>,
    ) -> (u8, u16, u16) {
        let (off, base_off) = (self.i16.len() as u16, self.f64.len() as u16);
        self.f64.push(base);
        for s in 0..len {
            self.i16.push(delta(s).unwrap_or_default());
        }
        (mode, off, base_off)
    }
}

#[derive(Clone, Copy)]
pub(in crate::history) struct SampleRef<'a> {
    pub(in crate::history) ts: i64,
    pub(in crate::history) span: i64,
    pub(in crate::history) slot: i64,
    pub(in crate::history) catalog: &'a Arc<Vec<HistoryChannel>>,
    chunk: &'a LiveSampleChunk,
    idx: usize,
}

impl SampleRef<'_> {
    #[inline]
    pub(in crate::history) fn get(&self, channel: usize) -> Option<f64> {
        self.chunk.get_val(self.idx, channel)
    }

    #[inline]
    pub(in crate::history) fn values_len(&self) -> usize {
        usize::from(self.chunk.n_ch)
    }
}

#[derive(Clone, Default)]
pub(in crate::history) struct LiveSamples {
    chunks: VecDeque<Arc<LiveSampleChunk>>,
    head_skip: usize,
    total_len: usize,
}

impl LiveSamples {
    #[inline]
    pub(in crate::history) fn len(&self) -> usize {
        self.total_len
    }

    #[inline]
    pub(in crate::history) fn is_empty(&self) -> bool {
        self.total_len == 0
    }

    #[inline]
    pub(in crate::history) fn front(&self) -> Option<SampleRef<'_>> {
        let c = self.chunks.front()?;
        (self.head_skip < c.len()).then(|| c.sample_ref(self.head_skip))
    }

    #[inline]
    pub(in crate::history) fn back(&self) -> Option<SampleRef<'_>> {
        let c = self.chunks.back()?;
        let n = c.len();
        (n > 0).then(|| c.sample_ref(n - 1))
    }

    pub(in crate::history) fn push(
        &mut self,
        ts: i64,
        span: i64,
        slot: i64,
        catalog: &Arc<Vec<HistoryChannel>>,
        values: &[f64],
    ) {
        if let Some(back) = self.chunks.back_mut() {
            let chunk = Arc::make_mut(back);
            if chunk.try_append(ts, span, slot, catalog, values) {
                self.total_len += 1;
                return;
            }
            chunk.seal();
        }
        self.chunks.push_back(Arc::new(LiveSampleChunk::new(
            ts,
            span,
            slot,
            catalog.clone(),
            values,
        )));
        self.total_len += 1;
    }

    pub(in crate::history) fn pop_front(&mut self) {
        if self.total_len == 0 {
            return;
        }
        self.total_len -= 1;
        self.head_skip += 1;
        if self
            .chunks
            .front()
            .is_some_and(|c| self.head_skip >= c.len())
        {
            self.chunks.pop_front();
            self.head_skip = 0;
            let reserve = self.chunks.len() + 4;
            if self.chunks.capacity() > reserve * 2 {
                self.chunks.shrink_to(reserve);
            }
        }
    }

    pub(in crate::history) fn iter(&self) -> impl Iterator<Item = SampleRef<'_>> + '_ {
        self.chunks.iter().enumerate().flat_map(move |(ci, c)| {
            let start = if ci == 0 { self.head_skip } else { 0 };
            (start..c.len()).map(move |i| c.sample_ref(i))
        })
    }

    pub(in crate::history) fn iter_by_catalog(
        &self,
    ) -> Vec<(&Arc<Vec<HistoryChannel>>, Vec<SampleRef<'_>>)> {
        let mut groups: Vec<(&Arc<Vec<HistoryChannel>>, Vec<SampleRef<'_>>)> = Vec::new();
        for (ci, c) in self.chunks.iter().enumerate() {
            let start = if ci == 0 { self.head_skip } else { 0 };
            if start >= c.len() {
                continue;
            }
            if let Some(last) = groups
                .last_mut()
                .filter(|(cat, _)| Arc::ptr_eq(cat, &c.catalog))
            {
                last.1.extend((start..c.len()).map(|i| c.sample_ref(i)));
            } else {
                groups.push((
                    &c.catalog,
                    (start..c.len()).map(|i| c.sample_ref(i)).collect(),
                ));
            }
        }
        groups
    }

    pub(in crate::history) fn slot_capacity(&self) -> usize {
        self.chunks.capacity() * LIVE_CHUNK_CAP
    }

    pub(in crate::history) fn value_capacity_bytes(&self) -> usize {
        self.chunks
            .capacity()
            .saturating_mul(std::mem::size_of::<Arc<LiveSampleChunk>>())
            + self.chunks.iter().map(|c| c.heap_bytes()).sum::<usize>()
    }
}

#[derive(Clone, Default)]
pub(in crate::history) struct Live {
    pub(in crate::history) traffic: Option<Arc<traffic::Partition>>,
    pub(in crate::history) pending_traffic: Vec<Arc<traffic::Partition>>,
    pub(in crate::history) measurement: Measurement,
    pub(in crate::history) open_day: Option<i64>,
    pub(in crate::history) evicted: bool,
    pub(super) previous: Option<Stamp>,
    pub(in crate::history) first: Option<Stamp>,
    pub(in crate::history) gaps: VecDeque<Gap>,
    pub(super) catalog: Arc<Vec<HistoryChannel>>,
    pub(in crate::history) samples: LiveSamples,
    pub(in crate::history) frames: VecDeque<i64>,
}
impl Live {
    /// Adds a sample of frame `slot` and drops the samples, frames and gaps older than
    /// `RECENT_MS` (or past `MAX_RECENT`).
    pub(super) fn add_sample(
        &mut self,
        catalog: &[HistoryChannel],
        ts: i64,
        span: i64,
        slot: i64,
        values: &[f64],
    ) {
        if self.catalog.as_slice() != catalog {
            self.catalog = Arc::new(catalog.to_vec());
        }
        self.samples.push(ts, span, slot, &self.catalog, values);
        while self.samples.len() > MAX_RECENT
            || self
                .samples
                .front()
                .is_some_and(|p| p.ts < ts.saturating_sub(RECENT_MS))
        {
            self.evicted = true;
            self.samples.pop_front();
        }
        let cutoff = ts.saturating_sub(RECENT_MS + FRAME_MS);
        trim(&mut self.frames, |&start| start < cutoff, 64);
        let cutoff = ts.saturating_sub(RECENT_MS);
        trim(&mut self.gaps, |g| g.to < cutoff, 16);
    }
}

/// Drops the oldest entries past `MAX_RECENT` or `old`, and frees spare room beyond `spare`.
fn trim<T>(queue: &mut VecDeque<T>, old: impl Fn(&T) -> bool, spare: usize) {
    while queue.len() > MAX_RECENT || queue.front().is_some_and(&old) {
        queue.pop_front();
    }
    let reserve = queue.len() + spare;
    if queue.capacity() > reserve * 2 {
        queue.shrink_to(reserve);
    }
}

pub(super) type SharedLive = Arc<ArcSwap<Live>>;
/// The published samples of each recording directory.
pub(super) static ACTIVE: LazyLock<ArcSwap<HashMap<PathBuf, SharedLive>>> =
    LazyLock::new(Default::default);

/// Aggregate the currently published recent samples without reading history files.
pub fn recent_memory(dir: &Path) -> Option<serde_json::Value> {
    let live = ACTIVE.load().get(dir)?.load_full();
    let values: usize = live.samples.iter().map(|s| s.values_len()).sum();
    let span = live
        .samples
        .front()
        .zip(live.samples.back())
        .map(|(a, b)| b.ts - a.ts);
    Some(serde_json::json!({
        "samples":live.samples.len(), "sampleSlots":live.samples.slot_capacity(),
        "values":values, "valueCapacityBytes":live.samples.value_capacity_bytes(),
        "frames":live.frames.len(), "frameSlots":live.frames.capacity(), "gaps":live.gaps.len(),
        "retainedSpanMs":span, "catalogChannels":live.catalog.len()
    }))
}

pub(in crate::history) fn live(dir: &Path) -> Arc<Live> {
    ACTIVE
        .load()
        .get(dir)
        .map(|s| s.load_full())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A channel's expected form (`ch_desc` mode) and its value at each sample.
    type Column = (u8, fn(f64) -> f64);

    /// Each kind of channel takes the form meant for it and reads back exactly (a
    /// fractional rate: within `is_f32_acceptable`).
    #[test]
    fn sealed_chunk_reads_back_each_form() {
        let columns: [Column; 11] = [
            (0, |_| 3.0),
            (1, |_| 0.1),
            (2, |s| {
                f64::from((s * std::f64::consts::FRAC_1_SQRT_2) as f32)
            }),
            (3, |s| 1.0e12 + s * 0.5),
            (4, |s| if s == 7.0 { f64::NAN } else { 1.0e12 + s }),
            (5, |s| 1.0e9 + s * 3.0),
            (6, |s| 1.0e9 + s * 4096.0 * 40.0),
            (10, |s| s * 65_536.0 * 500.0),
            (8, |s| f64::from((s / 10.0) as f32)),
            (7, |s| f64::from((s * 0.37) as f32)),
            (9, |s| f64::from((s * 0.123) as f32)),
        ];
        let row = |s: usize| columns.map(|(_, f)| f(s as f64));
        let catalog = Arc::new(Vec::new());
        let mut chunk = LiveSampleChunk::new(0, 1000, 0, Arc::clone(&catalog), &row(0));
        for s in 1..LIVE_CHUNK_CAP {
            assert!(chunk.try_append(s as i64 * 1000, 1000, 0, &catalog, &row(s)));
        }
        assert!(chunk.sealed);
        for (c, &(mode, f)) in columns.iter().enumerate() {
            assert_eq!(chunk.ch_desc[c].0, mode, "channel {c}");
            for s in 0..LIVE_CHUNK_CAP {
                let (got, want) = (chunk.get_val(s, c).unwrap(), f(s as f64));
                let close = mode == 2 && (got - want).abs() <= want.abs() * 1e-6;
                assert!(same_f64_bits(got, want) || close, "channel {c} sample {s}");
            }
        }
    }
}
