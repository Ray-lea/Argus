//! Exact interface deltas, independent of rate rounding and minute compaction.
//! Storage follows the UTC history files. Rows inside each file use the
//! local date at collection time, even if the user later changes time zone.
use super::*;
use crate::hardware::NicStats;
use serde::Deserialize;

const SAVE_MS: i64 = 30_000;
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TrafficDay {
    /// Local calendar days since 1970-01-01.
    pub day: i64,
    /// UTC timestamp of the baseline for the first directly counted interval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ms: Option<i64>,
    pub received: u64,
    pub sent: u64,
    pub adapters: Vec<Arc<str>>,
    #[serde(default)]
    pub breakdown: Vec<AdapterTraffic>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
    /// Query-only marker. Do not substitute a zero or a cached estimate.
    #[serde(skip)]
    pub unavailable: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdapterTraffic {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub received: u64,
    pub sent: u64,
}

impl TrafficDay {
    /// Join disjoint contributions. Historical interface names come first so
    /// that a rename does not overwrite the most recent observed name.
    fn append(&mut self, row: &Self) {
        self.add(row.received, row.sent, "");
        for adapter in &row.breakdown {
            self.add_adapter(&adapter.id, &adapter.name, adapter.received, adapter.sent);
        }
        for name in &row.adapters {
            self.add(0, 0, name);
        }
    }

    /// Only reuse a partial estimate with the ledger baseline it was read for.
    pub fn include_history(rows: &mut Vec<Self>, history: &[Self]) {
        for prior in history {
            if let Some(row) = rows.iter_mut().find(|r| r.day == prior.day) {
                if !row.unavailable
                    && !row.estimated
                    && prior.since_ms.is_some()
                    && prior.since_ms == row.since_ms
                {
                    let mut joined = prior.clone();
                    joined.append(row);
                    *row = joined;
                }
            } else if prior.since_ms.is_none() {
                rows.push(prior.clone());
            }
        }
        rows.sort_unstable_by_key(|r| std::cmp::Reverse(r.day));
    }

    fn add_adapter(&mut self, id: &str, name: &str, rx: u64, tx: u64) {
        if let Some(a) = self.breakdown.iter_mut().find(|a| a.id.as_ref() == id) {
            a.received = a.received.saturating_add(rx);
            a.sent = a.sent.saturating_add(tx);
            if a.name.as_ref() != name {
                a.name = name.into();
            }
        } else if self.breakdown.len() < 128 {
            self.breakdown.push(AdapterTraffic {
                id: id.into(),
                name: name.into(),
                received: rx,
                sent: tx,
            });
        }
    }

    fn record(&mut self, rx: u64, tx: u64, name: &str, id: &str) {
        self.add(rx, tx, name);
        if !id.is_empty() {
            self.add_adapter(id, name, rx, tx);
        }
    }

    fn add(&mut self, rx: u64, tx: u64, name: &str) {
        self.received = self.received.saturating_add(rx);
        self.sent = self.sent.saturating_add(tx);
        if !name.is_empty()
            && self.adapters.len() < 128
            && !self.adapters.iter().any(|a| a.as_ref() == name)
        {
            self.adapters.push(name.into());
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Partition {
    utc: i64,
    rows: Vec<TrafficDay>,
    // Only deltas collected while the saved baseline was unreadable.
    #[serde(skip)]
    needs_base: bool,
}

impl Partition {
    fn load(dir: &Path, utc: i64) -> io::Result<Self> {
        let path = day_path(dir, utc).with_extension("traffic");
        let file = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    utc,
                    ..Self::default()
                });
            }
            Err(e) => return Err(e),
        };
        // Older versions clear .hist but do not know about .traffic. Never
        // attach an orphan to a new recording after a downgrade.
        let hist = day_path(dir, utc);
        let meta = file.metadata()?;
        let history = match fs::metadata(&hist) {
            Ok(history) => history,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    utc,
                    ..Self::default()
                });
            }
            Err(e) => return Err(e),
        };
        if let (Ok(created), Ok(saved)) = (history.created(), meta.modified())
            && created > saved
        {
            // Compaction and migration can also replace the history file.
            let saved_ms = saved
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| invalid())?
                .as_millis() as i64;
            let idx = index(&hist).ok_or_else(invalid)?;
            if idx.first.is_none_or(|first| first.ts > saved_ms) {
                return Ok(Self {
                    utc,
                    ..Self::default()
                });
            }
        }
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        let part: Self = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if part.utc != utc
            || part.rows.len() > 3
            // A local date may span UTC files, but each file holds one
            // cumulative row per date. Duplicates are not additive.
            || part.rows.iter().enumerate().any(|(i, r)| {
                r.day.abs_diff(utc) > 1 || part.rows[..i].iter().any(|old| old.day == r.day)
            })
        {
            return Err(invalid());
        }
        Ok(part)
    }

    fn checkpoint(part: &mut Arc<Self>, dir: &Path) -> io::Result<()> {
        if part.needs_base {
            let mut base = Self::load(dir, part.utc)?;
            for delta in &part.rows {
                base.row(delta.day, delta.since_ms.ok_or_else(invalid)?)
                    .append(delta);
            }
            // Subsequent write retries must not add these deltas twice.
            *part = Arc::new(base);
        }
        part.save(dir)
    }

    fn save(&self, dir: &Path) -> io::Result<()> {
        if self.needs_base {
            return Err(invalid());
        }
        let _marker = owned_directory(dir)?;
        let path = day_path(dir, self.utc).with_extension("traffic");
        let tmp = path.with_extension("traffic-tmp");
        let bytes = serde_json::to_vec(self)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid());
        }
        maintenance::remove_if_exists(&tmp)?;
        let mut file = fs::File::create_new(&tmp)?;
        file.write_all(&bytes)?;
        drop(file);
        maintenance::rename_file(&tmp, &path, maintenance::RenameMode::Replace)
    }

    fn row(&mut self, day: i64, since: i64) -> &mut TrafficDay {
        if let Some(i) = self.rows.iter().position(|r| r.day == day) {
            return &mut self.rows[i];
        }
        self.rows.push(TrafficDay {
            day,
            since_ms: Some(since),
            ..Default::default()
        });
        self.rows.last_mut().unwrap()
    }
}

#[cfg(windows)]
fn local_ms(ts: i64) -> i64 {
    historical_local_ms(ts, None)
}

#[cfg(windows)]
fn historical_local_ms(
    ts: i64,
    zone: Option<&windows::Win32::System::Time::DYNAMIC_TIME_ZONE_INFORMATION>,
) -> i64 {
    use windows::Win32::{
        Foundation::SYSTEMTIME,
        System::Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
        },
    };
    // Historical buckets need the offset at the observation, not today's bias.
    convert_time(ts, |utc, local| {
        let mut source = SYSTEMTIME::default();
        let mut target = SYSTEMTIME::default();
        unsafe {
            FileTimeToSystemTime(utc, &mut source)?;
            SystemTimeToTzSpecificLocalTimeEx(zone.map(std::ptr::from_ref), &source, &mut target)?;
            SystemTimeToFileTime(&target, local)
        }
    })
}

#[cfg(windows)]
fn convert_time(
    ts: i64,
    convert: impl FnOnce(
        &windows::Win32::Foundation::FILETIME,
        &mut windows::Win32::Foundation::FILETIME,
    ) -> windows::core::Result<()>,
) -> i64 {
    use windows::Win32::Foundation::FILETIME;
    const EPOCH_MS: i64 = 11_644_473_600_000;
    let ticks = (ts + EPOCH_MS) * 10_000;
    let utc = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut local = FILETIME::default();
    if convert(&utc, &mut local).is_ok() {
        crate::util::filetime_ticks(local) / 10_000 - EPOCH_MS
    } else {
        ts
    }
}

#[cfg(not(windows))]
fn local_ms(ts: i64) -> i64 {
    ts
}

#[derive(Default)]
pub(super) struct Ledger {
    part: Option<Arc<Partition>>,
    pub(super) pending: Vec<Arc<Partition>>,
    previous: Option<i64>,
    next_save: i64,
    dirty: bool,
}

impl Ledger {
    pub(super) fn current(&self) -> Option<Arc<Partition>> {
        self.part.clone()
    }

    pub(super) fn record(&mut self, dir: &Path, ts: i64, nics: &[NicStats], detail: bool) {
        // Live samples already use the current offset.
        #[cfg(windows)]
        let local = convert_time(ts, |utc, local| unsafe {
            windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime(utc, local)
        });
        #[cfg(not(windows))]
        let local = local_ms(ts);
        self.sample(dir, ts, local, nics, detail);
    }

    fn sample(&mut self, dir: &Path, ts: i64, local: i64, nics: &[NicStats], detail: bool) {
        // Enabling history or clearing it starts a fresh baseline, even
        // though the performance sampler may already have been running.
        let previous = self.previous.replace(ts);
        let utc = ts.div_euclid(DAY_MS);
        if self.part.as_ref().is_some_and(|p| p.utc != utc) {
            self.flush(dir);
            if let Some(old) = self.part.take().filter(|_| self.dirty) {
                // Bound memory even if storage remains unavailable for weeks.
                if self.pending.len() >= 31 {
                    self.pending.remove(0);
                }
                self.pending.push(old);
            }
            self.next_save = 0;
        }
        // A backwards clock adjustment can reopen an unsaved day.
        if self.part.is_none() && !self.pending.is_empty() {
            self.part = self
                .pending
                .iter()
                .position(|p| p.utc == utc)
                .map(|index| self.pending.remove(index));
            self.dirty = self.part.is_some();
        }
        self.accumulate(dir, ts, local, previous, nics, detail);
        if (self.dirty || !self.pending.is_empty()) && ts >= self.next_save {
            self.flush(dir);
            self.next_save = ts + SAVE_MS;
        }
    }

    fn accumulate(
        &mut self,
        dir: &Path,
        ts: i64,
        local: i64,
        previous: Option<i64>,
        nics: &[NicStats],
        detail: bool,
    ) {
        let utc = ts.div_euclid(DAY_MS);
        let day = local.div_euclid(DAY_MS);
        let Some(prev) = previous.filter(|&t| t < ts) else {
            return;
        };
        let mut samples = nics
            .iter()
            .filter_map(|n| Some((n.physical_delta?, &n.info)))
            .peekable();
        if samples.peek().is_none() {
            return;
        }
        if self.part.is_none() {
            self.next_save = ts + SAVE_MS;
            match Partition::load(dir, utc) {
                Ok(part) => {
                    self.part = Some(Arc::new(part));
                }
                Err(e) => {
                    crate::diagnostics::file_failure(
                        "traffic read",
                        &day_path(dir, utc).with_extension("traffic"),
                        &e,
                    );
                    self.part = Some(Arc::new(Partition {
                        utc,
                        needs_base: true,
                        ..Default::default()
                    }));
                }
            }
        }
        let part = self.part.as_mut().unwrap();
        let elapsed = ts - prev;
        let since_midnight = local.rem_euclid(DAY_MS);
        // Apportion just the interval straddling midnight. Long gaps have
        // no reliable timing information; attribute them on receipt.
        let before = if elapsed <= MAX_CADENCE_MS {
            (elapsed - since_midnight).max(0)
        } else {
            0
        };
        let split = |bytes: u64| (u128::from(bytes) * before as u128 / elapsed as u128) as u64;
        for ((rx, tx), info) in samples {
            let name = if detail { info.name.as_str() } else { "" };
            let id = if !detail || info.history_guid.is_empty() {
                name
            } else {
                info.history_guid.as_str()
            };
            if rx == 0
                && tx == 0
                && part.rows.iter().any(|r| {
                    r.day == day
                        && (!detail
                            || r.breakdown
                                .iter()
                                .any(|a| a.id.as_ref() == id && a.name.as_ref() == name))
                })
            {
                continue;
            }
            let part = Arc::make_mut(part);
            if before > 0 {
                let (old_rx, old_tx) = (split(rx), split(tx));
                part.row(day - 1, prev).record(old_rx, old_tx, name, id);
                part.row(day, ts - since_midnight)
                    .record(rx - old_rx, tx - old_tx, name, id);
            } else {
                part.row(day, prev).record(rx, tx, name, id);
            }
            self.dirty = true;
        }
        if before > 0 {
            self.flush(dir);
        }
    }

    pub(super) fn flush(&mut self, dir: &Path) -> bool {
        self.pending
            .retain_mut(|part| Partition::checkpoint(part, dir).is_err());
        if self.dirty
            && let Some(part) = &mut self.part
        {
            match Partition::checkpoint(part, dir) {
                Ok(()) => self.dirty = false,
                Err(e) => crate::diagnostics::file_failure(
                    "traffic write",
                    &day_path(dir, part.utc).with_extension("traffic"),
                    &e,
                ),
            }
        }
        !self.dirty && self.pending.is_empty()
    }
}

// The first sample after UTC midnight may also hold the previous local
// date's share of an interval of at most MAX_CADENCE_MS.
fn ledger_dates(start: i64, last: i64) -> std::ops::RangeInclusive<i64> {
    (start - MAX_CADENCE_MS).div_euclid(DAY_MS)..=last.div_euclid(DAY_MS)
}

/// Inclusive local day bounds. The live UTC partition replaces its saved
/// copy, so refreshing the view never counts the same bytes twice.
pub fn daily_traffic(dir: &Path, from: i64, to: i64) -> io::Result<Vec<TrafficDay>> {
    if from > to || from.abs_diff(to) > 31 || from < -719528 || to >= 2932897 {
        return Err(invalid());
    }
    let live = live(dir);
    let mut days = BTreeMap::new();
    let mut unavailable = Vec::new();
    for utc in from - 1..=to + 1 {
        let affected = || ledger_dates(local_ms(utc * DAY_MS), local_ms((utc + 1) * DAY_MS - 1));
        let saved;
        let part = match live
            .traffic
            .iter()
            .chain(&live.pending_traffic)
            .find(|p| p.utc == utc)
        {
            Some(part) if part.needs_base => {
                unavailable.extend(affected());
                unavailable.extend(part.rows.iter().map(|row| row.day));
                continue;
            }
            Some(part) => part.as_ref(),
            None => {
                let Ok(part) = Partition::load(dir, utc) else {
                    unavailable.extend(affected());
                    continue;
                };
                saved = part;
                &saved
            }
        };
        for row in part.rows.iter().filter(|r| (from..=to).contains(&r.day)) {
            let total = days.entry(row.day).or_insert_with(|| TrafficDay {
                day: row.day,
                since_ms: row.since_ms,
                ..Default::default()
            });
            total.append(row);
        }
    }
    for day in unavailable
        .into_iter()
        .filter(|day| (from..=to).contains(day))
    {
        days.insert(
            day,
            TrafficDay {
                day,
                unavailable: true,
                ..Default::default()
            },
        );
    }
    Ok(days.into_values().rev().collect())
}

/// Return separate ledger and historical segments for the month's initial
/// read. The caller can reuse the historical segments on live refresh.
pub fn traffic_with_history(dir: &Path, from: i64, to: i64) -> io::Result<Vec<TrafficDay>> {
    let mut rows = daily_traffic(dir, from, to)?;
    let mut prior = Vec::new();
    for row in &mut rows {
        let Some(since) = row.since_ms else { continue };
        if since.div_euclid(DAY_MS).abs_diff(row.day) > 1 {
            continue;
        }
        let local = local_ms(since);
        if local.div_euclid(DAY_MS) != row.day || local.rem_euclid(DAY_MS) < FRAME_MS {
            continue;
        }
        // Never extrapolate across the first direct interval. Discard the
        // boundary frame if the baseline falls inside it.
        let end = since - since.rem_euclid(FRAME_MS) - 1;
        // Most days start with the recorder. Check the last indexed frame
        // before the baseline before opening any system data blocks.
        if !has_earlier_frames(dir, row.day, end) {
            continue;
        }
        let failed = collect_history(
            dir,
            (row.day - 1) * DAY_MS,
            end,
            &[row.day],
            Some(since),
            &mut prior,
        );
        row.unavailable = failed.contains(&row.day);
    }
    let missing: Vec<_> = (from..=to)
        .filter(|d| !rows.iter().any(|r| r.day == *d))
        .collect();
    if let (Some(first), Some(last)) = (missing.first(), missing.last()) {
        let failed = collect_history(
            dir,
            (first - 1) * DAY_MS,
            (last + 2) * DAY_MS - 1,
            &missing,
            None,
            &mut prior,
        );
        rows.extend(failed.into_iter().map(|day| TrafficDay {
            day,
            unavailable: true,
            ..Default::default()
        }));
    }
    rows.extend(prior);
    Ok(rows)
}

fn has_earlier_frames(dir: &Path, day: i64, end: i64) -> bool {
    let _read = maintenance::PUBLICATION
        .read()
        .unwrap_or_else(|e| e.into_inner());
    (day - 1..=end.div_euclid(DAY_MS)).rev().any(|utc| {
        let path = day_path(dir, utc);
        let Some(idx) = index(&path) else {
            // Let the checked backfill distinguish an I/O failure from an
            // absent day instead of treating a failed probe as complete.
            return !matches!(path.try_exists(), Ok(false));
        };
        if idx.incomplete_hist {
            return true;
        }
        let start = utc * DAY_MS;
        let span = if idx.is_sealed() { MINUTE_MS } else { FRAME_MS };
        let range = idx.range(utc, start, end + 1 - span);
        range
            .last()
            .and_then(|i| idx.frame_day_ms(i))
            .is_some_and(|ms| local_ms(start + i64::from(ms)).div_euclid(DAY_MS) == day)
    })
}

fn collect_history(
    dir: &Path,
    start: i64,
    end: i64,
    missing: &[i64],
    since_ms: Option<i64>,
    rows: &mut Vec<TrafficDay>,
) -> Vec<i64> {
    let mut failed = Vec::new();
    let mut keys = vec!["netReceive".to_owned(), "netSend".to_owned()];
    let mut cards = BTreeMap::new();
    for channel in channels(dir, start, end) {
        if channel.key.starts_with("nic.")
            && let Some(id) = channel.device
        {
            cards.insert(id, channel.label);
            keys.push(channel.key);
        }
    }
    let mut estimates = BTreeMap::new();
    for chunk in keys.chunks(128) {
        let data = series::recorded_bytes(dir, start, end, chunk, &mut failed);
        for (i, ts) in data.ts.iter().enumerate() {
            let day = local_ms(*ts).div_euclid(DAY_MS);
            if !missing.contains(&day) {
                continue;
            }
            for (key, col) in &data.series {
                let Some(value) = col.mean[i] else {
                    continue;
                };
                let bytes = value.round() as u64;
                let row = estimates.entry(day).or_insert_with(|| TrafficDay {
                    day,
                    since_ms,
                    estimated: true,
                    ..Default::default()
                });
                match key.as_str() {
                    "netReceive" => row.add(bytes, 0, ""),
                    "netSend" => row.add(0, bytes, ""),
                    _ => {
                        if let Some((id, metric)) =
                            key.strip_prefix("nic.").and_then(|k| k.rsplit_once('.'))
                            && let Some(name) = cards.get(id)
                        {
                            row.add(0, 0, name);
                            let (rx, tx) = if metric == "receive" {
                                (bytes, 0)
                            } else {
                                (0, bytes)
                            };
                            row.add_adapter(id, name, rx, tx);
                        }
                    }
                }
            }
        }
    }
    let affected: Vec<_> = missing
        .iter()
        .copied()
        .filter(|day| {
            failed.iter().any(|utc| {
                let first = local_ms(utc * DAY_MS).div_euclid(DAY_MS);
                let last = local_ms(((utc + 1) * DAY_MS - 1).min(end)).div_euclid(DAY_MS);
                (first..=last).contains(day)
            })
        })
        .collect();
    for mut row in estimates.into_values() {
        if affected.contains(&row.day) {
            continue;
        }
        let mut rx = 0u64;
        let mut tx = 0u64;
        for card in &row.breakdown {
            rx = rx.saturating_add(card.received);
            tx = tx.saturating_add(card.sent);
        }
        if row.received == 0 {
            row.received = rx;
        }
        if row.sent == 0 {
            row.sent = tx;
        }
        if since_ms.is_some() && row.received == 0 && row.sent == 0 {
            continue;
        }
        rows.push(row);
    }
    affected
}

#[cfg(test)]
mod tests {
    use super::super::tests::{snapshot, temp_dir};
    use super::*;

    fn nic(name: &str, delta: Option<(u64, u64)>) -> NicStats {
        let mut nic = NicStats {
            physical_delta: delta,
            ..Default::default()
        };
        Arc::get_mut(&mut nic.info).unwrap().name = name.into();
        nic
    }

    #[cfg(windows)]
    #[test]
    fn historical_midnight_uses_the_offset_on_the_observation_date() {
        use windows::Win32::System::Time::{
            DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation,
        };
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        for index in 0.. {
            assert_eq!(
                unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) },
                0
            );
            let key = zone.TimeZoneKeyName.split(|c| *c == 0).next().unwrap();
            if key
                .iter()
                .copied()
                .eq("Pacific Standard Time".encode_utf16())
            {
                break;
            }
        }
        // 07:30 UTC is 23:30 the previous day in January, 00:30 in July.
        for (ts, hours) in [(1_705_303_800_000, 8), (1_721_028_600_000, 7)] {
            assert_eq!(historical_local_ms(ts, Some(&zone)), ts - hours * 3_600_000);
        }
    }

    #[test]
    fn local_midnight_splits_once_and_utc_rollover_joins_the_same_local_date() {
        let dir = temp_dir("daily-midnight");
        for utc in [19999, 20000] {
            fs::File::create(day_path(&dir, utc)).unwrap();
        }
        let offset = 8 * 3_600_000;
        let midnight = 20_000 * DAY_MS - offset;
        let mut ledger = Ledger::default();
        for (ts, rx, tx) in [
            (midnight - 1500, 100_000, 900),
            (midnight + 500, 101, 20),
            (midnight + offset - 500, 0, 1),
            (midnight + offset + 500, 8, 30),
        ] {
            ledger.sample(&dir, ts, ts + offset, &[nic("WLAN", Some((rx, tx)))], true);
        }
        ledger.flush(&dir);
        let days = daily_traffic(&dir, 19999, 20000).unwrap();
        assert_eq!(
            days.iter()
                .map(|r| (r.day, r.received, r.sent))
                .collect::<Vec<_>>(),
            [(20000, 34, 36), (19999, 75, 15)]
        );
        assert_eq!(days[0].adapters.len(), 1);
        assert_eq!(days[0].breakdown[0].received, 34);
        assert_eq!(days[1].breakdown[0].sent, 15);
        assert_eq!(daily_traffic(&dir, 20000, 20000).unwrap().len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn live_and_saved_bytes_survive_restart_without_counting_the_break() {
        let dir = temp_dir("daily-restart");
        let start = 20_000 * DAY_MS + 1_800_000;
        let day = local_ms(start).div_euclid(DAY_MS);
        let read = || {
            let rows = daily_traffic(&dir, day, day).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].adapters.len(), 2);
            let cards = &rows[0].breakdown;
            assert_eq!(cards.len(), 2);
            assert_eq!(cards[0].received * 50, cards[1].received * 43);
            assert_eq!(cards[0].sent + cards[1].sent, rows[0].sent);
            (rows[0].received, rows[0].sent)
        };
        for i in 1..=2 {
            let mut recorder = HistoryRecorder::new(dir.clone());
            let mut sample = snapshot(start + i * 60_000, 0., vec![]);
            sample.hardware.nics = vec![nic("WLAN", Some((9999, 9999)))];
            recorder.record(&sample);
            sample.timestamp += 1000;
            sample.hardware.nics = vec![
                nic("WLAN", Some((43, 17))),
                nic("LAN", Some((50, 12))),
                nic("VPN", None),
            ];
            recorder.record(&sample);
            let expected = (93 * i as u64, 29 * i as u64);
            assert_eq!(read(), expected);
            recorder.stop(false);
            assert_eq!(read(), expected);
        }
        clear(&dir).unwrap();
        assert!(daily_traffic(&dir, day, day).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_rollover_retries_without_losing_either_day() {
        let dir = temp_dir("traffic-retry");
        for utc in [19999, 20000] {
            fs::File::create(day_path(&dir, utc)).unwrap();
        }
        let mut ledger = Ledger::default();
        let midnight = 20_000 * DAY_MS;
        let cards = [nic("LAN", Some((10, 5)))];
        for ts in [midnight - 3000, midnight - 2000, midnight - 1000] {
            ledger.sample(&dir, ts, ts, &cards, true);
        }
        let blocked = day_path(&dir, 19999).with_extension("traffic-tmp");
        fs::create_dir(&blocked).unwrap();
        ledger.sample(&dir, midnight + 1000, midnight + 1000, &cards, true);
        assert_eq!(ledger.pending.len(), 1);
        fs::remove_dir(blocked).unwrap();
        ledger.flush(&dir);
        assert!(ledger.pending.is_empty());
        let rows = daily_traffic(&dir, 19999, 20000).unwrap();
        // The final two-second interval straddles local midnight equally.
        assert_eq!((rows[0].received, rows[1].received), (5, 25));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn utc_midnight_split_marks_both_dates_only_when_the_interval_can_cross() {
        let midnight = 20_000 * DAY_MS;
        let affected = ledger_dates(midnight, midnight + DAY_MS - 1);
        assert_eq!(affected, 19999..=20000);
        assert_eq!(
            ledger_dates(midnight + MAX_CADENCE_MS, midnight + DAY_MS - 1),
            20000..=20000
        );
        let dir = temp_dir("traffic-split-failure");
        let path = day_path(&dir, 20000);
        fs::File::create(&path).unwrap();
        fs::write(path.with_extension("traffic"), b"broken").unwrap();
        let mut ledger = Ledger::default();
        for ts in [midnight - 500, midnight + 500] {
            ledger.sample(&dir, ts, ts, &[nic("LAN", Some((10, 6)))], true);
        }
        let part = ledger.current().unwrap();
        assert!(part.needs_base);
        assert_eq!(part.rows.len(), 2);
        assert!(
            part.rows
                .iter()
                .all(|r| affected.contains(&r.day) && r.received == 5)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn traffic_missing_history_is_empty_but_read_failure_retries() {
        let dir = temp_dir("traffic-read-history");
        let utc = 20000;
        let since = utc * DAY_MS + 6 * 3_600_000;
        let day = local_ms(since).div_euclid(DAY_MS);
        assert!(traffic_with_history(&dir, day, day).unwrap().is_empty());
        let path = day_path(&dir, utc);
        fs::create_dir(&path).unwrap();
        let rows = traffic_with_history(&dir, day, day).unwrap();
        assert!(rows.iter().any(|r| r.day == day && r.unavailable));
        let mut part = Partition::load(&dir, utc).unwrap();
        part.row(day, since).record(7, 2, "LAN", "abc");
        part.save(&dir).unwrap();
        let rows = traffic_with_history(&dir, day, day).unwrap();
        assert!(rows[0].unavailable);
        assert_eq!(rows[0].received, 7);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_rates_use_observed_frames_only_and_never_overlap_the_ledger() {
        let dir = temp_dir("daily-history");
        let start = 20_000 * DAY_MS + 6 * 3_600_000;
        let day = local_ms(start).div_euclid(DAY_MS);
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..6 {
            let mut sample = snapshot(start + i * 1000, 0., vec![]);
            let mut card = nic("LAN", None);
            Arc::get_mut(&mut card.info).unwrap().history_guid = "abc".into();
            card.rx = 100;
            card.tx = 20;
            sample.hardware.nics = vec![card];
            rec.record(&sample);
        }
        rec.stop(false);
        let rows = traffic_with_history(&dir, day, day).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].estimated);
        assert_eq!((rows[0].received, rows[0].sent), (600, 120));
        assert_eq!(rows[0].breakdown[0].received, 600);
        assert!(daily_traffic(&dir, day, day).unwrap().is_empty());
        // A torn append must not turn a readable prefix into a full day's total.
        use std::io::{Seek, SeekFrom, Write};
        let path = day_path(&dir, 20000);
        let original = fs::read(&path).unwrap();
        let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(&[0xff, 0xff]).unwrap();
        forget(&dir);
        assert!(index(&path).unwrap().frame_len() > 0);
        let blocked = traffic_with_history(&dir, day, day).unwrap();
        assert!(blocked[0].unavailable);
        assert_eq!(
            fs::metadata(&path).unwrap().len(),
            original.len() as u64 + 2
        );
        file.set_len(original.len() as u64).unwrap();
        drop(file);
        assert_eq!(fs::read(&path).unwrap(), original);
        let recovered = traffic_with_history(&dir, day, day).unwrap();
        assert!(!recovered[0].unavailable);
        assert_eq!(recovered[0].received, 600);
        let mut part = Partition::load(&dir, 20000).unwrap();
        part.row(day, start).record(7, 2, "LAN", "abc");
        part.save(&dir).unwrap();
        let rows = traffic_with_history(&dir, day, day).unwrap();
        assert_eq!((rows[0].received, rows[0].sent), (7, 2));
        assert_eq!(rows.len(), 1);
        part.rows[0].since_ms = Some(start + 5000);
        part.save(&dir).unwrap();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            forget(&dir);
            let lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(day_path(&dir, 20000))
                .unwrap();
            let blocked = traffic_with_history(&dir, day, day).unwrap();
            assert!(blocked[0].unavailable);
            drop(lock);
        }
        let mut rows = traffic_with_history(&dir, day, day).unwrap();
        let prior = rows.split_off(1);
        TrafficDay::include_history(&mut rows, &prior);
        assert_eq!((rows[0].received, rows[0].sent), (507, 102));
        assert_eq!(rows[0].breakdown[0].received, 507);
        let mut refreshed = daily_traffic(&dir, day, day).unwrap();
        TrafficDay::include_history(&mut refreshed, &prior);
        assert_eq!(refreshed[0].received, 507);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_totals_stay_intact_and_renames_preserve_identity() {
        let mut row: TrafficDay =
            serde_json::from_str(r#"{"day":1,"received":111,"sent":55,"adapters":["LAN"]}"#)
                .unwrap();
        assert!(row.breakdown.is_empty());
        row.record(10, 4, "LAN", "first");
        row.record(20, 2, "Dock", "first");
        row.record(100, 8, "LAN", "second");
        assert_eq!((row.received, row.sent), (241, 69));
        assert_eq!(row.breakdown.len(), 2);
        assert_eq!(row.breakdown[0].name.as_ref(), "Dock");
        assert_eq!(row.breakdown[0].received, 30);
        assert_eq!(row.breakdown[1].sent, 8);
    }

    #[test]
    fn aggregate_only_survives_a_failed_handoff_and_ignores_orphans() {
        let dir = temp_dir("traffic-handoff");
        let ts = 20_000 * DAY_MS + 3_600_000;
        let day = local_ms(ts).div_euclid(DAY_MS);
        let hist = day_path(&dir, 20_000);
        let blocked = hist.with_extension("traffic-tmp");
        let mut rec = HistoryRecorder::new(dir.clone());
        let mut options = super::super::options::Recording::default();
        options.groups.nics = false;
        rec.configure(options);
        let mut card = nic("Test LAN", Some((5, 3)));
        Arc::get_mut(&mut card.info).unwrap().history_guid = "private-id".into();
        let mut sample = snapshot(ts, 0., vec![]);
        sample.hardware.nics = vec![card];
        rec.record(&sample);
        sample.timestamp += 1000;
        rec.record(&sample);
        fs::create_dir(&blocked).unwrap();
        assert!(rec.flush_traffic().is_err());
        fs::remove_dir(blocked).unwrap();
        sample.timestamp += 1000;
        rec.record(&sample);
        rec.flush_traffic().unwrap();
        rec.stop(false);
        drop(rec);
        let rows = daily_traffic(&dir, day, day).unwrap();
        assert_eq!((rows[0].received, rows[0].sent), (10, 6));
        assert!(rows[0].adapters.is_empty() && rows[0].breakdown.is_empty());
        fs::remove_file(hist).unwrap();
        assert!(daily_traffic(&dir, day, day).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn traffic_read_retry_merges_all_deltas_once() {
        let dir = temp_dir("traffic-read-retry");
        let hist = day_path(&dir, 0);
        fs::File::create(&hist).unwrap();
        let mut base = Partition::load(&dir, 0).unwrap();
        base.row(0, 1).record(100, 50, "LAN", "LAN");
        base.save(&dir).unwrap();
        let path = hist.with_extension("traffic");
        let original = fs::read(&path).unwrap();
        fs::write(&path, b"unreadable").unwrap();
        let mut ledger = Ledger::default();
        let cards = [nic("LAN", Some((10, 2)))];
        for ts in [100, 1100, 2100] {
            ledger.sample(&dir, ts, ts, &cards, true);
        }
        assert!(!ledger.flush(&dir));
        assert_eq!(fs::read(&path).unwrap(), b"unreadable");
        fs::write(&path, original).unwrap();
        ledger.sample(&dir, 3100, 3100, &cards, true);
        assert!(ledger.current().unwrap().needs_base);
        ledger.sample(&dir, 31100, 31100, &cards, true);
        assert!(ledger.flush(&dir));
        let rows = daily_traffic(&dir, 0, 0).unwrap();
        assert_eq!((rows[0].received, rows[0].sent), (140, 58));
        assert_eq!(rows[0].breakdown[0].received, 140);
        assert_eq!(rows[0].since_ms, Some(1));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn repeated_date_in_one_partition_is_not_an_extra_delta() {
        let dir = temp_dir("traffic-duplicate-day");
        let hist = day_path(&dir, 0);
        fs::File::create(&hist).unwrap();
        let mut part = Partition::load(&dir, 0).unwrap();
        let day = local_ms(0).div_euclid(DAY_MS);
        part.row(day, 0).record(100, 20, "LAN", "abc");
        part.rows.push(part.rows[0].clone());
        part.save(&dir).unwrap();
        let path = hist.with_extension("traffic");
        let original = fs::read(&path).unwrap();
        let rows = daily_traffic(&dir, day, day).unwrap();
        assert!(rows[0].unavailable, "received {}", rows[0].received);
        let mut ledger = Ledger::default();
        for ts in [100, 1100] {
            ledger.sample(&dir, ts, local_ms(ts), &[nic("LAN", Some((5, 2)))], true);
        }
        assert!(!ledger.flush(&dir));
        assert_eq!(fs::read(&path).unwrap(), original);
        part.rows.pop();
        part.save(&dir).unwrap();
        assert!(ledger.flush(&dir));
        let rows = daily_traffic(&dir, day, day).unwrap();
        assert_eq!((rows[0].received, rows[0].sent), (105, 22));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn broken_partition_does_not_hide_healthy_days() {
        let dir = temp_dir("traffic-isolation");
        for utc in [20000, 20004] {
            fs::File::create(day_path(&dir, utc)).unwrap();
        }
        fs::write(day_path(&dir, 20000).with_extension("traffic"), b"broken").unwrap();
        let mut part = Partition::load(&dir, 20004).unwrap();
        part.row(20004, 20004 * DAY_MS).record(17, 9, "LAN", "test");
        part.save(&dir).unwrap();
        let rows = traffic_with_history(&dir, 19999, 20004).unwrap();
        assert!(rows.iter().any(|r| r.unavailable));
        assert!(rows.iter().any(|r| r.day == 20004 && r.received == 17));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn periodic_save_is_replaced_not_added_and_corrupt_files_are_preserved() {
        let dir = temp_dir("daily-save");
        fs::File::create(day_path(&dir, 0)).unwrap();
        let mut ledger = Ledger::default();
        for ts in [100, 1100, 31100, 61100] {
            ledger.sample(&dir, ts, ts, &[nic("LAN", Some((7, 11)))], true);
        }
        assert_eq!(daily_traffic(&dir, 0, 0).unwrap()[0].sent, 33);
        ledger.flush(&dir);
        assert_eq!(daily_traffic(&dir, 0, 0).unwrap()[0].sent, 33);
        let path = day_path(&dir, 0).with_extension("traffic");
        fs::write(&path, b"broken").unwrap();
        let mut ledger = Ledger::default();
        for ts in [100, 1100] {
            ledger.sample(&dir, ts, ts, &[nic("LAN", Some((1, 1)))], true);
        }
        ledger.flush(&dir);
        let day = local_ms(0).div_euclid(DAY_MS);
        assert!(daily_traffic(&dir, day, day).unwrap()[0].unavailable);
        assert_eq!(fs::read(path).unwrap(), b"broken");
        fs::remove_dir_all(dir).unwrap();
    }
}
