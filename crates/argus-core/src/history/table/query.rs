//! A table query: per instance, the totals over the range and its trends,
//! folded day by day from summaries and frames.
use super::prepared::PreparedDayTable;
use super::*;

#[derive(Clone, Copy)]
pub(in crate::history) struct TableBinning {
    pub(super) from: i64,
    pub(super) to: i64,
    /// Where the last bin ends: `to`, or after it for bins of a given width.
    pub(super) end: i64,
    pub(super) points: usize,
}

impl TableBinning {
    #[inline]
    pub(in crate::history) fn bin(self, ts: i64) -> usize {
        (((i128::from(ts) - i128::from(self.from)) * self.points as i128
            / (i128::from(self.end) - i128::from(self.from))) as usize)
            .min(self.points.saturating_sub(1))
    }

    #[inline]
    pub(in crate::history) fn bin_end(self, bin: usize, finish: i64) -> i64 {
        if self.points == 0 {
            return finish;
        }
        let delta = i128::from(self.end) - i128::from(self.from);
        let bound = i128::from(self.from)
            + (delta * (bin as i128 + 1) + self.points as i128 - 1) / self.points as i128;
        finish.min(bound as i64)
    }
}

/// Which sum of an observation a table's trend follows (`Totals::trend`).
#[derive(Clone, Copy)]
pub(in crate::history) enum TrendKey {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    Npu,
}

impl TrendKey {
    pub(in crate::history) fn of(key: &str) -> Self {
        match key {
            "mem" => Self::Mem,
            "disk" => Self::Disk,
            "net" => Self::Net,
            "gpu" => Self::Gpu,
            "npu" => Self::Npu,
            _ => Self::Cpu,
        }
    }

    /// `Totals::trend` of the observation `o` (of `span` ms).
    #[inline]
    pub(in crate::history) fn of_observed(self, o: &Observed, span: i64) -> (f64, i64) {
        match self {
            Self::Mem => (o.mem_sum, span),
            Self::Disk => (o.disk, o.disk_ms),
            Self::Net if o.net.is_nan() => (0., 0),
            Self::Net => (o.net, o.net_ms),
            Self::Gpu => (o.gpu, span),
            Self::Npu => o.npu.map_or((0., 0), |v| (v, span)),
            Self::Cpu => (o.cpu, span),
        }
    }
}

/// The sums of one observation that a trend can follow.
#[derive(Clone, Copy)]
pub(in crate::history) struct Observed {
    cpu: f64,
    gpu: f64,
    npu: Option<f64>,
    mem_sum: f64,
    net: f64,
    net_ms: i64,
    disk: f64,
    disk_ms: i64,
}

impl Observed {
    /// Those of a summary, which is an observation of `t.seen` ms.
    #[inline]
    pub(super) fn of(t: &Totals) -> Self {
        Self {
            cpu: t.cpu,
            gpu: t.gpu,
            npu: None,
            mem_sum: t.mem_sum,
            net: t.net,
            net_ms: t.net_ms,
            disk: t.disk,
            disk_ms: t.disk_ms,
        }
    }

    /// The point of each of `keys`: a sum, and the milliseconds it is over,
    /// none of either where that use was not recorded.
    #[inline]
    pub(super) fn points(
        &self,
        keys: &[TrendKey],
        span: i64,
    ) -> impl ExactSizeIterator<Item = (f64, i64)> + Clone {
        keys.iter().map(move |key| {
            let (v, n) = key.of_observed(self, span);
            if n > 0 { (v, n) } else { (0., 0) }
        })
    }
}

/// Whether an observation has nothing to add to any trend.
#[inline]
pub(super) fn nothing_measured(mut points: impl Iterator<Item = (f64, i64)>) -> bool {
    points.all(|(_, n)| n <= 0)
}

/// Adds an observation's points to the last ones of `trend`, which holds one
/// of every key for each bin, if those are of `bin`.
#[inline]
pub(super) fn add_to_last<B: Copy + PartialEq>(
    trend: &mut [(B, f64, i64)],
    bin: B,
    points: impl ExactSizeIterator<Item = (f64, i64)>,
) -> bool {
    let last = trend.len().saturating_sub(points.len());
    if trend.get(last).is_none_or(|point| point.0 != bin) {
        return false;
    }
    for (point, (v, n)) in trend[last..].iter_mut().zip(points) {
        point.1 += v;
        point.2 += n;
    }
    true
}

/// `t.merge(Totals::observation(*m, ts, span))` without building the
/// observation: the same products, sums and comparisons in the same order,
/// so the totals come out bit for bit the same. Only for totals already seen
/// (`merge` copies into unseen ones) and use not told by adapter (whose
/// shares a query renumbers first); `None` leaves `t` as it was.
#[inline]
pub(in crate::history) fn merge_observation(
    t: &mut Totals,
    m: &Metrics,
    ts: i64,
    span: i64,
) -> Option<Observed> {
    if t.seen == 0 || !m.gpu_shares.is_empty() {
        return None;
    }
    let ms = span as f64;
    let o = Observed {
        cpu: m.cpu * ms,
        gpu: m.gpu * ms,
        npu: None,
        mem_sum: m.mem as f64 * ms,
        net: m.net * ms,
        net_ms: if m.net.is_finite() { span } else { 0 },
        disk: m
            .disk_read
            .zip(m.disk_write)
            .map_or(0., |(r, w)| (r + w) * ms),
        disk_ms: if m.disk_read.is_some() && m.disk_write.is_some() {
            span
        } else {
            0
        },
    };
    t.first = t.first.min(ts);
    t.last = t.last.max(ts);
    t.seen += span;
    t.cpu += o.cpu;
    t.gpu += o.gpu;
    // `GpuShares::merge` of shares with no adapters: their untold use only.
    t.gpu_shares.untold += m.gpu_shares.untold * ms;
    t.cpu_max = t.cpu_max.max(m.cpu);
    t.mem = t.mem.max(m.mem);
    t.mem_sum += o.mem_sum;
    t.io += m.io * ms;
    t.net_ms += o.net_ms;
    if o.net.is_finite() {
        t.net = if t.net.is_finite() {
            t.net + o.net
        } else {
            o.net
        };
    }
    if let Some(v) = m.disk_read {
        *t.read.get_or_insert(0.) += v * ms;
    }
    if let Some(v) = m.disk_write {
        *t.write.get_or_insert(0.) += v * ms;
    }
    t.disk += o.disk;
    t.disk_ms += o.disk_ms;
    t.gpu_mem = t.gpu_mem.max(m.gpu_mem);
    t.power += m.power.unwrap_or_default() * ms;
    t.power_ms += if m.power.is_some() { span } else { 0 };
    t.threads = t.threads.max(m.threads);
    t.handles = t.handles.max(m.handles);
    Some(o)
}

/// A day file a query reads frames of, its files opened on first use and
/// kept for the next ranges.
pub(super) struct DayFrames<'a> {
    pub(super) path: &'a Path,
    pub(super) day: i64,
    pub(super) idx: &'a Arc<Index>,
    files: Option<(File, Option<File>)>,
}

impl<'a> DayFrames<'a> {
    pub(super) fn new(path: &'a Path, day: i64, idx: &'a Arc<Index>) -> Self {
        Self {
            path,
            day,
            idx,
            files: None,
        }
    }

    /// The frames (or minutes) from `start` to `end`, with their processes.
    pub(super) fn read(&mut self, start: i64, end: i64) -> Option<DayRead> {
        let idx = self.idx;
        let resolution = if idx.is_sealed() { MINUTE_MS } else { FRAME_MS };
        let range = idx.range(self.day, start.saturating_sub(resolution - 1), end - 1);
        if range.is_empty() {
            return None;
        }
        if self.files.is_none() {
            let hf = history_read(self.path, File::open(self.path))?;
            let pf = if idx.version == VERSION {
                File::open(self.path.with_extension("proc")).ok()
            } else {
                None
            };
            self.files = Some((hf, pf));
        }
        let (hf, pf) = self.files.as_mut()?;
        DayRead::by_frames_with_files(
            self.path,
            Arc::clone(idx),
            range,
            false,
            true,
            Some((hf, pf.as_mut())),
        )
    }
}

pub(in crate::history) struct TableQuery<'a> {
    pub(super) from: i64,
    pub(super) to: i64,
    /// `TableBinning::end`.
    pub(super) bins_end: i64,
    pub(super) trend_keys: &'a [TrendKey],
    pub(super) points: usize,
    pub(in crate::history) recorded: i64,
    pub(in crate::history) rows: Vec<(Identity, Instance)>,
    id_to_row: quant::FastMap<Identity, u32>,
    cells: usize,
    name_bytes: usize,
    pub(in crate::history) exhausted: bool,
    /// The adapters' ids, numbered for the query's GPU shares, and those
    /// numbers by channel of the day being read (`day`).
    pub(super) adapters: Vec<String>,
    pub(in crate::history) npu_slot: Option<u16>,
    numbers: Vec<Option<u16>>,
    /// Only the instances of this process ID; every process without it.
    pub(super) only: Option<u32>,
    /// Lowercase executable name fragment, checked before allocating a row.
    pub(super) name: Option<String>,
    roll_lz_buf: Vec<u8>,
    roll_batch: Vec<(usize, Totals)>,
}

#[derive(Default)]
pub(in crate::history) struct Instance {
    pub(in crate::history) totals: Totals,
    /// For each bin the instance was measured in, in order, a point of every
    /// key of the query: the bin, the sum and the milliseconds it is over.
    pub(super) trend: Vec<(usize, f64, i64)>,
}

impl TableQuery<'_> {
    pub(in crate::history) fn new(
        from: i64,
        to: i64,
        trend_keys: &[TrendKey],
        points: usize,
    ) -> TableQuery<'_> {
        TableQuery {
            from,
            to,
            bins_end: to,
            trend_keys,
            points,
            cells: 0,
            name_bytes: 0,
            exhausted: false,
            recorded: 0,
            rows: Vec::new(),
            id_to_row: quant::FastMap::default(),
            adapters: Vec::new(),
            npu_slot: None,
            numbers: Vec::new(),
            only: None,
            name: None,
            roll_lz_buf: Vec::with_capacity(16 * 1024),
            roll_batch: Vec::with_capacity(256),
        }
    }

    /// Numbers the adapters of a day's catalog for the query.
    fn number_adapters(&mut self, catalog: &Catalog) {
        self.numbers.clear();
        for id in adapter_ids(catalog) {
            self.numbers.push(id.and_then(|id| {
                let n = match self.adapters.iter().position(|known| known == id) {
                    Some(n) => n,
                    None => {
                        self.adapters.push(id.to_owned());
                        self.adapters.len() - 1
                    }
                };
                u16::try_from(n).ok()
            }));
        }
        self.npu_slot = self
            .adapters
            .iter()
            .position(|id| id == "npu")
            .and_then(|i| u16::try_from(i).ok());
    }

    #[inline]
    pub(in crate::history) fn binning(&self) -> TableBinning {
        TableBinning {
            from: self.from,
            to: self.to,
            end: self.bins_end,
            points: self.points,
        }
    }

    pub(in crate::history) fn bin(&self, ts: i64) -> usize {
        self.binning().bin(ts)
    }

    pub(in crate::history) fn bin_end(&self, bin: usize, finish: i64) -> i64 {
        self.binning().bin_end(bin, finish)
    }

    #[inline]
    fn wants(&self, id: &Identity) -> bool {
        self.only.is_none_or(|pid| id.pid == pid)
            && self
                .name
                .as_ref()
                .is_none_or(|name| id.name.to_lowercase().contains(name))
    }

    #[inline]
    fn resolve_row_slot(&mut self, id: &Identity) -> Option<usize> {
        if let Some(&slot) = self.id_to_row.get(id) {
            return Some(slot as usize);
        }
        let full = self.rows.len() >= MAX_INSTANCES;
        self.name_bytes += id.name.len();
        if full || self.name_bytes > 32 << 20 {
            self.exhausted = true;
            return None;
        }
        let slot = self.rows.len() as u32;
        self.rows.push((id.clone(), Instance::default()));
        self.id_to_row.insert(id.clone(), slot);
        Some(slot as usize)
    }

    /// `t`'s GPU shares in the query's adapter numbers.
    fn renumbered(&self, mut t: Totals) -> Totals {
        if !t.gpu_shares.is_empty() {
            t.gpu_shares = t
                .gpu_shares
                .renumber(|channel| self.numbers.get(usize::from(channel)).copied().flatten());
        }
        t
    }

    #[inline]
    fn merge_into_slot(&mut self, slot: usize, t: Totals, bin: usize) {
        let t = self.renumbered(t);
        self.rows[slot].1.totals.merge(t);
        if self.points != 0 {
            let mut o = Observed::of(&t);
            o.npu = t.gpu_shares.value(self.npu_slot);
            self.follow(slot, bin, o, t.seen);
        }
    }

    /// Adds an observation to the trends of row `slot` in `bin`.
    #[inline]
    fn follow(&mut self, slot: usize, bin: usize, o: Observed, span: i64) {
        // Every table but those of one process ID has one trend. Its point is
        // worked out once, before the row is looked at: a loop over the keys
        // here made tables read frame by frame a tenth slower.
        if let [key] = *self.trend_keys {
            let point = key.of_observed(&o, span);
            self.add_trends(slot, bin, std::iter::once(point));
        } else {
            self.follow_all(slot, bin, o, span);
        }
    }

    /// `follow` for any number of keys, out of the way of the usual one.
    #[inline(never)]
    fn follow_all(&mut self, slot: usize, bin: usize, o: Observed, span: i64) {
        self.add_trends(slot, bin, o.points(self.trend_keys, span));
    }

    /// Adds an observation's points, one of each key, to the trends of row
    /// `slot` in `bin`; `false` when the query has no room left for more.
    #[inline]
    fn add_trends(
        &mut self,
        slot: usize,
        bin: usize,
        points: impl ExactSizeIterator<Item = (f64, i64)> + Clone,
    ) -> bool {
        if nothing_measured(points.clone()) {
            return true;
        }
        let trend = &mut self.rows[slot].1.trend;
        if !add_to_last(trend, bin, points.clone()) {
            if self.cells + points.len() > MAX_QUERY_CELLS {
                self.exhausted = true;
                return false;
            }
            self.cells += points.len();
            trend.extend(points.map(|(v, n)| (bin, v, n)));
        }
        true
    }

    /// The query's row of the day's instance `day_id`, numbered on first use.
    #[inline]
    fn day_slot(&mut self, day_id: usize, ids: &[Identity], day_map: &mut [u32]) -> Option<usize> {
        // Rejected names need only one comparison per day, even for long-lived processes.
        const EXCLUDED: u32 = u32::MAX - 1;
        let mapped = day_map[day_id];
        if mapped != u32::MAX {
            return (mapped != EXCLUDED).then_some(mapped as usize);
        }
        if !self.wants(&ids[day_id]) {
            day_map[day_id] = EXCLUDED;
            return None;
        }
        let s = self.resolve_row_slot(&ids[day_id])?;
        day_map[day_id] = s as u32;
        Some(s)
    }

    /// Adds a summary of the day's instance `day_id`, whose row `day_map`
    /// keeps so that it is looked up by name once a day.
    #[inline]
    pub(in crate::history) fn add_indexed(
        &mut self,
        day_id: usize,
        ids: &[Identity],
        day_map: &mut [u32],
        t: Totals,
        bin: usize,
    ) {
        if self.exhausted {
            return;
        }
        let Some(slot) = self.day_slot(day_id, ids, day_map) else {
            return;
        };
        self.merge_into_slot(slot, t, bin);
    }

    /// `add_indexed` of `Totals::observation(*m, ts, span)`, mostly without
    /// building it (`merge_observation`).
    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn add_indexed_metrics(
        &mut self,
        day_id: usize,
        ids: &[Identity],
        day_map: &mut [u32],
        m: &Metrics,
        ts: i64,
        span: i64,
        bin: usize,
    ) {
        if self.exhausted {
            return;
        }
        let Some(slot) = self.day_slot(day_id, ids, day_map) else {
            return;
        };
        match merge_observation(&mut self.rows[slot].1.totals, m, ts, span) {
            Some(o) => {
                if self.points != 0 {
                    self.follow(slot, bin, o, span);
                }
            }
            None => self.merge_into_slot(slot, Totals::observation(*m, ts, span), bin),
        }
    }

    /// Adds a summary of the day being read: its GPU shares in the day's
    /// channel numbers.
    pub(in crate::history) fn add(&mut self, id: &Identity, t: Totals, bin: usize) {
        if self.exhausted || !self.wants(id) {
            return;
        }
        let Some(slot) = self.resolve_row_slot(id) else {
            return;
        };
        self.merge_into_slot(slot, t, bin);
    }

    /// Adds a day folded ahead of the query (`prepare_day_table`); `false`
    /// when the query has no room left for its rows.
    pub(super) fn add_prepared(&mut self, idx: &Index, day: PreparedDayTable) -> bool {
        self.number_adapters(&idx.catalog);
        self.recorded += day.recorded;
        for row in day.rows {
            let id = &idx.ids[row.day_id as usize];
            if !self.wants(id) {
                continue;
            }
            let Some(slot) = self.resolve_row_slot(id) else {
                return false;
            };
            let totals = self.renumbered(row.totals);
            self.rows[slot].1.totals.merge(totals);
            // A row has points only in a query with keys.
            for bin in row.trend.chunks(self.trend_keys.len().max(1)) {
                let points = bin.iter().map(|&(_, v, n)| (v, n));
                if !self.add_trends(slot, usize::from(bin[0].0), points) {
                    return false;
                }
            }
        }
        true
    }

    fn detail(&mut self, day: &mut DayFrames<'_>, day_map: &mut [u32], start: i64, end: i64) {
        if end <= start {
            return;
        }
        let Some(d) = day.read(start, end) else {
            return;
        };
        if d.idx.version == VERSION {
            d.visit_v5_table_frames(|ts, fspan, rows| {
                let mut a = ts.max(start);
                let finish = (ts + fspan).min(end);
                if a >= finish {
                    return !self.exhausted;
                }
                self.recorded += finish - a;
                while a < finish {
                    let bin = self.bin(a);
                    let next = self.bin_end(bin, finish);
                    let span = next - a;
                    for (j, m) in rows {
                        self.add_indexed_metrics(*j, &d.idx.ids, day_map, m, ts, span, bin);
                    }
                    a = next;
                }
                !self.exhausted
            });
            return;
        }
        for i in d.range.clone() {
            if self.exhausted {
                return;
            }
            if d.idx.version == MINUTE_VERSION {
                d.v6_table_minute(i, self, day_map, start, end);
                continue;
            }
            if d.idx.version == V4_VERSION {
                if let Some(m) = d.minute(i) {
                    m.table(self, &d.idx, start, end);
                }
                continue;
            }
            let Some(r) = d.row(i) else { continue };
            let ts = r.ts();
            let mut a = ts.max(start);
            let finish = (ts + r.span()).min(end);
            if a >= finish {
                continue;
            }
            let rows = match &r {
                Reading::New(f, _) => d.metrics(f).unwrap_or_default(),
                _ => Vec::new(),
            };
            self.recorded += finish - a;
            while a < finish {
                let bin = self.bin(a);
                let next = self.bin_end(bin, finish);
                let span = next - a;
                for &(j, m) in &rows {
                    self.add_indexed(
                        j,
                        &d.idx.ids,
                        day_map,
                        Totals::observation(m, ts, span),
                        bin,
                    );
                }
                a = next;
            }
        }
    }

    pub(in crate::history) fn day(&mut self, path: &Path, day: i64, idx: Arc<Index>) {
        self.number_adapters(&idx.catalog);
        let mut day_map = vec![u32::MAX; idx.ids.len()];
        let mut frames = DayFrames::new(path, day, &idx);
        let mut start = self.from.max(day * DAY_MS);
        let end = self.to.min((day + 1) * DAY_MS);
        if end - start >= PROCESS_ROLL_MS
            && idx.is_raw()
            && let Ok(bytes) =
                File::open(path.with_extension("roll")).and_then(|mut f| read_bounded(&mut f))
        {
            if idx.version == VERSION && bytes.starts_with(v5::V5_ROLL_MAGIC) {
                for (a, b, n, comp) in parse_valid_v5_rolls(&bytes, &idx) {
                    if self.exhausted {
                        break;
                    }
                    if a < start || b > end || self.bin(a) != self.bin(b - 1) {
                        continue;
                    }
                    self.roll_batch.clear();
                    let mut batch = std::mem::take(&mut self.roll_batch);
                    let ok = v5::visit_v5_roll_rows_buf(
                        a,
                        b,
                        n,
                        comp,
                        idx.ids.len(),
                        &mut self.roll_lz_buf,
                        |j, t| batch.push((j, t)),
                    )
                    .is_some();
                    if !ok {
                        batch.clear();
                        self.roll_batch = batch;
                        continue;
                    }
                    let bin = self.bin(a);
                    self.detail(&mut frames, &mut day_map, start, a);
                    self.recorded += n;
                    for (j, t) in batch.drain(..) {
                        self.add_indexed(j, &idx.ids, &mut day_map, t, bin);
                    }
                    self.roll_batch = batch;
                    start = b;
                }
            } else if idx.version == V3_VERSION {
                packets(&bytes, 0, |_, tag, p| {
                    if self.exhausted || tag != 1 {
                        return false;
                    }
                    let Some(mut roll) = Roll::header(p, &idx) else {
                        return false;
                    };
                    let (a, b, n) = (roll.first, roll.end, roll.recorded);
                    if a < start || b > end || self.bin(a) != self.bin(b - 1) {
                        return true;
                    }
                    if roll.read_rows(p, &idx).is_none() {
                        return false;
                    }
                    let bin = self.bin(a);
                    self.detail(&mut frames, &mut day_map, start, a);
                    self.recorded += n;
                    for (j, t) in roll.rows {
                        self.add_indexed(j, &idx.ids, &mut day_map, t, bin);
                    }
                    start = b;
                    true
                });
            }
        }
        self.detail(&mut frames, &mut day_map, start, end);
    }
}

/// The summaries of a `.roll` file (quarter hours, tag 1, and hours, tag
/// 2) up to the first that overlaps one before it or is damaged, in order
/// of start, longer first.
pub(in crate::history) fn parse_valid_v5_rolls<'a>(
    bytes: &'a [u8],
    idx: &Index,
) -> Vec<(i64, i64, i64, &'a [u8])> {
    let mut roll_entries: Vec<(i64, i64, i64, &'a [u8])> = Vec::new();
    if !bytes.starts_with(v5::V5_ROLL_MAGIC) {
        return roll_entries;
    }
    let mut slice = &bytes[5..];
    let mut max_prev_end: Option<i64> = None;
    let mut count_5m = 0usize;
    let mut count_1h = 0usize;
    while let Some((tag, p, total)) = v5::next_v5_packet(slice) {
        slice = &slice[total..];
        if tag != 1 && tag != 2 {
            break;
        }
        let Some((a, b, n, comp)) = v5::decode_v5_roll_header_tagged(tag, p, idx) else {
            break;
        };
        if max_prev_end.is_some_and(|pe| a < pe) {
            break;
        }
        if tag == 1 {
            if count_5m >= 300 {
                break;
            }
            count_5m += 1;
        } else {
            if count_1h >= 30 {
                break;
            }
            count_1h += 1;
        }
        max_prev_end = Some(b);
        roll_entries.push((a, b, n, comp));
    }
    roll_entries.sort_unstable_by(|x, y| x.0.cmp(&y.0).then_with(|| y.1.cmp(&x.1)));
    roll_entries
}
