//! One observed run's readings over a window, in the shape the history page
//! draws the system's (`history::HistorySeries`), so that the observation
//! page draws them with the same lanes, navigator and tooltips.
use super::{
    SAMPLE_MS, SeriesQuery, WatchState,
    chunks::{ChunkedRing, CompactPoint, MetricField, PointSample},
    v2::WatchEntryRing,
};
use crate::history::{Column, Gap, HistorySeries};

const RECENT_CHUNK: usize = 32;

/// Full-resolution snapshots of one (PID, creation time) in this session.
#[derive(Clone, Default)]
pub(super) struct RecentRun {
    samples: ChunkedRing<(CompactPoint, i64), RECENT_CHUNK>,
    evicted: bool,
}

impl RecentRun {
    pub(super) fn memory(&self) -> crate::diagnostics::memory::Estimate {
        let n = self.samples.len();
        crate::diagnostics::memory::Estimate::new(
            n,
            n.next_multiple_of(RECENT_CHUNK) * size_of::<(CompactPoint, i64)>(),
        )
    }

    pub(super) fn latest(&self) -> Option<&CompactPoint> {
        self.samples.back().map(|(p, _)| p)
    }

    pub(super) fn push(&mut self, point: CompactPoint, span: i64) {
        if self.samples.replace_back_if(
            |(last, _)| last.ts == point.ts && last.state == point.state,
            (point, span),
        ) {
            return;
        }
        if self.samples.len() >= crate::history::MAX_RECENT {
            self.samples.pop_front();
            self.evicted = true;
        }
        self.samples.push_back((point, span));
    }

    pub(super) fn needs_prune(&self, now: i64) -> bool {
        let cutoff = now.saturating_sub(crate::history::RECENT_MS);
        self.samples.is_empty() || self.samples.front().is_some_and(|(p, _)| p.ts < cutoff)
    }

    pub(super) fn prune(&mut self, now: i64) -> bool {
        let cutoff = now.saturating_sub(crate::history::RECENT_MS);
        while self.samples.front().is_some_and(|(p, _)| p.ts < cutoff) {
            self.samples.pop_front();
            self.evicted = true;
        }
        !self.samples.is_empty()
    }
}

/// The widest bucket asked for (six hours), and the most points one answer
/// holds; a window that would need more answers empty.
const MAX_BUCKET: i64 = 6 * 60 * 60 * 1000;
const MAX_POINTS: i64 = 20_000;
const MAX_KEYS: usize = 32;
/// Buckets this wide or wider carry their lowest and highest readings too,
/// as the history's do.
const BANDED: i64 = 10_000;
/// The slowest background cadence plus one disk recording interval.
pub(super) const MAX_SPACING_MS: i64 = 30_000 + SAMPLE_MS;

/// The start of the bucket `ts` falls in.
#[inline]
fn align(ts: i64, origin: i64, bucket: i64) -> i64 {
    ts - (ts - origin).rem_euclid(bucket)
}

fn add_gap(out: &mut HistorySeries, query: &SeriesQuery, from: i64, to: i64) {
    if from < to && to >= query.from && from <= query.to {
        out.gaps.push(Gap {
            from,
            to,
            reason: "missing",
        });
    }
}

#[derive(Clone, Copy)]
struct Band {
    sum: f64,
    low: f64,
    high: f64,
    n: u32,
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

struct InlineBucket {
    ts: i64,
    span: i64,
    sample: bool,
    bands: [Band; MAX_KEYS],
}

struct PendingDiskMetric {
    ts: i64,
    vals: [Option<f64>; MAX_KEYS],
}

/// Zero-per-bucket-allocation series accumulator with 1-point disk lookahead.
struct SeriesBuilder<'a> {
    query: &'a SeriesQuery,
    bucket: i64,
    banded: bool,
    first: i64,
    n_keys: usize,
    unique_cols: Vec<(String, Column)>,
    key_col_idx: [usize; MAX_KEYS],
    out: HistorySeries,
    acc: Option<InlineBucket>,
    previous: Option<(i64, i64)>,
    missing: Option<i64>,
    missing_end: i64,
    newest: Option<i64>,
    pending: Option<PendingDiskMetric>,
    stopped: bool,
}

impl<'a> SeriesBuilder<'a> {
    #[allow(clippy::result_large_err)]
    fn new(query: &'a SeriesQuery) -> Result<Self, HistorySeries> {
        let bucket = query.bucket;
        if !(1..=MAX_BUCKET).contains(&bucket)
            || query.to < query.from
            || query.to.saturating_sub(query.from) / bucket > MAX_POINTS
            || query.keys.len() > MAX_KEYS
        {
            return Err(HistorySeries {
                bucket,
                settled: query.from,
                series: query
                    .keys
                    .iter()
                    .map(|key| (key.clone(), Column::default()))
                    .collect(),
                ..Default::default()
            });
        }
        let banded = bucket >= BANDED;
        let est = ((query.to.saturating_sub(query.from) / bucket) as usize + 2).min(20_002);
        let mut unique_cols: Vec<(String, Column)> = Vec::with_capacity(query.keys.len());
        let mut key_col_idx = [0usize; MAX_KEYS];
        for (i, key) in query.keys.iter().enumerate() {
            if let Some(pos) = unique_cols.iter().position(|(k, _)| k == key) {
                key_col_idx[i] = pos;
            } else {
                let pos = unique_cols.len();
                unique_cols.push((
                    key.clone(),
                    Column {
                        mean: Vec::with_capacity(est),
                        low: if banded {
                            Vec::with_capacity(est)
                        } else {
                            Vec::new()
                        },
                        high: if banded {
                            Vec::with_capacity(est)
                        } else {
                            Vec::new()
                        },
                    },
                ));
                key_col_idx[i] = pos;
            }
        }
        Ok(Self {
            query,
            bucket,
            banded,
            first: align(query.from, query.origin, bucket),
            n_keys: query.keys.len(),
            unique_cols,
            key_col_idx,
            out: HistorySeries {
                bucket,
                settled: query.from,
                ts: Vec::with_capacity(est),
                span: Vec::with_capacity(est),
                frame: Vec::with_capacity(est),
                peak: Vec::with_capacity(est),
                ..Default::default()
            },
            acc: None,
            previous: None,
            missing: None,
            missing_end: 0,
            newest: None,
            pending: None,
            stopped: false,
        })
    }

    fn emit_bucket(&mut self, b: InlineBucket) {
        self.out.ts.push(b.ts);
        self.out.span.push(b.span);
        self.out.frame.push(0);
        self.out.peak.push(0);
        if b.sample || !self.out.sample.is_empty() {
            self.out.sample.resize(self.out.ts.len() - 1, false);
            self.out.sample.push(b.sample);
        }
        // Only write once per unique column (matching `BTreeMap::entry` order if keys are unique).
        for i in 0..self.n_keys {
            let col_idx = self.key_col_idx[i];
            let column = &mut self.unique_cols[col_idx].1;
            // Guard against duplicate keys in `query.keys` pushing twice into the same column.
            if column.mean.len() == self.out.ts.len() {
                continue;
            }
            let band = b.bands[i];
            column
                .mean
                .push((band.n > 0).then(|| band.sum / f64::from(band.n)));
            if self.banded {
                column.low.push((band.n > 0).then_some(band.low));
                column.high.push((band.n > 0).then_some(band.high));
            }
        }
    }

    fn flush_pending(&mut self, next_disk_metric_ts: Option<i64>) {
        let Some(pend) = self.pending.take() else {
            return;
        };
        let span = next_disk_metric_ts
            .map(|nts| nts - pend.ts)
            .filter(|d| (1..=MAX_SPACING_MS).contains(d))
            .unwrap_or(SAMPLE_MS);
        self.accept_metric(pend.ts, span, false, &pend.vals[..self.n_keys]);
    }

    fn accept_metric(&mut self, point_ts: i64, span: i64, is_live: bool, vals: &[Option<f64>]) {
        self.previous = Some((point_ts, span));
        let raw = self.bucket <= if is_live { 1_000 } else { SAMPLE_MS };
        if point_ts < if raw { self.query.from } else { self.first } {
            return;
        }
        let ts = if raw {
            point_ts
        } else {
            align(point_ts, self.query.origin, self.bucket)
        };
        self.newest = Some(ts);
        if self.acc.as_ref().is_some_and(|b| b.ts != ts)
            && let Some(done) = self.acc.take()
        {
            self.emit_bucket(done);
        }
        let current = self.acc.get_or_insert_with(|| InlineBucket {
            ts,
            span: if raw { span } else { self.bucket },
            sample: raw,
            bands: [Band::default(); MAX_KEYS],
        });
        for (band, &val_opt) in current.bands[..self.n_keys].iter_mut().zip(vals) {
            if let Some(value) = val_opt {
                band.sum += value;
                band.low = band.low.min(value);
                band.high = band.high.max(value);
                band.n += 1;
            }
        }
    }

    /// Feeds one chronological observation point. Returns `false` once `point_ts > query.to`
    /// so upstream iterators/segment decoders can stop immediately.
    fn push(
        &mut self,
        point_ts: i64,
        state: WatchState,
        has_any_metric: bool,
        live_span: Option<i64>,
        vals: &[Option<f64>],
    ) -> bool {
        if self.stopped {
            return false;
        }
        if !has_any_metric {
            self.flush_pending(None);
            if state == WatchState::Gap {
                let start = self
                    .previous
                    .map_or(point_ts, |(ts, span)| ts.saturating_add(span).min(point_ts));
                self.missing.get_or_insert(start);
                self.missing_end = point_ts.saturating_add(live_span.unwrap_or(SAMPLE_MS).max(1));
            } else if self.missing.is_some() {
                self.missing_end = point_ts;
            }
            return true;
        }

        self.flush_pending(live_span.is_none().then_some(point_ts));

        let delta = self.previous.map(|(ts, _)| point_ts.saturating_sub(ts));
        // Slower background sampling is valid. Recent samples carry explicit
        // interruptions; old files can also have a hole without a marker.
        let gap = self.missing.take().or_else(|| {
            self.previous
                .filter(|_| delta.is_some_and(|d| d > MAX_SPACING_MS))
                .map(|(ts, span)| ts.saturating_add(span))
        });
        if let Some(from) = gap {
            add_gap(&mut self.out, self.query, from, point_ts);
        }
        if point_ts > self.query.to {
            self.stopped = true;
            return false;
        }
        if let Some(span) = live_span.or(delta.filter(|d| *d > 0 && gap.is_none())) {
            self.accept_metric(point_ts, span, live_span.is_some(), vals);
        } else {
            let mut copied = [None; MAX_KEYS];
            copied[..self.n_keys].copy_from_slice(&vals[..self.n_keys]);
            self.pending = Some(PendingDiskMetric {
                ts: point_ts,
                vals: copied,
            });
        }
        true
    }

    fn finish(mut self) -> HistorySeries {
        if !self.stopped {
            self.flush_pending(None);
        }
        if let Some(done) = self.acc.take() {
            self.emit_bucket(done);
        }
        if let Some(from) = self.missing {
            add_gap(
                &mut self.out,
                self.query,
                from,
                self.missing_end.min(self.query.to),
            );
        }
        self.out.settled = self.newest.unwrap_or(self.query.from);
        self.out.series = self.unique_cols.into_iter().collect();
        self.out
    }
}

fn resolve_fields(keys: &[String]) -> [Option<MetricField>; MAX_KEYS] {
    let mut fields = [None; MAX_KEYS];
    for (slot, key) in fields.iter_mut().zip(keys) {
        *slot = MetricField::from_key(key);
    }
    fields
}

fn live_cutover(recent: Option<&RecentRun>, query: &SeriesQuery) -> i64 {
    recent
        .and_then(|run| {
            let ts = run.samples.front()?.0.ts;
            Some(if run.evicted && query.bucket > 1_000 {
                align(
                    ts.saturating_add(query.bucket - 1),
                    query.origin,
                    query.bucket,
                )
            } else {
                ts
            })
        })
        .unwrap_or(i64::MAX)
}

/// The run's `points`, oldest first, over the query's window: each record
/// as one sample at the source resolution (one-second queries for recent
/// snapshots), else averages over aligned buckets with extremes (`BANDED` and
/// wider). Where samples went missing between two records the answer holds
/// a gap. An answer the window or keys would make too large is empty.
pub(super) fn series<'a, P: PointSample + 'a, I: Iterator<Item = &'a P>>(
    saved: impl FnOnce(i64) -> I,
    recent: Option<&'a RecentRun>,
    query: &SeriesQuery,
) -> HistorySeries {
    let mut builder = match SeriesBuilder::new(query) {
        Ok(b) => b,
        Err(empty) => return empty,
    };
    let fields = resolve_fields(&query.keys);
    let n_keys = query.keys.len();
    let mut vals = [None; MAX_KEYS];
    let cut = live_cutover(recent, query);

    if builder.first < cut {
        for p in saved(builder.first) {
            let ts = p.ts();
            if ts >= cut {
                break;
            }
            let has_any = p.has_any_metric();
            if has_any {
                for (k, &f_opt) in fields[..n_keys].iter().enumerate() {
                    vals[k] = f_opt.and_then(|f| p.metric_field(f));
                }
            }
            if !builder.push(ts, p.state(), has_any, None, &vals[..n_keys]) {
                break;
            }
        }
    }
    if !builder.stopped
        && let Some(run) = recent
    {
        for (p, span) in &run.samples {
            if p.ts < cut {
                continue;
            }
            let has_any = p.has_any_metric();
            if has_any {
                for (k, &f_opt) in fields[..n_keys].iter().enumerate() {
                    vals[k] = f_opt.and_then(|f| p.metric_field(f));
                }
            }
            if !builder.push(p.ts, p.state, has_any, Some(*span), &vals[..n_keys]) {
                break;
            }
        }
    }
    builder.finish()
}

/// Queries one run's readings from saved `WatchEntryRing` (selective columnar decode +
/// segment binary search) and optional live `recent`.
pub(super) fn series_from_watch_ring(
    entries: &WatchEntryRing,
    recent: Option<&RecentRun>,
    query: &SeriesQuery,
) -> HistorySeries {
    let mut builder = match SeriesBuilder::new(query) {
        Ok(b) => b,
        Err(empty) => return empty,
    };
    let fields = resolve_fields(&query.keys);
    let n_keys = query.keys.len();
    let cut = live_cutover(recent, query);
    let key = (query.pid, query.create_time.raw());

    if builder.first < cut {
        entries.visit_series_from(
            key,
            builder.first,
            &fields[..n_keys],
            |ts, state, has_any, vals| {
                if ts >= cut {
                    return false;
                }
                builder.push(ts, state, has_any, None, vals)
            },
        );
    }
    if !builder.stopped
        && let Some(run) = recent
    {
        let mut vals = [None; MAX_KEYS];
        for (p, span) in &run.samples {
            if p.ts < cut {
                continue;
            }
            let has_any = p.has_any_metric();
            if has_any {
                for (k, &f_opt) in fields[..n_keys].iter().enumerate() {
                    vals[k] = f_opt.and_then(|f| p.metric_field(f));
                }
            }
            if !builder.push(p.ts, p.state, has_any, Some(*span), &vals[..n_keys]) {
                break;
            }
        }
    }
    builder.finish()
}

#[cfg(test)]
mod tests {
    use super::super::WatchPoint;
    use super::*;

    fn point(ts: i64, memory: u64) -> WatchPoint {
        WatchPoint {
            memory: Some(memory),
            cpu: Some(1.5),
            ..WatchPoint::marker(ts, WatchState::Recording)
        }
    }

    fn query(from: i64, to: i64, bucket: i64) -> SeriesQuery {
        SeriesQuery {
            pid: 1,
            create_time: crate::identity::ProcessBirthMs::from_raw(1),
            from,
            to,
            bucket,
            origin: 0,
            keys: vec!["memory".into(), "cpu".into(), "handles".into()],
        }
    }

    #[test]
    fn records_are_samples_and_wider_buckets_average_with_their_extremes() {
        let points = [
            point(0, 10),
            point(5_000, 20),
            point(10_000, 30),
            point(15_000, 50),
        ];
        let raw = series(|_| points.iter(), None, &query(0, 20_000, 1_000));
        assert_eq!(raw.ts, vec![0, 5_000, 10_000, 15_000]);
        assert_eq!(raw.span, vec![SAMPLE_MS; 4]);
        assert_eq!(raw.sample, vec![true; 4]);
        assert_eq!(raw.series["memory"].mean[1], Some(20.));
        // Recorded readings only: a field no record has stays unknown.
        assert_eq!(raw.series["handles"].mean, vec![None; 4]);
        assert_eq!(raw.settled, 15_000);
        let wide = series(|_| points.iter(), None, &query(0, 20_000, 10_000));
        assert!(wide.sample.is_empty());
        assert_eq!(wide.ts, vec![0, 10_000]);
        assert_eq!(wide.series["memory"].mean, vec![Some(15.), Some(40.)]);
        assert_eq!(wide.series["memory"].low, vec![Some(10.), Some(30.)]);
        assert_eq!(wide.series["memory"].high, vec![Some(20.), Some(50.)]);
    }

    #[test]
    fn recent_samples_replace_disk_points_and_preserve_real_intervals_at_the_cut() {
        let saved = [
            point(0, 10),
            point(5_500, 20),
            point(11_500, 30),
            point(17_250, 40),
        ];
        let mut recent = RecentRun::default();
        for (ts, span) in [
            (5_500, 1_000),
            (6_000, 500),
            (11_500, 5_500),
            (12_520, 1_020),
            (17_250, 4_730),
        ] {
            recent.push(CompactPoint::from_watch_point(&point(ts, 70)), span);
        }
        recent.prune(6_000 + crate::history::RECENT_MS);
        let read = |q: &SeriesQuery| series(|_| saved.iter(), Some(&recent), q);
        let raw = read(&query(0, 18_000, 1_000));
        assert_eq!(raw.ts, [0, 5_500, 6_000, 11_500, 12_520, 17_250]);
        assert_eq!(raw.span, [5_500, 5_500, 500, 5_500, 1_020, 4_730]);
        assert_eq!(
            raw.series["memory"].mean,
            [
                Some(10.),
                Some(20.),
                Some(70.),
                Some(70.),
                Some(70.),
                Some(70.)
            ]
        );
        assert!(raw.gaps.is_empty());
        let tail = read(&query(12_500, 18_000, 1_000));
        assert_eq!(tail.span, [1_020, 4_730]);
        // An evicted partial bucket comes from disk; the next bucket is wholly live.
        let combined = read(&query(0, 18_000, 5_000));
        assert_eq!(combined.ts, [0, 5_500, 10_000, 15_000]);
        assert_eq!(combined.sample, [true, true, false, false]);
        assert_eq!(
            combined.series["memory"].mean,
            [Some(10.), Some(20.), Some(70.), Some(70.)]
        );
        assert!(!recent.prune(17_251 + crate::history::RECENT_MS));
        let old = query(11_500, 18_000, 1_000).recorded(&saved);
        assert_eq!(old.span, [6_000, 5_750]);
    }

    #[test]
    fn trailing_missing_snapshots_end_the_reading_at_the_first_missing_tick() {
        let mut recent = RecentRun::default();
        recent.push(CompactPoint::from_watch_point(&point(30_000, 15)), 30_000);
        recent.push(
            CompactPoint::from_watch_point(&WatchPoint::marker(31_000, WatchState::Gap)),
            1_000,
        );
        recent.push(
            CompactPoint::from_watch_point(&WatchPoint::marker(32_000, WatchState::Gap)),
            1_000,
        );
        let q = query(30_000, 33_000, 1_000);
        let result = series(|_| std::iter::empty::<&WatchPoint>(), Some(&recent), &q);
        assert_eq!(result.span, [30_000]);
        assert_eq!(result.gaps.len(), 1);
        assert_eq!((result.gaps[0].from, result.gaps[0].to), (31_000, 33_000));
    }

    #[test]
    fn missing_samples_leave_a_gap_and_markers_draw_nothing() {
        let points = [
            point(0, 10),
            WatchPoint::marker(5_000, WatchState::Gap),
            point(20_000, 30),
            point(60_000, 40),
            WatchPoint::marker(65_000, WatchState::Exited),
        ];
        let answer = series(|_| points.iter(), None, &query(0, 70_000, 1_000));
        assert_eq!(answer.ts, vec![0, 20_000, 60_000]);
        let gaps: Vec<_> = answer
            .gaps
            .iter()
            .map(|g| (g.from, g.to, g.reason))
            .collect();
        assert_eq!(
            gaps,
            vec![(5_000, 20_000, "missing"), (25_000, 60_000, "missing")]
        );
        // Outside the window: no points, no gaps, and it settles at its start.
        let before = series(|_| points.iter(), None, &query(100_000, 110_000, 1_000));
        assert!(before.ts.is_empty() && before.gaps.is_empty());
        assert_eq!(before.settled, 100_000);
    }

    #[test]
    fn oversized_questions_get_empty_answers() {
        let points = [point(0, 10)];
        assert!(
            series(|_| points.iter(), None, &query(0, 10_000, 0))
                .ts
                .is_empty()
        );
        assert!(
            series(|_| points.iter(), None, &query(10, 0, 1_000))
                .ts
                .is_empty()
        );
        assert!(
            series(
                |_| points.iter(),
                None,
                &query(0, MAX_POINTS * 1_000 + 2_000, 1_000)
            )
            .ts
            .is_empty()
        );
    }
}
