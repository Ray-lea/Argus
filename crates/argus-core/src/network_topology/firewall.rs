//! Firewall counters and their rate differences.
//!
//! The platform-independent part accepts cumulative counters from any source
//! and applies the same baseline, reset and interval rules as port counters.
//! The Windows reader collects admitted and blocked connection events from the
//! Security event log; reading that channel requires administrator rights and
//! an enabled audit policy, so a standard user sees every field as unknown.

use super::FirewallTotals;

/// Longest interval between two samples that still supports a rate.
const MAX_RATE_INTERVAL_MS: i64 = 35_000;

/// Cumulative counters reported by a firewall source. `None` fields are
/// unknown; zero is a measured value and must not be substituted for them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FirewallCounters {
    pub admitted_octets: Option<u64>,
    pub blocked_octets: Option<u64>,
    pub observed_input_octets: Option<u64>,
    pub admitted_hits: Option<u64>,
    pub blocked_hits: Option<u64>,
}

/// Turns cumulative firewall counters into totals with per-second rates.
#[derive(Clone, Debug, Default)]
pub struct FirewallCollector {
    previous: Option<(FirewallCounters, i64)>,
}

impl FirewallCollector {
    /// `sample` is the latest counters with the time they were read. `None`
    /// means the source is unavailable; the next sample becomes a new baseline
    /// instead of creating a rate across the gap.
    pub fn observe(&mut self, sample: Option<(FirewallCounters, i64)>) -> FirewallTotals {
        let Some((counters, observed_at)) = sample else {
            self.previous = None;
            return FirewallTotals::default();
        };
        let rates = match self.previous {
            Some((previous, previous_at)) => observed_at
                .checked_sub(previous_at)
                .filter(|ms| *ms > 0 && *ms <= MAX_RATE_INTERVAL_MS)
                .map(|ms| {
                    let secs = ms as f64 / 1000.0;
                    (
                        delta_rate(counters.admitted_octets, previous.admitted_octets, secs),
                        delta_rate(counters.blocked_octets, previous.blocked_octets, secs),
                        delta_rate(counters.admitted_hits, previous.admitted_hits, secs),
                        delta_rate(counters.blocked_hits, previous.blocked_hits, secs),
                    )
                })
                .unwrap_or((None, None, None, None)),
            None => (None, None, None, None),
        };
        self.previous = Some((counters, observed_at));
        let (admitted_rate, blocked_rate, admitted_hits_rate, blocked_hits_rate) = rates;
        let hits = match (counters.admitted_hits, counters.blocked_hits) {
            (Some(admitted), Some(blocked)) => Some(admitted.saturating_add(blocked)),
            (Some(admitted), None) => Some(admitted),
            (None, Some(blocked)) => Some(blocked),
            (None, None) => None,
        };
        FirewallTotals {
            admitted_octets: counters.admitted_octets,
            blocked_octets: counters.blocked_octets,
            hits,
            observed_input_octets: counters.observed_input_octets,
            admitted_rate,
            blocked_rate,
            admitted_hits: counters.admitted_hits,
            blocked_hits: counters.blocked_hits,
            admitted_hits_rate,
            blocked_hits_rate,
        }
    }
}

fn delta_rate(current: Option<u64>, previous: Option<u64>, secs: f64) -> Option<f64> {
    let current = current?;
    let previous = previous?;
    let delta = current.checked_sub(previous)?;
    Some(delta as f64 / secs)
}

#[cfg(windows)]
mod native {
    use std::ffi::c_void;
    use std::sync::mpsc::SyncSender;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use super::FirewallCounters;
    use crate::util::wide;

    const SECURITY_CHANNEL: &str = "Security";
    /// Windows Filtering Platform connection audit events: 5156 admitted,
    /// 5157 blocked. The XPath parser accepts the `EventID` filter and the
    /// numeric `EventRecordID` comparison.
    const QUERY_ALL: &str = "*[System[(EventID=5156 or EventID=5157)]]";
    const QUERY_AFTER: &str =
        "*[System[(EventID=5156 or EventID=5157) and EventRecordID > {last}]]";
    const EVENT_ADMITTED: u16 = 5156;
    const EVENT_BLOCKED: u16 = 5157;

    const EVT_QUERY_CHANNEL_PATH: u32 = 1;
    const EVT_QUERY_REVERSE_DIRECTION: u32 = 512;
    const EVT_RENDER_CONTEXT_VALUES: u32 = 0;
    const EVT_RENDER_EVENT_VALUES: u32 = 0;
    const EVT_VAR_TYPE_UINT64: u32 = 10;
    const EVT_VAR_TYPE_UINT16: u32 = 6;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_NO_MORE_ITEMS: u32 = 259;
    const ERROR_INVALID_DATA: u32 = 13;

    const REFRESH: Duration = Duration::from_millis(2_000);
    const RETRY_DENIED: Duration = Duration::from_secs(30);
    const RETRY_OTHER: Duration = Duration::from_secs(10);

    #[repr(C)]
    #[derive(Clone, Copy)]
    union VariantValue {
        u64_val: u64,
        u16_val: u16,
        pointer: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct EvtVariant {
        value: VariantValue,
        count: u32,
        kind: u32,
    }

    impl Default for EvtVariant {
        fn default() -> Self {
            unsafe { std::mem::zeroed() }
        }
    }

    #[link(name = "wevtapi")]
    unsafe extern "system" {
        fn EvtQuery(session: isize, path: *const u16, query: *const u16, flags: u32) -> isize;
        fn EvtNext(
            result_set: isize,
            events_size: u32,
            events: *mut isize,
            timeout: u32,
            flags: u32,
            returned: *mut u32,
        ) -> i32;
        fn EvtClose(object: isize) -> i32;
        fn EvtCreateRenderContext(
            value_paths_count: u32,
            value_paths: *const *const u16,
            flags: u32,
        ) -> isize;
        fn EvtRender(
            context: isize,
            fragment: isize,
            flags: u32,
            buffer_size: u32,
            buffer: *mut c_void,
            buffer_used: *mut u32,
            property_count: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
    }

    fn last_error() -> u32 {
        unsafe { GetLastError() }
    }

    struct RenderContext(isize);

    impl Drop for RenderContext {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    EvtClose(self.0);
                }
            }
        }
    }

    fn create_render_context() -> Result<RenderContext, u32> {
        let record = wide("Event/System/EventRecordID");
        let event = wide("Event/System/EventID");
        let paths = [record.as_ptr(), event.as_ptr()];
        let handle = unsafe {
            EvtCreateRenderContext(
                paths.len() as u32,
                paths.as_ptr(),
                EVT_RENDER_CONTEXT_VALUES,
            )
        };
        if handle == 0 {
            return Err(last_error());
        }
        Ok(RenderContext(handle))
    }

    fn event_ids(context: &RenderContext, event: isize) -> Result<(u64, u16), u32> {
        let mut values = [EvtVariant::default(); 2];
        let mut used = 0u32;
        let mut count = 0u32;
        let ok = unsafe {
            EvtRender(
                context.0,
                event,
                EVT_RENDER_EVENT_VALUES,
                std::mem::size_of_val(&values) as u32,
                values.as_mut_ptr().cast::<c_void>(),
                &mut used,
                &mut count,
            )
        };
        if ok == 0 {
            return Err(last_error());
        }
        if count < 2
            || values[0].kind != EVT_VAR_TYPE_UINT64
            || values[1].kind != EVT_VAR_TYPE_UINT16
        {
            return Err(ERROR_INVALID_DATA);
        }
        // SAFETY: the variant types were checked above before reading the union.
        let record_id = unsafe { values[0].value.u64_val };
        let event_id = unsafe { values[1].value.u16_val };
        Ok((record_id, event_id))
    }

    /// Reads up to `limit` matching events, newest first.
    fn scan_events(query: &str, limit: usize) -> Result<Vec<(u64, u16)>, u32> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let channel = wide(SECURITY_CHANNEL);
        let query = wide(query);
        let result = unsafe {
            EvtQuery(
                0,
                channel.as_ptr(),
                query.as_ptr(),
                EVT_QUERY_CHANNEL_PATH | EVT_QUERY_REVERSE_DIRECTION,
            )
        };
        if result == 0 {
            return Err(last_error());
        }
        let context = match create_render_context() {
            Ok(context) => context,
            Err(error) => {
                unsafe {
                    EvtClose(result);
                }
                return Err(error);
            }
        };
        let mut found = Vec::new();
        let mut batch = [0isize; 64];
        let mut outcome = Ok(());
        while found.len() < limit {
            let want = (limit - found.len()).min(batch.len());
            let mut returned = 0u32;
            let ok =
                unsafe { EvtNext(result, want as u32, batch.as_mut_ptr(), 0, 0, &mut returned) };
            if ok == 0 {
                let error = last_error();
                if error != ERROR_NO_MORE_ITEMS {
                    outcome = Err(error);
                }
                break;
            }
            if returned == 0 {
                break;
            }
            let mut failed = None;
            for &event in &batch[..returned as usize] {
                let ids = event_ids(&context, event);
                unsafe {
                    EvtClose(event);
                }
                match ids {
                    Ok(ids) => found.push(ids),
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                }
            }
            if let Some(error) = failed {
                outcome = Err(error);
                break;
            }
            if (returned as usize) < want {
                break;
            }
        }
        unsafe {
            EvtClose(result);
        }
        drop(context);
        outcome.map(|()| found)
    }

    #[derive(Default)]
    struct Reader {
        initialized: bool,
        last_record_id: u64,
        admitted: u64,
        blocked: u64,
    }

    impl Reader {
        fn refresh(&mut self) -> Result<FirewallCounters, u32> {
            if !self.initialized {
                let newest = scan_events(QUERY_ALL, 1)?;
                self.last_record_id = newest.first().map(|(record_id, _)| *record_id).unwrap_or(0);
                self.initialized = true;
            } else {
                let query = QUERY_AFTER.replace("{last}", &self.last_record_id.to_string());
                let events = scan_events(&query, 4096)?;
                for (record_id, event_id) in events {
                    self.last_record_id = self.last_record_id.max(record_id);
                    match event_id {
                        EVENT_ADMITTED => self.admitted = self.admitted.saturating_add(1),
                        EVENT_BLOCKED => self.blocked = self.blocked.saturating_add(1),
                        _ => {}
                    }
                }
            }
            Ok(FirewallCounters {
                admitted_hits: Some(self.admitted),
                blocked_hits: Some(self.blocked),
                ..FirewallCounters::default()
            })
        }
    }

    fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or_default()
    }

    /// Reads the firewall audit log on a background thread so a slow or
    /// denied event-log query never delays sampling. The sampling thread only
    /// takes the latest completed sample.
    pub(crate) struct FirewallTracker {
        latest: Arc<Mutex<Option<(FirewallCounters, i64)>>>,
        ask: Option<SyncSender<()>>,
        asked: Instant,
    }

    impl Default for FirewallTracker {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FirewallTracker {
        pub fn new() -> Self {
            let latest = Arc::new(Mutex::new(None));
            let shared = latest.clone();
            let (ask, asks) = std::sync::mpsc::sync_channel::<()>(1);
            let ask = std::thread::Builder::new()
                .name("argus-firewall".into())
                .spawn(move || {
                    let mut reader = Reader::default();
                    let mut retry_at = Instant::now();
                    let mut refresh = |reader: &mut Reader| {
                        if Instant::now() < retry_at {
                            return;
                        }
                        match reader.refresh() {
                            Ok(counters) => {
                                let observed_at = now_ms();
                                *shared.lock().unwrap_or_else(PoisonError::into_inner) =
                                    Some((counters, observed_at));
                            }
                            Err(code) => {
                                crate::diagnostics::warn(
                                    "firewall.eventlog",
                                    format_args!("event log query failed: {code}"),
                                );
                                retry_at = Instant::now()
                                    + if code == ERROR_ACCESS_DENIED {
                                        RETRY_DENIED
                                    } else {
                                        RETRY_OTHER
                                    };
                            }
                        }
                    };
                    refresh(&mut reader);
                    for () in asks {
                        refresh(&mut reader);
                    }
                })
                .ok()
                .map(|_| ask);
            Self {
                latest,
                ask,
                asked: Instant::now(),
            }
        }

        /// The latest counters and their read time; asks the reader for a new
        /// sample once the refresh interval has passed.
        pub fn sample(&mut self) -> Option<(FirewallCounters, i64)> {
            let now = Instant::now();
            if now.saturating_duration_since(self.asked) >= REFRESH
                && let Some(ask) = &self.ask
            {
                let _ = ask.try_send(());
                self.asked = now;
            }
            *self.latest.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn security_log_is_readable_or_access_is_denied() {
            let mut reader = Reader::default();
            match reader.refresh() {
                Ok(counters) => {
                    assert!(counters.admitted_hits.is_some());
                    assert!(counters.blocked_hits.is_some());
                    // A second read only counts new events and never regresses.
                    let next = reader.refresh().expect("second read");
                    assert!(next.admitted_hits.unwrap() >= counters.admitted_hits.unwrap());
                    assert!(next.blocked_hits.unwrap() >= counters.blocked_hits.unwrap());
                }
                Err(ERROR_ACCESS_DENIED) => {}
                Err(other) => panic!("unexpected event log error {other}"),
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use native::FirewallTracker;

#[cfg(test)]
mod tests {
    use super::*;

    fn counters(admitted: u64, blocked: u64) -> FirewallCounters {
        FirewallCounters {
            admitted_hits: Some(admitted),
            blocked_hits: Some(blocked),
            ..FirewallCounters::default()
        }
    }

    #[test]
    fn first_sample_is_a_baseline_without_rates() {
        let mut collector = FirewallCollector::default();
        let totals = collector.observe(Some((counters(4, 1), 10_000)));
        assert_eq!(totals.hits, Some(5));
        assert_eq!(totals.admitted_hits, Some(4));
        assert_eq!(totals.blocked_hits, Some(1));
        assert_eq!(totals.admitted_hits_rate, None);
        assert_eq!(totals.blocked_hits_rate, None);
        assert!(totals.has_data());
    }

    #[test]
    fn counter_differences_produce_event_rates() {
        let mut collector = FirewallCollector::default();
        collector.observe(Some((counters(10, 2), 10_000)));
        let totals = collector.observe(Some((counters(30, 5), 12_000)));
        assert_eq!(totals.admitted_hits_rate, Some(10.0));
        assert_eq!(totals.blocked_hits_rate, Some(1.5));
        assert_eq!(totals.hits, Some(35));
    }

    #[test]
    fn reset_and_invalid_interval_stay_unknown() {
        let mut collector = FirewallCollector::default();
        collector.observe(Some((counters(50, 10), 10_000)));
        let reset = collector.observe(Some((counters(5, 12), 12_000)));
        assert_eq!(reset.admitted_hits_rate, None);
        assert_eq!(reset.blocked_hits_rate, Some(1.0));
        assert_eq!(reset.admitted_hits, Some(5));

        let mut collector = FirewallCollector::default();
        collector.observe(Some((counters(1, 1), 10_000)));
        let gap = collector.observe(Some((counters(100, 100), 50_000)));
        assert_eq!(gap.admitted_hits_rate, None);
        assert_eq!(gap.blocked_hits_rate, None);
    }

    #[test]
    fn missing_source_clears_totals_and_the_next_sample_is_a_baseline() {
        let mut collector = FirewallCollector::default();
        collector.observe(Some((counters(1, 1), 10_000)));
        let missing = collector.observe(None);
        assert!(!missing.has_data());
        assert_eq!(missing.hits, None);
        let back = collector.observe(Some((counters(9, 3), 14_000)));
        assert_eq!(back.admitted_hits_rate, None);
        assert_eq!(back.hits, Some(12));
    }
}
