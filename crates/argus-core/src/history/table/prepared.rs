//! Days of a multi-day table query folded ahead in helper threads: per
//! instance of the day, its totals and trends, which the query then adds in
//! one pass. All days in flight share one byte budget.
use super::query::{
    DayFrames, Observed, TrendKey, add_to_last, merge_observation, nothing_measured,
    parse_valid_v5_rolls,
};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) struct PreparedDayRow {
    pub(super) day_id: u32,
    pub(super) totals: Totals,
    /// As `Instance::trend`.
    pub(super) trend: Vec<(u16, f64, i64)>,
}

/// What a row counts against the budget, before its trend.
const ROW_BYTES: usize = std::mem::size_of::<PreparedDayRow>() + 24;
const TREND_POINT_BYTES: usize = std::mem::size_of::<(u16, f64, i64)>();

impl PreparedDayRow {
    fn budget_bytes(&self) -> usize {
        ROW_BYTES + self.trend.len() * TREND_POINT_BYTES
    }
}

pub(super) struct PreparedDayTable {
    pub(super) recorded: i64,
    pub(super) rows: Vec<PreparedDayRow>,
}

impl PreparedDayTable {
    /// What the day counts against the budget of `prepare_day_table`.
    pub(super) fn budget_bytes(&self) -> usize {
        self.rows.iter().map(PreparedDayRow::budget_bytes).sum()
    }
}

/// The byte budget shared by the days of one query.
pub(super) const MAX_PREPARED_TABLE_BYTES: usize = 24 << 20;

/// What a prepared day folds in: a summary, or one frame's metrics of an
/// instance (`Totals::observation`) at `ts` for `span` ms.
enum Observation<'a> {
    Totals(&'a Totals),
    Metrics(&'a Metrics, i64, i64),
}

/// A day being folded, and the budget it draws on.
struct Folding<'a> {
    binning: TableBinning,
    trend_keys: &'a [TrendKey],
    ids: &'a [Identity],
    /// `TableQuery::only`.
    only: Option<u32>,
    budget: &'a AtomicUsize,
    recorded: i64,
    rows: Vec<PreparedDayRow>,
    slot_of: quant::FastMap<u32, u32>,
    overflow: bool,
}

impl Folding<'_> {
    /// Takes `bytes` from the budget; `false`, and the day abandoned, when
    /// it has run out.
    fn reserve(&mut self, bytes: usize) -> bool {
        let prev = self.budget.fetch_add(bytes, Ordering::Relaxed);
        if prev + bytes > MAX_PREPARED_TABLE_BYTES {
            self.budget.fetch_sub(bytes, Ordering::Relaxed);
            self.overflow = true;
            return false;
        }
        true
    }

    /// Folds an observation of the day's instance `day_id` into `bin`, unless
    /// the query is not about it; `false` once the budget has run out.
    fn fold(&mut self, day_id: usize, obs: Observation<'_>, bin: usize) -> bool {
        let Some(id) = self.ids.get(day_id) else {
            return true;
        };
        if self.only.is_some_and(|pid| id.pid != pid) {
            return true;
        }
        let key_id = day_id as u32;
        let slot = if let Some(&s) = self.slot_of.get(&key_id) {
            s as usize
        } else {
            if !self.reserve(ROW_BYTES) {
                return false;
            }
            let s = self.rows.len();
            self.rows.push(PreparedDayRow {
                day_id: key_id,
                totals: Totals::default(),
                trend: Vec::new(),
            });
            self.slot_of.insert(key_id, s as u32);
            s
        };
        let entry = &mut self.rows[slot];
        let (observed, span) = match obs {
            Observation::Totals(t) => {
                entry.totals.merge(*t);
                (Observed::of(t), t.seen)
            }
            Observation::Metrics(m, ts, span) => {
                let observed = merge_observation(&mut entry.totals, m, ts, span);
                let observed = observed.unwrap_or_else(|| {
                    let t = Totals::observation(*m, ts, span);
                    entry.totals.merge(t);
                    Observed::of(&t)
                });
                (observed, span)
            }
        };
        if self.binning.points == 0 {
            return true;
        }
        // One key apart from several, as in `TableQuery::follow`.
        if let [key] = *self.trend_keys {
            let point = key.of_observed(&observed, span);
            self.add_trends(slot, bin, std::iter::once(point))
        } else {
            self.add_trends(slot, bin, observed.points(self.trend_keys, span))
        }
    }

    /// Adds an observation's points, one of each key, to the trends of row
    /// `slot` in `bin`; `false` once the budget has run out.
    #[inline]
    fn add_trends(
        &mut self,
        slot: usize,
        bin: usize,
        points: impl ExactSizeIterator<Item = (f64, i64)> + Clone,
    ) -> bool {
        let bin = bin as u16;
        let trend = &mut self.rows[slot].trend;
        if nothing_measured(points.clone()) || add_to_last(trend, bin, points.clone()) {
            return true;
        }
        if !self.reserve(points.len() * TREND_POINT_BYTES) {
            return false;
        }
        let points = points.map(|(v, n)| (bin, v, n));
        self.rows[slot].trend.extend(points);
        true
    }

    /// Folds the frames (or minutes) of the day from `s` to `e`.
    fn detail(&mut self, frames: &mut DayFrames<'_>, s: i64, e: i64) {
        if e <= s || self.overflow {
            return;
        }
        let Some(d) = frames.read(s, e) else {
            return;
        };
        let binning = self.binning;
        if frames.idx.version == VERSION {
            d.visit_v5_table_frames(|ts, fspan, frows| {
                let mut a = ts.max(s);
                let finish = (ts + fspan).min(e);
                if a >= finish {
                    return true;
                }
                self.recorded += finish - a;
                while a < finish {
                    let bin = binning.bin(a);
                    let next = binning.bin_end(bin, finish);
                    let span = next - a;
                    for (j, m) in frows {
                        if !self.fold(*j, Observation::Metrics(m, ts, span), bin) {
                            return false;
                        }
                    }
                    a = next;
                }
                true
            });
        } else if frames.idx.version == MINUTE_VERSION {
            for i in d.range.clone() {
                if self.overflow {
                    break;
                }
                let recorded = d.v6_table_minute_with(i, binning, s, e, |id, totals, bin| {
                    self.fold(id, Observation::Totals(&totals), bin)
                });
                self.recorded += recorded;
            }
        }
    }
}

/// The day `day` of a query folded ahead, or `None` for a day of an older
/// format or once `budget` has run out (the query then reads the day
/// itself).
pub(super) fn prepare_day_table(
    binning: TableBinning,
    trend_keys: &[TrendKey],
    only: Option<u32>,
    path: &Path,
    day: i64,
    idx: &Arc<Index>,
    budget: &AtomicUsize,
) -> Option<PreparedDayTable> {
    if idx.version != VERSION && idx.version != MINUTE_VERSION {
        return None;
    }
    let mut f = Folding {
        binning,
        trend_keys,
        ids: &idx.ids,
        only,
        budget,
        recorded: 0,
        rows: Vec::new(),
        slot_of: quant::FastMap::default(),
        overflow: false,
    };
    let mut frames = DayFrames::new(path, day, idx);
    let mut start = binning.from.max(day * DAY_MS);
    let end = binning.to.min((day + 1) * DAY_MS);

    if end - start >= PROCESS_ROLL_MS
        && idx.version == VERSION
        && let Ok(bytes) =
            File::open(path.with_extension("roll")).and_then(|mut f| read_bounded(&mut f))
        && bytes.starts_with(v5::V5_ROLL_MAGIC)
    {
        let mut roll_lz_buf = Vec::new();
        let mut batch: Vec<(usize, Totals)> = Vec::with_capacity(256);
        for (a, b, n, comp) in parse_valid_v5_rolls(&bytes, idx) {
            if f.overflow {
                break;
            }
            if a < start || b > end || binning.bin(a) != binning.bin(b - 1) {
                continue;
            }
            batch.clear();
            let ok = v5::visit_v5_roll_rows_buf(
                a,
                b,
                n,
                comp,
                idx.ids.len(),
                &mut roll_lz_buf,
                |j, t| batch.push((j, t)),
            )
            .is_some();
            if !ok {
                continue;
            }
            let bin = binning.bin(a);
            f.detail(&mut frames, start, a);
            if f.overflow {
                break;
            }
            f.recorded += n;
            for (j, t) in batch.drain(..) {
                if !f.fold(j, Observation::Totals(&t), bin) {
                    break;
                }
            }
            start = b;
        }
    }

    f.detail(&mut frames, start, end);
    let day = PreparedDayTable {
        recorded: f.recorded,
        rows: f.rows,
    };
    if f.overflow {
        budget.fetch_sub(day.budget_bytes(), Ordering::Relaxed);
        None
    } else {
        Some(day)
    }
}
