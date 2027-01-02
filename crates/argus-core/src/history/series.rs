//! Chart series: frames, summaries and live samples in buckets aligned to
//! absolute time, and the gaps between recordings.
use super::*;

/// Bucket widths accepted by the history reader, in ascending milliseconds.
pub const SERIES_BUCKETS_MS: [i64; 16] = [
    1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000,
    1_800_000, 3_600_000, 7_200_000, 10_800_000, 21_600_000,
];

#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Column {
    pub mean: Vec<Option<f64>>,
    pub low: Vec<Option<f64>>,
    pub high: Vec<Option<f64>>,
}
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HistorySeries {
    /// UTC midnight of each sealed day contributing to this query, independent of bucket width.
    #[serde(rename = "mergedDays")]
    pub merged_days: Vec<i64>,
    pub bucket: i64,
    pub ts: Vec<i64>,
    pub span: Vec<i64>,
    /// Whether each point is one sample of the last ten minutes, asked for
    /// at one-second buckets: its `span` is the time since the sample
    /// before, a frame or more at a background cadence of 5 s or longer,
    /// yet it averages nothing. Empty while no point is one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sample: Vec<bool>,
    pub frame: Vec<i64>,
    pub series: BTreeMap<String, Column>,
    pub peak: Vec<i64>,
    pub gaps: Vec<Gap>,
    pub settled: i64,
}
#[derive(Clone, Copy)]
pub(super) struct Band {
    pub(super) sum: f64,
    pub(super) low: f64,
    pub(super) high: f64,
    pub(super) n: u32,
}
impl Default for Band {
    fn default() -> Self {
        Self {
            sum: 0.,
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
            n: 0,
        }
    }
}
impl Band {
    pub(super) fn add(&mut self, v: f64) {
        if v.is_finite() {
            self.n += 1;
            self.sum += v;
            self.low = self.low.min(v);
            self.high = self.high.max(v);
        }
    }
    fn merge(&mut self, other: &Band) {
        self.n = self.n.saturating_add(other.n);
        self.sum += other.sum;
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
    }
    /// The mean as one value: `-inf` when the channel was not recorded,
    /// NaN when it was but had no finite value.
    pub(super) fn value(&self) -> f64 {
        if self.n > 0 {
            self.sum / f64::from(self.n)
        } else if self.low == f64::NEG_INFINITY {
            f64::NEG_INFINITY
        } else {
            f64::NAN
        }
    }
}
struct Bucket {
    ts: i64,
    span: i64,
    /// One sample, not a frame or an aggregate (`HistorySeries::sample`).
    sample: bool,
    frame: i64,
    peak: i64,
    max: f64,
    bands: Vec<Band>,
}
impl Bucket {
    fn new(ts: i64, span: i64, n: usize) -> Self {
        Self {
            ts,
            span,
            sample: false,
            frame: 0,
            peak: 0,
            max: f64::NEG_INFINITY,
            bands: vec![Band::default(); n],
        }
    }
    fn update(&mut self, frame: i64, peak: f64, values: impl Iterator<Item = f64>) {
        if self.frame == 0 {
            self.frame = frame;
        }
        if peak > self.max {
            self.max = peak;
            self.peak = frame;
        }
        for (b, v) in self.bands.iter_mut().zip(values) {
            b.add(v);
        }
    }
    /// Adds a merged minute's bands of channels `ids`.
    fn add_minute(&mut self, ts: i64, peak: f64, bands: &[Band], ids: &[usize]) {
        self.update(ts, peak, std::iter::empty());
        for (b, &j) in self.bands.iter_mut().zip(ids) {
            if let Some(v) = bands.get(j).filter(|b| b.n > 0) {
                b.merge(v);
            }
        }
    }
    fn emit(self, out: &mut HistorySeries) {
        // Raw samples and clock changes can produce more timestamps than aligned bins.
        if out.ts.len() >= MAX_BUCKETS || (out.ts.len() + 1) * self.bands.len() > MAX_QUERY_CELLS {
            return;
        }
        out.ts.push(self.ts);
        out.span.push(self.span);
        if self.sample || !out.sample.is_empty() {
            out.sample.resize(out.ts.len() - 1, false);
            out.sample.push(self.sample);
        }
        out.frame.push(self.frame);
        out.peak.push(self.peak);
        for (b, col) in self.bands.into_iter().zip(out.series.values_mut()) {
            col.mean.push((b.n > 0).then(|| b.sum / f64::from(b.n)));
            if out.bucket >= 10_000 || self.span >= MINUTE_MS || !col.low.is_empty() {
                if col.low.len() + 1 < col.mean.len() {
                    col.low.resize(col.mean.len() - 1, None);
                    col.high.resize(col.mean.len() - 1, None);
                }
                col.low.push(finite(b.low));
                col.high.push(finite(b.high));
            }
        }
    }
    fn fold_roll(&mut self, r: &RollRef, ids: &[usize]) {
        if self.frame == 0 {
            self.frame = r.start_ts;
        }
        if r.max > self.max {
            self.max = r.max;
            self.peak = r.peak;
        }
        for (band, &id) in self.bands.iter_mut().zip(ids) {
            if let Some(b) = r.bands.get(id) {
                band.merge(&b);
            }
        }
    }
}

/// Buckets of `bucket` ms aligned to `origin`, of `bands` channels.
#[derive(Clone, Copy)]
struct Grid {
    bucket: i64,
    origin: i64,
    bands: usize,
}
impl Grid {
    /// The bucket of a frame or minute of `resolution` ms at `ts`: its own
    /// when buckets are finer than that.
    fn bin<'a>(
        self,
        acc: &'a mut Option<Bucket>,
        out: &mut HistorySeries,
        ts: i64,
        resolution: i64,
    ) -> &'a mut Bucket {
        if self.bucket < resolution {
            bucket_at(acc, out, ts, resolution, self.bands)
        } else {
            let ts = align(ts, self.origin, self.bucket);
            bucket_at(acc, out, ts, self.bucket, self.bands)
        }
    }
}

fn bucket_at<'a>(
    acc: &'a mut Option<Bucket>,
    out: &mut HistorySeries,
    ts: i64,
    span: i64,
    n: usize,
) -> &'a mut Bucket {
    if acc.as_ref().is_some_and(|b| b.ts != ts)
        && let Some(b) = acc.take()
    {
        b.emit(out);
    }
    acc.get_or_insert_with(|| Bucket::new(ts, span, n))
}

pub(super) fn align(ts: i64, origin: i64, bucket: i64) -> i64 {
    ts.saturating_sub((ts.rem_euclid(bucket) - origin.rem_euclid(bucket)).rem_euclid(bucket))
}

#[cfg(test)]
pub(super) fn gaps(dir: &Path, from: i64, to: i64) -> Vec<Gap> {
    let mut out = Vec::new();
    visit_gaps(dir, &days(dir), from, to, |g| {
        out.push(g);
        out.len() < MAX_BUCKETS
    });
    out
}

pub(super) fn visit_gaps(
    dir: &Path,
    all: &[i64],
    from: i64,
    to: i64,
    mut visit: impl FnMut(Gap) -> bool,
) {
    let first = all.partition_point(|&d| d < from.div_euclid(DAY_MS));
    let end = all.partition_point(|&d| d <= to.div_euclid(DAY_MS));
    let in_range: Vec<(i64, PathBuf, Arc<Index>)> = all
        .get(first..end)
        .unwrap_or_default()
        .iter()
        .filter_map(|&d| {
            let p = day_path(dir, d);
            Some((d, p.clone(), index(&p)?))
        })
        .collect();
    let load = |&d: &i64| index(&day_path(dir, d));
    let older = || edge_before(all[..first].iter().rev().filter_map(load));
    let newer = || start_after(all[end..].iter().filter_map(load));
    visit_gaps_core(dir, &in_range, older, newer, from, to, &mut visit);
}

/// Visits the gaps from `from` to `to`. `loaded` holds the days of the
/// range already loaded, in order; the folder is listed into `entries` (at
/// most once) only for the days they leave out and for the neighbouring
/// days.
fn visit_gaps_loaded(
    dir: &Path,
    entries: &std::cell::OnceCell<Vec<DayEntry>>,
    loaded: &[(i64, PathBuf, Arc<Index>)],
    from: i64,
    to: i64,
    visit: impl FnMut(Gap) -> bool,
) {
    let lo_day = from.div_euclid(DAY_MS);
    let hi_day = to.div_euclid(DAY_MS);
    let listed = || entries.get_or_init(|| day_entries_in(dir, i64::MIN, i64::MAX));
    let within = loaded.first().is_some_and(|x| x.0 >= lo_day)
        && loaded.last().is_some_and(|x| x.0 <= hi_day);
    let has = |day| loaded.binary_search_by_key(&day, |x| x.0).is_ok();
    let reloaded: Vec<(i64, PathBuf, Arc<Index>)>;
    let in_range = if within && hi_day.saturating_sub(lo_day) <= 1 && (lo_day..=hi_day).all(has) {
        loaded
    } else {
        let all = listed();
        let first = all.partition_point(|e| e.day < lo_day);
        let end = all.partition_point(|e| e.day <= hi_day);
        if within && all[first..end].iter().all(|e| has(e.day)) {
            loaded
        } else {
            reloaded = all[first..end]
                .iter()
                .filter_map(|e| match loaded.binary_search_by_key(&e.day, |x| x.0) {
                    Ok(pos) => Some(loaded[pos].clone()),
                    Err(_) => Some((e.day, e.path.clone(), index_entry(e)?)),
                })
                .collect();
            &reloaded
        }
    };
    let older = || {
        let all = listed();
        let days = &all[..all.partition_point(|e| e.day < lo_day)];
        edge_before(days.iter().rev().filter_map(index_entry))
    };
    let newer = || {
        let all = listed();
        let days = &all[all.partition_point(|e| e.day <= hi_day)..];
        start_after(days.iter().filter_map(index_entry))
    };
    visit_gaps_core(dir, in_range, older, newer, from, to, visit);
}

/// The last frame of `days`, newest first, and the markers since it: a day
/// may hold markers alone.
fn edge_before(days: impl Iterator<Item = Arc<Index>>) -> Option<Edge> {
    let mut later = Vec::new();
    for idx in days {
        if let Some(edge) = idx.gap_end() {
            return Some(edge.then(later.into_iter().rev().flatten().collect()));
        }
        later.push(idx.head_marks.clone());
    }
    None
}

/// The first frame of `days`, oldest first, and the markers before it.
fn start_after(days: impl Iterator<Item = Arc<Index>>) -> (Vec<Stamp>, Option<Stamp>) {
    let mut marks = Vec::new();
    for idx in days {
        marks.extend_from_slice(&idx.head_marks);
        if let Some(s) = idx.gap_start() {
            return (marks, Some(s));
        }
    }
    (marks, None)
}

fn visit_gaps_core(
    dir: &Path,
    in_range: &[(i64, PathBuf, Arc<Index>)],
    older: impl Fn() -> Option<Edge>,
    newer: impl FnOnce() -> (Vec<Stamp>, Option<Stamp>),
    from: i64,
    to: i64,
    mut visit: impl FnMut(Gap) -> bool,
) {
    // A merged day tells its part of a gap that started before it.
    let mut held: Option<Gap> = None;
    let whole = visit_gap_parts(dir, in_range, older, newer, from, to, |g| {
        if let Some(h) = &mut held
            && h.to == g.from
            && h.reason == g.reason
        {
            h.to = g.to;
            return true;
        }
        held.replace(g).is_none_or(&mut visit)
    });
    if whole && let Some(g) = held {
        visit(g);
    }
}

/// Returns whether `visit` took them all.
fn visit_gap_parts(
    dir: &Path,
    in_range: &[(i64, PathBuf, Arc<Index>)],
    older: impl Fn() -> Option<Edge>,
    newer: impl FnOnce() -> (Vec<Stamp>, Option<Stamp>),
    from: i64,
    to: i64,
    mut visit: impl FnMut(Gap) -> bool,
) -> bool {
    let crossing = |g: &Gap| g.from <= to && g.to >= from;
    let mut prev: Option<Edge> = None;
    // The markers since `prev`.
    let mut marks = Vec::new();
    for (_, _, idx) in in_range {
        marks.extend_from_slice(&idx.head_marks);
        let Some(s) = idx.gap_start() else {
            continue;
        };
        if prev.is_none() && s.ts >= from {
            prev = older();
        }
        let marks = std::mem::take(&mut marks);
        let edge = match prev {
            Some(edge) => Some(edge.then(marks)),
            None => Edge::opening(marks),
        };
        if let Some(edge) = edge
            && !(edge.gaps(Some(s)).0.into_iter())
                .filter(crossing)
                .all(&mut visit)
        {
            return false;
        }
        prev = idx.gap_end();
        let begin = idx.gaps.partition_point(|g| g.to < from);
        if !(idx.gaps[begin..].iter().copied())
            .take_while(|g| g.from <= to)
            .all(&mut visit)
        {
            return false;
        }
    }
    let prev = prev.or_else(&older);
    if prev.as_ref().is_some_and(|edge| edge.end() > to) {
        return true;
    }
    let (later, next) = newer();
    marks.extend(later);
    let edge = match prev {
        Some(edge) => Some(edge.then(marks)),
        None => Edge::opening(marks),
    };
    let Some(edge) = edge.filter(|edge| edge.end() <= to) else {
        return true;
    };
    let session = live(dir).first.filter(|s| s.ts >= edge.end());
    let next = session
        .filter(|s| next.is_none_or(|b| s.ts < b.ts))
        .or(next);
    let (gaps, off) = edge.gaps(next);
    let off = off.filter(|&start| start < to).map(|from| Gap {
        from,
        to,
        reason: "off",
    });
    gaps.into_iter().chain(off).filter(crossing).all(visit)
}

pub fn series(
    dir: &Path,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: &[String],
) -> HistorySeries {
    read_series(dir, from, to, bucket, origin, keys, true)
}

/// The plot keeps the aggregated result and refreshes just its tail.
/// Streaming a coarse multi-day scan avoids filling the entire decoded
/// frame cache with channels the plot has already reduced to a few points.
pub fn plot_series(
    dir: &Path,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: &[String],
) -> HistorySeries {
    let cache_frames = to.saturating_sub(from) < 2 * DAY_MS || bucket < MINUTE_MS;
    read_series(dir, from, to, bucket, origin, keys, cache_frames)
}

fn read_series(
    dir: &Path,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: &[String],
    cache_frames: bool,
) -> HistorySeries {
    let _read = publication::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    if keys.len() > MAX_CHANNELS || keys.iter().any(|k| k.len() > MAX_METADATA_BYTES) {
        return HistorySeries {
            bucket,
            settled: from,
            ..Default::default()
        };
    }
    let mut out = HistorySeries {
        bucket,
        settled: from,
        series: keys
            .iter()
            .cloned()
            .map(|k| (k, Column::default()))
            .collect(),
        ..Default::default()
    };
    if to < from || !SERIES_BUCKETS_MS.contains(&bucket) {
        return out;
    }
    let first = align(from, origin, bucket);
    let buckets = align(to, origin, bucket).abs_diff(first) / bucket as u64 + 1;
    if buckets > MAX_BUCKETS as u64 || buckets * out.series.len() as u64 > MAX_QUERY_CELLS as u64 {
        return out;
    }
    let live = live(dir);
    let cut = live
        .samples
        .front()
        .map(|s| {
            if !live.evicted && bucket <= FRAME_MS {
                return s.ts;
            }
            let width = if bucket == 2_000 {
                10_000
            } else {
                bucket.max(FRAME_MS)
            };
            align(s.ts.saturating_add(width - 1), origin, width)
        })
        .unwrap_or(i64::MAX);
    let need_gaps = !live.samples.front().is_some_and(|s| s.ts < from);
    // Windows of up to two days (an hour, a day) load those days by name:
    // the folder, with up to months of days, is listed only when the gaps
    // need the days around them.
    let lazy_entries: std::cell::OnceCell<Vec<DayEntry>> = std::cell::OnceCell::new();
    let range_days: Vec<(i64, PathBuf, Arc<Index>)> = if first < cut {
        let limit = to.min(cut.saturating_sub(1));
        let lo_day = first.div_euclid(DAY_MS);
        let hi_day = limit.div_euclid(DAY_MS);
        if hi_day.saturating_sub(lo_day) <= 1
            && let Some(warm) = try_load_warm_sealed_days(dir, lo_day, hi_day)
        {
            warm
        } else if need_gaps || hi_day.saturating_sub(lo_day) <= 1 {
            let entries = lazy_entries.get_or_init(|| day_entries_in(dir, i64::MIN, i64::MAX));
            let s = entries.partition_point(|e| e.day < lo_day);
            let e = entries.partition_point(|e| e.day <= hi_day);
            load_day_entries(&entries[s..e])
        } else {
            indexes_in(dir, lo_day, hi_day)
        }
    } else {
        Vec::new()
    };

    let keys: Vec<_> = out.series.keys().cloned().collect();
    let grid = Grid {
        bucket,
        origin,
        bands: keys.len(),
    };
    let mut acc: Option<Bucket> = None;
    let indices = |catalog: &Catalog| {
        keys.iter()
            .map(|k| catalog.by_key.get(k).copied().unwrap_or(usize::MAX))
            .collect::<Vec<_>>()
    };
    if first < cut {
        let limit = to.min(cut.saturating_sub(1));
        for (day, path, idx) in &range_days {
            let day = *day;
            let sealed = idx.is_sealed();
            let first_ts = if sealed && bucket < MINUTE_MS {
                align(first, 0, MINUTE_MS)
            } else {
                first
            };
            let range = idx.range(day, first_ts, limit);
            if range.is_empty() {
                continue;
            }
            if sealed {
                out.merged_days.push(day * DAY_MS);
            }
            let ids = indices(&idx.catalog);
            let peak = idx
                .catalog
                .by_key
                .get("cpuPeak")
                .copied()
                .unwrap_or(usize::MAX);
            // Raw frames' values come in this order: the keys, then the peak.
            let want: Vec<usize> = ids.iter().copied().chain([peak]).collect();
            let raw_frames = |range: std::ops::Range<usize>,
                              acc: &mut Option<Bucket>,
                              out: &mut HistorySeries| {
                let read = || DayRead::by_frames(path, idx.clone(), range.clone(), false);
                if idx.version == VERSION {
                    let mut visit = |ts, values: &[f64]| {
                        if bucket < FRAME_MS && ts < from {
                            return;
                        }
                        let (vals, pk) = values.split_at(ids.len());
                        let bin = grid.bin(acc, out, ts, FRAME_MS);
                        bin.update(ts, pk[0], vals.iter().copied());
                    };
                    if !idx.try_visit_cached_v5_system_frames(range.clone(), &want, &mut visit)
                        && let Some(d) = read()
                    {
                        d.visit_v5_system_frames(&want, cache_frames, visit);
                    }
                    return;
                }
                if idx.version == MINUTE_VERSION {
                    let mut visit = |ts, bands: &[Band]| {
                        let pk = bands.get(peak).map_or(f64::NEG_INFINITY, Band::value);
                        grid.bin(acc, out, ts, MINUTE_MS)
                            .add_minute(ts, pk, bands, &ids);
                    };
                    if !idx.try_visit_cached_v6_system_minutes(range.clone(), &mut visit)
                        && let Some(d) = read()
                    {
                        d.visit_v6_system_minutes(visit);
                    }
                    return;
                }
                let Some(d) = read() else {
                    return;
                };
                let resolution = if sealed { MINUTE_MS } else { FRAME_MS };
                for i in d.range.clone() {
                    let Some(r) = d.row(i) else { continue };
                    let ts = r.ts();
                    if bucket < resolution && ts < from && !sealed {
                        continue;
                    }
                    let bin = grid.bin(acc, out, ts, resolution);
                    if let Reading::Minute(_, bands) = &r {
                        bin.add_minute(ts, r.get(peak), bands, &ids);
                    } else {
                        bin.update(ts, r.get(peak), ids.iter().map(|&j| r.get(j)));
                    }
                }
            };
            let mut cursor = range.start;
            if bucket >= ROLL_MS {
                for summary in &idx.summaries {
                    if summary.first < cursor || summary.last > range.end {
                        continue;
                    }
                    let ts = align(summary.start_ts, origin, bucket);
                    if align(summary.last_ts, origin, bucket) != ts {
                        continue;
                    }
                    raw_frames(cursor..summary.first, &mut acc, &mut out);
                    bucket_at(&mut acc, &mut out, ts, bucket, keys.len()).fold_roll(summary, &ids);
                    cursor = summary.last;
                }
            }
            raw_frames(cursor..range.end, &mut acc, &mut out);
        }
    }
    let mut last_catalog = None;
    let mut ids = Vec::new();
    let mut peak = usize::MAX;
    for s in live
        .samples
        .iter()
        .filter(|s| s.ts >= first.max(cut) && s.ts <= to)
    {
        if bucket == 1000 && s.ts < from {
            continue;
        }
        if last_catalog.is_none_or(|c| !Arc::ptr_eq(c, s.catalog)) {
            let lookup = |key: &str| {
                s.catalog
                    .iter()
                    .position(|c| c.key == key)
                    .unwrap_or(usize::MAX)
            };
            ids = keys.iter().map(|k| lookup(k)).collect();
            peak = lookup("cpuPeak");
            last_catalog = Some(s.catalog);
        }
        let raw = bucket == 1000;
        let frame = if live.frames.binary_search(&s.slot).is_ok() {
            s.slot
        } else {
            0
        };
        let get = |i| s.get(i).unwrap_or(f64::NAN);
        let bin = bucket_at(
            &mut acc,
            &mut out,
            if raw {
                s.ts
            } else {
                align(s.ts, origin, bucket)
            },
            if raw { s.span } else { bucket },
            keys.len(),
        );
        bin.sample = raw;
        bin.update(frame, get(peak), ids.iter().map(|&j| get(j)));
    }
    if let Some(b) = acc {
        b.emit(&mut out);
    }
    if need_gaps {
        visit_gaps_loaded(dir, &lazy_entries, &range_days, from, to, |g| {
            out.gaps.push(g);
            out.gaps.len() < MAX_BUCKETS
        });
    }
    for g in live.gaps.iter().filter(|g| g.from <= to && g.to >= from) {
        if out.gaps.last().is_none_or(|last| last.to < g.to) {
            out.gaps.push(*g);
        }
    }
    let latest = live.samples.back().map(|s| s.slot).unwrap_or(to);
    out.settled = align(latest.min(to), origin, bucket).max(first);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{snapshot, temp_dir};

    #[test]
    fn a_wide_plot_streams_the_same_values_without_retaining_raw_frames() {
        let dir = temp_dir("plot-stream");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..410 {
            rec.record(&snapshot(base + i * FRAME_MS, (i % 91) as f32, vec![]));
        }
        drop(rec);
        let keys = ["cpu".into(), "memUsed".into(), "absent".into()];
        let from = base - 3 * DAY_MS;
        let to = base + 391 * FRAME_MS;
        let plot = plot_series(&dir, from, to, 10 * MINUTE_MS, base, &keys);
        assert!(plot.ts.len() >= 3);
        assert_eq!(Index::cached_decoded_sys_bytes_for_dir(&dir), 0);
        let full = series(&dir, from, to, 10 * MINUTE_MS, base, &keys);
        assert_eq!(
            serde_json::to_value(plot).unwrap(),
            serde_json::to_value(full).unwrap()
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn live_cutover_owns_whole_buckets_and_alignment_survives_panning() {
        let dir = temp_dir("live-cut");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..618 {
            rec.record(&snapshot(base + i * 1000, i as f32, vec![]));
        }
        let keys = ["cpu".into()];
        let a = series(&dir, base, base + 40_999, 1000, base, &keys);
        assert_eq!(
            &a.ts[..5],
            &[
                base,
                base + 5000,
                base + 10_000,
                base + 15_000,
                base + 20_000
            ]
        );
        assert_eq!(&a.span[..5], &[5000, 5000, 5000, 5000, 1000]);
        // Recorded frames before the cut, the samples themselves after it.
        assert_eq!(&a.sample[..5], &[false, false, false, false, true]);
        assert_eq!(
            &a.series["cpu"].mean[..5],
            &[Some(2.), Some(7.), Some(12.), Some(17.), Some(20.)]
        );
        assert_eq!(a.ts[5], base + 21000);
        let a = series(&dir, base + 31_400, base + 59_999, 10_000, base, &keys);
        let b = series(&dir, base + 38_000, base + 59_999, 10_000, base, &keys);
        assert!(a.sample.is_empty());
        assert_eq!(a.ts, b.ts);
        assert_eq!(a.series["cpu"].mean, b.series["cpu"].mean);
        assert_eq!(a.series["cpu"].low[0], Some(30.));
        assert_eq!(a.series["cpu"].high[0], Some(39.));
        let fresh = series(&dir, base + 615_000, base + 617_000, 1000, base, &keys);
        assert_eq!(fresh.frame, vec![0; 3]);
        assert_eq!(fresh.settled, base + 615_000);
        rec.clear().unwrap();
        assert!(
            series(&dir, base, base + 617_000, 1000, base, &keys)
                .ts
                .is_empty()
        );
        drop(rec);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn samples_a_background_cadence_apart_stay_samples() {
        let dir = temp_dir("slow-samples");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        // Minimized at 5 s: the sampler wakes a little early or late.
        let mut at = base;
        for (i, step) in [0, 5003, 4998, 5003, 4998].into_iter().enumerate() {
            at += step;
            rec.record(&snapshot(at, i as f32, vec![]));
        }
        let keys = ["cpu".into()];
        // Each spans the time since the one before, a frame or more, and
        // stays one sample rather than reading as an average.
        let raw = series(&dir, base, at + 999, 1000, base, &keys);
        assert_eq!(raw.span, vec![1000, 5003, 4998, 5003, 4998]);
        assert_eq!(raw.sample, vec![true; 5]);
        let frames = series(&dir, base, at + 4999, 5000, base, &keys);
        assert!(frames.sample.is_empty());
        drop(rec);
        fs::remove_dir_all(dir).unwrap();
    }
}
