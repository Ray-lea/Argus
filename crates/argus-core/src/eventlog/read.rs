//! Reading the logs through the Windows Event Log API (wevtapi).
//!
//! Each record is rendered for its few system values (`SYSTEM_PATHS`), which
//! is cheap. Formatting its description is not: it opens the publisher's
//! metadata and loads its message resources. A reader therefore keeps the
//! records of its last read and gives a record read again its kept copy,
//! formatting only the records it has not seen, and now and then again the
//! ones it could not format (`RETRY_UNFORMATTED`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_ITEMS, WIN32_ERROR};
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::EventLog::{
    EVT_HANDLE, EVT_VARIANT, EvtCreateRenderContext, EvtFormatMessage, EvtFormatMessageEvent,
    EvtNext, EvtOpenPublisherMetadata, EvtQuery, EvtQueryChannelPath, EvtQueryReverseDirection,
    EvtQueryTolerateQueryErrors, EvtRender, EvtRenderContextUser, EvtRenderContextValues,
    EvtRenderEventValues, EvtVarTypeAnsiString, EvtVarTypeBoolean, EvtVarTypeByte,
    EvtVarTypeFileTime, EvtVarTypeHexInt32, EvtVarTypeHexInt64, EvtVarTypeInt16, EvtVarTypeInt32,
    EvtVarTypeInt64, EvtVarTypeSByte, EvtVarTypeSizeT, EvtVarTypeString, EvtVarTypeUInt16,
    EvtVarTypeUInt32, EvtVarTypeUInt64,
};
use windows::core::{Owned, PCWSTR};

use super::{
    EventLevel, EventList, EventLog, EventQuery, EventRecord, LIMIT_PER_LOG, shown_source,
    tidy_message, xpath,
};
use crate::util::wide;

/// The system values each record is rendered for, in `System`'s order.
const SYSTEM_PATHS: [&str; 6] = [
    "Event/System/Provider/@Name",
    "Event/System/Provider/@EventSourceName",
    "Event/System/EventID",
    "Event/System/Level",
    "Event/System/TimeCreated/@SystemTime",
    "Event/System/EventRecordID",
];

/// Records asked of `EvtNext` at a time.
const BATCH: usize = 64;

/// The values kept of an event without a description.
const DATA_VALUES: usize = 32;

/// How often the records kept without a description are formatted again:
/// their publisher may have been installed, or its message files become
/// readable, since the read that could not format them. Not on every read,
/// since most of them never will be.
const RETRY_UNFORMATTED: Duration = Duration::from_secs(5 * 60);

/// `EvtFormatMessage` filled in the description but left an insert it could
/// not resolve (or ran out of inserts): the text is still the description.
const UNRESOLVED_INSERTS: [WIN32_ERROR; 3] = [
    WIN32_ERROR(15029), // ERROR_EVT_UNRESOLVED_VALUE_INSERT
    WIN32_ERROR(15030), // ERROR_EVT_UNRESOLVED_PARAMETER_INSERT
    WIN32_ERROR(15031), // ERROR_EVT_MAX_INSERTS_REACHED
];

/// The time from 1601-01-01, where FILETIME counts from, to 1970-01-01, in
/// milliseconds.
const UNIX_EPOCH_FROM_1601_MS: i64 = 11_644_473_600_000;

/// Reads the Application and System logs, keeping each record it read last
/// time so that a record read again is not formatted again.
#[derive(Default)]
pub struct EventReader {
    kept: HashMap<(EventLog, u64), Arc<EventRecord>>,
    /// When the kept records without a description were last formatted
    /// again.
    retried: Option<Instant>,
}

/// A record's system values.
struct System {
    provider: String,
    event_source: Option<String>,
    event_id: u32,
    level: u8,
    time: i64,
    record_id: u64,
}

impl EventReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Both logs' records written within `query`'s window, the newest first.
    /// A log that cannot be read is listed as unreadable, not an error.
    pub fn read(&mut self, query: EventQuery) -> EventList {
        let now = now_ms();
        let mut list = EventList::default();
        let paths: Vec<Vec<u16>> = SYSTEM_PATHS.iter().map(|path| wide(path)).collect();
        let paths: Vec<PCWSTR> = paths.iter().map(|path| PCWSTR(path.as_ptr())).collect();
        let system = match unsafe {
            EvtCreateRenderContext(Some(paths.as_slice()), EvtRenderContextValues.0)
        } {
            Ok(context) => unsafe { Owned::new(context) },
            Err(error) => {
                crate::diagnostics::warn(
                    "event log render context failed",
                    format_args!("hresult={:#010x}", error.code().0),
                );
                list.unreadable = EventLog::ALL.to_vec();
                return list;
            }
        };
        let user = unsafe { EvtCreateRenderContext(None, EvtRenderContextUser.0) }
            .ok()
            .map(|context| unsafe { Owned::new(context) });
        let at = Instant::now();
        let retry_unformatted = retry_due(self.retried, at);
        if retry_unformatted {
            self.retried = Some(at);
        }
        let mut read = Read {
            system: *system,
            user: user.as_deref().copied(),
            values: vec![0; 512],
            publishers: Publishers::default(),
            kept: std::mem::take(&mut self.kept),
            next: HashMap::new(),
            retry_unformatted,
            unparsed: 0,
        };
        let started = std::time::Instant::now();
        read_logs(&mut list, |log, records| {
            read.log(log, xpath(query.since, now), records)
        });
        if read.unparsed > 0 {
            // The count is no part of the repeat key, so that refreshes do
            // not write it again and again.
            crate::diagnostics::warn_with_detail(
                "event log records unreadable",
                "system values",
                format_args!("; count={}", read.unparsed),
            );
        }
        log::debug!(
            target: "argus_diagnostics",
            "event log read: records={}; formatted={}; publishers={}; elapsed_ms={}",
            list.records.len(),
            read.publishers.formatted,
            read.publishers.open.len(),
            started.elapsed().as_millis()
        );
        self.kept = read.next;
        list
    }
}

/// Whether a read at `now` formats again the kept records without a
/// description: the first read does, and then one every `RETRY_UNFORMATTED`.
fn retry_due(retried: Option<Instant>, now: Instant) -> bool {
    retried.is_none_or(|at| now.saturating_duration_since(at) >= RETRY_UNFORMATTED)
}

/// Whether `kept`, the last read's copy of the record numbered as `system`
/// is, stands for it: the same record (a cleared log numbers anew), and not
/// one without a description when this read formats those again.
fn reusable(kept: &EventRecord, system: &System, retry_unformatted: bool) -> bool {
    kept.time == system.time
        && kept.event_id == system.event_id
        && kept.provider == system.provider
        && !(retry_unformatted && kept.message.is_empty())
}

/// Reads each log with `read_log`, which appends the log's records and
/// returns whether the log holds more than it took. A log it fails on is
/// listed as unreadable, and the other is still read. The records end up
/// newest first across both logs; one log's records keep their order.
fn read_logs(
    list: &mut EventList,
    mut read_log: impl FnMut(EventLog, &mut Vec<Arc<EventRecord>>) -> windows::core::Result<bool>,
) {
    for log in EventLog::ALL {
        match read_log(log, &mut list.records) {
            Ok(true) => list.truncated.push(log),
            Ok(false) => {}
            Err(error) => {
                crate::diagnostics::warn(
                    "event log read failed",
                    format_args!("log={}; hresult={:#010x}", log.as_str(), error.code().0),
                );
                list.unreadable.push(log);
            }
        }
    }
    list.records
        .sort_by_key(|record| std::cmp::Reverse(record.time));
}

/// One read's handles and buffers.
struct Read {
    system: EVT_HANDLE,
    user: Option<EVT_HANDLE>,
    /// The rendering buffer, 8-byte aligned for `EVT_VARIANT`.
    values: Vec<u64>,
    publishers: Publishers,
    /// The previous read's records, and this read's.
    kept: HashMap<(EventLog, u64), Arc<EventRecord>>,
    next: HashMap<(EventLog, u64), Arc<EventRecord>>,
    /// Whether a kept record without a description is formatted again.
    retry_unformatted: bool,
    /// Records left out because their system values could not be read.
    unparsed: usize,
}

impl Read {
    /// Appends `log`'s records matching `query` to `records`, the newest
    /// first; returns whether the log holds more than were taken.
    fn log(
        &mut self,
        log: EventLog,
        query: String,
        records: &mut Vec<Arc<EventRecord>>,
    ) -> windows::core::Result<bool> {
        let channel = wide(log.channel());
        let query = wide(&query);
        let results = unsafe {
            EvtQuery(
                None,
                PCWSTR(channel.as_ptr()),
                PCWSTR(query.as_ptr()),
                EvtQueryChannelPath.0 | EvtQueryReverseDirection.0 | EvtQueryTolerateQueryErrors.0,
            )
        }?;
        let results = unsafe { Owned::new(results) };
        let mut taken = 0usize;
        let mut handles = [0isize; BATCH];
        loop {
            let mut returned = 0u32;
            match unsafe { EvtNext(*results, &mut handles, u32::MAX, 0, &mut returned) } {
                Ok(()) => {}
                Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => {
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
            // Owned at once, so that every returned event is closed.
            let events: Vec<Owned<EVT_HANDLE>> = handles[..returned as usize]
                .iter()
                .map(|&handle| unsafe { Owned::new(EVT_HANDLE(handle)) })
                .collect();
            for event in &events {
                if taken == LIMIT_PER_LOG {
                    return Ok(true);
                }
                // A record whose system values cannot be read still counts:
                // older records must not take its place under the limit.
                taken += 1;
                match self.record(log, **event) {
                    Some(record) => {
                        self.next
                            .insert((log, record.record_id), Arc::clone(&record));
                        records.push(record);
                    }
                    None => self.unparsed += 1,
                }
            }
            if returned == 0 {
                return Ok(false);
            }
        }
    }

    /// The record `event` is: the kept copy when the last read had it, unless
    /// that copy has no description and this read formats such records again.
    fn record(&mut self, log: EventLog, event: EVT_HANDLE) -> Option<Arc<EventRecord>> {
        let system = self.system_values(event)?;
        if let Some(kept) = self.kept.get(&(log, system.record_id))
            && reusable(kept, &system, self.retry_unformatted)
        {
            return Some(Arc::clone(kept));
        }
        let message = self
            .publishers
            .message(&system.provider, event)
            .unwrap_or_default();
        let data = if message.is_empty() {
            self.data_values(event)
        } else {
            Vec::new()
        };
        Some(Arc::new(EventRecord {
            log,
            record_id: system.record_id,
            time: system.time,
            level: EventLevel::from_raw(system.level),
            source: shown_source(&system.provider, system.event_source.as_deref()),
            provider: system.provider,
            event_id: system.event_id,
            message,
            data,
            search_text: Default::default(),
        }))
    }

    fn system_values(&mut self, event: EVT_HANDLE) -> Option<System> {
        let values = render(self.system, event, &mut self.values).ok()?;
        if values.len() < SYSTEM_PATHS.len() {
            return None;
        }
        let provider = text(&values[0])?;
        Some(System {
            provider,
            event_source: text(&values[1]),
            event_id: number(&values[2]).map_or(0, |id| (id & 0xFFFF) as u32),
            level: number(&values[3]).map_or(4, |level| level.min(255) as u8),
            time: file_time(&values[4]).map(unix_ms)?,
            record_id: number(&values[5])?,
        })
    }

    /// The event's own values (`EventData` or `UserData`), as text.
    fn data_values(&mut self, event: EVT_HANDLE) -> Vec<String> {
        let Some(user) = self.user else {
            return Vec::new();
        };
        let Ok(values) = render(user, event, &mut self.values) else {
            return Vec::new();
        };
        values
            .iter()
            .filter_map(value_text)
            .filter(|value| !value.trim().is_empty())
            .take(DATA_VALUES)
            .collect()
    }
}

/// Renders `event`'s values for `context` into `buffer`, growing it as asked.
fn render(
    context: EVT_HANDLE,
    event: EVT_HANDLE,
    buffer: &mut Vec<u64>,
) -> windows::core::Result<&[EVT_VARIANT]> {
    let mut used = 0u32;
    let mut count = 0u32;
    let attempt = |buffer: &mut Vec<u64>, used: &mut u32, count: &mut u32| unsafe {
        EvtRender(
            Some(context),
            event,
            EvtRenderEventValues.0,
            u32::try_from(buffer.len() * 8).unwrap_or(u32::MAX),
            Some(buffer.as_mut_ptr().cast()),
            used,
            count,
        )
    };
    if let Err(error) = attempt(buffer, &mut used, &mut count) {
        if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() {
            return Err(error);
        }
        buffer.resize((used as usize).div_ceil(8).max(1), 0);
        attempt(buffer, &mut used, &mut count)?;
    }
    let count = (count as usize).min(buffer.len() * 8 / size_of::<EVT_VARIANT>());
    Ok(unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<EVT_VARIANT>(), count) })
}

/// The publishers whose descriptions one read formats, opened once each.
#[derive(Default)]
struct Publishers {
    /// By provider name; none for a provider whose metadata cannot be opened
    /// (no longer installed, or a source without message files).
    open: HashMap<String, Option<Owned<EVT_HANDLE>>>,
    text: Vec<u16>,
    formatted: usize,
}

impl Publishers {
    fn message(&mut self, provider: &str, event: EVT_HANDLE) -> Option<String> {
        let metadata = self
            .open
            .entry(provider.to_owned())
            .or_insert_with(|| {
                let name = wide(provider);
                // Locale 0: the thread's, the language Windows shows.
                unsafe {
                    EvtOpenPublisherMetadata(None, PCWSTR(name.as_ptr()), PCWSTR::null(), 0, 0)
                }
                .ok()
                .map(|handle| unsafe { Owned::new(handle) })
            })
            .as_deref()
            .copied()?;
        if self.text.is_empty() {
            self.text.resize(1024, 0);
        }
        for _ in 0..2 {
            let mut used = 0u32;
            let result = unsafe {
                EvtFormatMessage(
                    Some(metadata),
                    Some(event),
                    0,
                    None,
                    EvtFormatMessageEvent.0,
                    Some(self.text.as_mut_slice()),
                    &mut used,
                )
            };
            let filled = (used as usize).min(self.text.len());
            match result {
                Ok(()) => {
                    self.formatted += 1;
                    return Some(tidy_message(&String::from_utf16_lossy(
                        &self.text[..filled],
                    )));
                }
                Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {
                    self.text
                        .resize((used as usize).max(self.text.len() + 1), 0);
                }
                Err(error)
                    if filled > 0
                        && UNRESOLVED_INSERTS
                            .iter()
                            .any(|code| error.code() == code.to_hresult()) =>
                {
                    self.formatted += 1;
                    return Some(tidy_message(&String::from_utf16_lossy(
                        &self.text[..filled],
                    )));
                }
                Err(_) => return None,
            }
        }
        None
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
        })
}

/// A FILETIME (100 ns since 1601) in Unix milliseconds.
fn unix_ms(file_time: u64) -> i64 {
    i64::try_from(file_time / 10_000).unwrap_or(i64::MAX) - UNIX_EPOCH_FROM_1601_MS
}

fn kind(value: &EVT_VARIANT) -> i32 {
    // An array's type carries EVT_VARIANT_TYPE_ARRAY (0x80); none is read here.
    value.Type as i32
}

fn text(value: &EVT_VARIANT) -> Option<String> {
    if kind(value) != EvtVarTypeString.0 {
        return None;
    }
    let pointer = unsafe { value.Anonymous.StringVal };
    if pointer.is_null() {
        return None;
    }
    Some(String::from_utf16_lossy(unsafe { pointer.as_wide() }))
}

fn number(value: &EVT_VARIANT) -> Option<u64> {
    let v = &value.Anonymous;
    unsafe {
        Some(match kind(value) {
            t if t == EvtVarTypeByte.0 => u64::from(v.ByteVal),
            t if t == EvtVarTypeUInt16.0 => u64::from(v.UInt16Val),
            t if t == EvtVarTypeUInt32.0 || t == EvtVarTypeHexInt32.0 => u64::from(v.UInt32Val),
            t if t == EvtVarTypeUInt64.0 || t == EvtVarTypeHexInt64.0 => v.UInt64Val,
            _ => return None,
        })
    }
}

fn file_time(value: &EVT_VARIANT) -> Option<u64> {
    if kind(value) != EvtVarTypeFileTime.0 {
        return None;
    }
    Some(unsafe { value.Anonymous.FileTimeVal })
}

/// An event value as Event Viewer's "Details" lists it, for the common types.
fn value_text(value: &EVT_VARIANT) -> Option<String> {
    let v = &value.Anonymous;
    let t = kind(value);
    unsafe {
        Some(match t {
            t if t == EvtVarTypeString.0 => return text(value),
            t if t == EvtVarTypeAnsiString.0 => {
                let pointer = v.AnsiStringVal;
                if pointer.is_null() {
                    return None;
                }
                ansi_text(pointer.as_bytes())
            }
            t if t == EvtVarTypeBoolean.0 => v.BooleanVal.as_bool().to_string(),
            t if t == EvtVarTypeSByte.0 => v.SByteVal.to_string(),
            t if t == EvtVarTypeInt16.0 => v.Int16Val.to_string(),
            t if t == EvtVarTypeInt32.0 => v.Int32Val.to_string(),
            t if t == EvtVarTypeInt64.0 => v.Int64Val.to_string(),
            t if t == EvtVarTypeHexInt32.0 => format!("{:#x}", v.UInt32Val),
            t if t == EvtVarTypeHexInt64.0 => format!("{:#x}", v.UInt64Val),
            t if t == EvtVarTypeSizeT.0 => v.SizeTVal.to_string(),
            _ => return number(value).map(|n| n.to_string()),
        })
    }
}

/// Text in the system's ANSI code page, which is not UTF-8 in most locales.
fn ansi_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let length =
        unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    let mut wide = vec![0u16; usize::try_from(length).unwrap_or(0)];
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        )
    };
    wide.truncate(usize::try_from(written).unwrap_or(0));
    String::from_utf16_lossy(&wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ansi_values_read_in_the_ansi_code_page() {
        // ASCII is the same in every ANSI code page.
        assert_eq!(ansi_text(b"svchost.exe 0x1f"), "svchost.exe 0x1f");
        assert_eq!(ansi_text(b""), "");
    }

    #[test]
    fn file_times_read_as_unix_milliseconds() {
        // 2024-01-01T00:00:00Z.
        assert_eq!(unix_ms(133_485_408_000_000_000), 1_704_067_200_000);
        assert_eq!(unix_ms(116_444_736_000_000_000), 0);
    }

    /// A record of `log` numbered `record_id`, written at `time`.
    fn made_up(log: EventLog, record_id: u64, time: i64, message: &str) -> Arc<EventRecord> {
        Arc::new(EventRecord {
            log,
            record_id,
            time,
            level: EventLevel::Information,
            provider: "Contoso Updater".into(),
            source: "Contoso Updater".into(),
            event_id: 100,
            message: message.into(),
            data: Vec::new(),
            search_text: Default::default(),
        })
    }

    #[test]
    fn a_kept_record_stands_for_the_same_record_unless_its_description_is_retried() {
        let kept = made_up(EventLog::Application, 7, 1_000, "Update finished.");
        let system = || System {
            provider: kept.provider.clone(),
            event_source: None,
            event_id: kept.event_id,
            level: 4,
            time: kept.time,
            record_id: kept.record_id,
        };
        assert!(reusable(&kept, &system(), false));
        assert!(reusable(&kept, &system(), true));
        // The same number for another record, after the log was cleared.
        for other in [
            System {
                time: 2_000,
                ..system()
            },
            System {
                event_id: 101,
                ..system()
            },
            System {
                provider: "Fabrikam".into(),
                ..system()
            },
        ] {
            assert!(!reusable(&kept, &other, false));
        }
        let unformatted = made_up(EventLog::Application, 7, 1_000, "");
        assert!(reusable(&unformatted, &system(), false));
        assert!(!reusable(&unformatted, &system(), true));
    }

    #[test]
    fn records_without_a_description_are_retried_on_the_first_read_and_then_now_and_then() {
        let at = Instant::now();
        assert!(retry_due(None, at));
        assert!(!retry_due(Some(at), at));
        assert!(!retry_due(
            Some(at),
            at + RETRY_UNFORMATTED - Duration::from_secs(1)
        ));
        assert!(retry_due(Some(at), at + RETRY_UNFORMATTED));
    }

    #[test]
    fn a_log_that_cannot_be_read_is_listed_and_the_other_still_read() {
        let denied =
            || windows::core::Error::from_hresult(windows::Win32::Foundation::E_ACCESSDENIED);
        let mut list = EventList::default();
        read_logs(&mut list, |log, records| match log {
            EventLog::Application => Err(denied()),
            EventLog::System => {
                records.push(made_up(log, 2, 2_000, "Started."));
                records.push(made_up(log, 1, 1_000, "Started."));
                Ok(true)
            }
        });
        assert_eq!(list.unreadable, [EventLog::Application]);
        assert_eq!(list.truncated, [EventLog::System]);
        assert_eq!(list.records.len(), 2);

        // Both read: one list, the newest first across the logs.
        let mut list = EventList::default();
        read_logs(&mut list, |log, records| {
            let times: &[i64] = match log {
                EventLog::Application => &[3_000, 1_000],
                EventLog::System => &[4_000, 2_000],
            };
            for (id, &time) in times.iter().enumerate() {
                records.push(made_up(log, id as u64, time, "Started."));
            }
            Ok(false)
        });
        assert!(list.unreadable.is_empty() && list.truncated.is_empty());
        let order: Vec<(EventLog, i64)> = list.records.iter().map(|r| (r.log, r.time)).collect();
        assert_eq!(
            order,
            [
                (EventLog::System, 4_000),
                (EventLog::Application, 3_000),
                (EventLog::System, 2_000),
                (EventLog::Application, 1_000),
            ]
        );
    }

    /// `list`'s copy of `record`, by log and record number.
    fn earlier<'a>(list: &'a EventList, record: &EventRecord) -> Option<&'a Arc<EventRecord>> {
        list.records
            .iter()
            .find(|earlier| earlier.log == record.log && earlier.record_id == record.record_id)
    }

    /// Reads the real logs, as far as the account running the tests may: the
    /// logs' access lists let interactive users read them, not every account
    /// (`live_both_logs_are_readable`). A second read formats nothing it read
    /// the first time; once `RETRY_UNFORMATTED` has passed, a read formats
    /// again exactly the records without a description.
    #[test]
    fn logs_read_newest_first_and_later_reads_reuse_formatted_records() {
        let mut reader = EventReader::new();
        let since = now_ms() - 24 * 60 * 60 * 1000;
        let query = EventQuery { since: Some(since) };
        let first = reader.read(query);
        assert!(
            first
                .records
                .windows(2)
                .all(|pair| pair[0].time >= pair[1].time)
        );
        assert!(
            first
                .records
                .iter()
                .all(|record| record.time >= since - 1000)
        );
        let second = reader.read(query);
        for record in &second.records {
            if let Some(earlier) = earlier(&first, record) {
                assert!(Arc::ptr_eq(earlier, record), "{}", record.key());
            }
        }
        // Shortly after boot the clock may not reach that far back.
        let Some(due) = Instant::now().checked_sub(RETRY_UNFORMATTED) else {
            return;
        };
        reader.retried = Some(due);
        let third = reader.read(query);
        for record in &third.records {
            if let Some(earlier) = earlier(&second, record) {
                assert_eq!(
                    Arc::ptr_eq(earlier, record),
                    !earlier.message.is_empty(),
                    "{}",
                    record.key()
                );
            }
        }
    }

    /// Standard rights are enough for both logs in an interactive session.
    #[test]
    #[ignore = "needs a standard account's own desktop session; the live tests run it there"]
    fn live_both_logs_are_readable() {
        assert!(!crate::privilege::is_elevated());
        let since = now_ms() - 24 * 60 * 60 * 1000;
        let list = EventReader::new().read(EventQuery { since: Some(since) });
        assert!(
            list.unreadable.is_empty(),
            "{:?} unreadable: the logs let interactive logons read them, not network ones such as SSH",
            list.unreadable
        );
    }
}
