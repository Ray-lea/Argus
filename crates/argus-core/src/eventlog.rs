//! The Application and System event logs, read on demand for the event page.
//!
//! Standard users can read both logs; the Security log needs administrator
//! rights and is left out. A read (`EventReader::read`, Windows only) takes
//! each log's newest records written within a time window, newest first, up
//! to `LIMIT_PER_LOG` a log. Nothing here writes to or clears a log.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod read;
#[cfg(windows)]
pub use read::EventReader;

/// The newest records one read takes of each log. Formatting a description
/// loads its publisher's message resources, so a read is bounded rather than
/// taking logs of tens of thousands of records whole.
pub const LIMIT_PER_LOG: usize = 5000;

/// A log the event page reads.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum EventLog {
    #[default]
    Application,
    System,
}

impl EventLog {
    pub const ALL: [EventLog; 2] = [EventLog::Application, EventLog::System];

    /// The channel the log is read from.
    pub const fn channel(self) -> &'static str {
        match self {
            EventLog::Application => "Application",
            EventLog::System => "System",
        }
    }

    /// The name filters, text keys and test data know the log by.
    pub const fn as_str(self) -> &'static str {
        match self {
            EventLog::Application => "application",
            EventLog::System => "system",
        }
    }
}

/// How severe an event is, as Event Viewer names its levels.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum EventLevel {
    Critical,
    Error,
    Warning,
    #[default]
    Information,
    Verbose,
}

impl EventLevel {
    /// Every level, the most severe first.
    pub const ALL: [EventLevel; 5] = [
        EventLevel::Critical,
        EventLevel::Error,
        EventLevel::Warning,
        EventLevel::Information,
        EventLevel::Verbose,
    ];

    /// The level an event records (`Event/System/Level`). Classic event
    /// sources record information as 0 ("log always"), and Event Viewer
    /// shows it so.
    pub const fn from_raw(level: u8) -> Self {
        match level {
            1 => EventLevel::Critical,
            2 => EventLevel::Error,
            3 => EventLevel::Warning,
            0 | 4 => EventLevel::Information,
            _ => EventLevel::Verbose,
        }
    }

    /// The name filters, text keys and test data know the level by.
    pub const fn as_str(self) -> &'static str {
        match self {
            EventLevel::Critical => "critical",
            EventLevel::Error => "error",
            EventLevel::Warning => "warning",
            EventLevel::Information => "information",
            EventLevel::Verbose => "verbose",
        }
    }
}

/// One record of a log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EventRecord {
    pub log: EventLog,
    /// The record's number in its log; with `log` it names the record.
    pub record_id: u64,
    /// When the event was written, in Unix milliseconds.
    pub time: i64,
    pub level: EventLevel,
    /// The provider as recorded, such as `Microsoft-Windows-Kernel-Power`.
    pub provider: String,
    /// The source as Event Viewer shows it (`shown_source`).
    pub source: String,
    pub event_id: u32,
    /// The description, with `\n` line breaks; empty when the publisher's
    /// message could not be read (`data` then holds the event's values).
    pub message: String,
    /// The event's own values, kept only when there is no description.
    pub data: Vec<String>,
    /// The text a search looks in, folded once by the first search
    /// (`argus_view_logic::events`) and kept with the record across reads.
    #[serde(skip)]
    pub search_text: SearchText,
}

/// Text derived from a record once and kept with it; a record does not change
/// once read. It is no part of what the record is: any two compare equal,
/// and it is never serialized.
#[derive(Clone, Debug, Default)]
pub struct SearchText(std::sync::OnceLock<String>);

impl SearchText {
    /// The text, made by `make` the first time it is asked for.
    pub fn get_or_init(&self, make: impl FnOnce() -> String) -> &str {
        self.0.get_or_init(make)
    }
}

impl PartialEq for SearchText {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for SearchText {}

impl EventRecord {
    /// What names the record among both logs' records. A cleared log numbers
    /// its records from the start again, so the time is part of the name.
    pub fn key(&self) -> String {
        format!("{}|{}|{}", self.log.as_str(), self.record_id, self.time)
    }

    /// The first line of the description that has text, as a list shows it;
    /// without a description, the event's values on one line.
    pub fn summary(&self) -> String {
        match self
            .message
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
        {
            Some(line) => line.to_owned(),
            None => self.data.join("; "),
        }
    }

    /// Whether the event tells of a program that crashed or stopped
    /// responding, or of Windows that stopped unexpectedly (a stop error, a
    /// lost power, an unexpected shutdown).
    pub fn is_crash(&self) -> bool {
        CRASH_EVENTS.iter().any(|(provider, id)| {
            self.event_id == *id && self.provider.eq_ignore_ascii_case(provider)
        })
    }
}

/// The providers and event IDs `EventRecord::is_crash` looks for.
const CRASH_EVENTS: [(&str, u32); 7] = [
    // A program crashed, stopped responding, or a .NET program ended on an
    // unhandled exception.
    ("Application Error", 1000),
    ("Application Hang", 1002),
    (".NET Runtime", 1026),
    // Windows Error Reporting collected a report about a crash or a hang.
    ("Windows Error Reporting", 1001),
    // A stop error ("BugCheck" in Event Viewer), with its stop code.
    ("Microsoft-Windows-WER-SystemErrorReporting", 1001),
    // Windows started again without shutting down cleanly.
    ("Microsoft-Windows-Kernel-Power", 41),
    ("EventLog", 6008),
];

/// The source Event Viewer shows for a provider: the classic source name it
/// gives, or the provider's name without Windows' own `Microsoft-Windows-`.
pub fn shown_source(provider: &str, event_source: Option<&str>) -> String {
    match event_source.map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => name.to_owned(),
        None => provider
            .strip_prefix("Microsoft-Windows-")
            .filter(|rest| !rest.is_empty())
            .unwrap_or(provider)
            .to_owned(),
    }
}

/// A formatted description as the page shows it: `\n` line breaks, without
/// the terminating NUL or trailing blank lines.
#[cfg(any(windows, test))]
pub(crate) fn tidy_message(text: &str) -> String {
    let text = text.split('\0').next().unwrap_or("");
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .trim_end()
        .to_owned()
}

/// What a read takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EventQuery {
    /// Only records written since this Unix millisecond time; all with none.
    pub since: Option<i64>,
}

/// The XPath query for the records written since `since`, at `now` (Unix ms).
#[cfg(any(windows, test))]
pub(crate) fn xpath(since: Option<i64>, now: i64) -> String {
    match since {
        Some(since) => format!(
            "*[System[TimeCreated[timediff(@SystemTime) <= {}]]]",
            now.saturating_sub(since).max(0)
        ),
        None => "*".to_owned(),
    }
}

/// What a read gives.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EventList {
    /// Both logs' records, the newest first.
    pub records: Vec<Arc<EventRecord>>,
    /// The logs that hold more records in the window than the read took.
    pub truncated: Vec<EventLog>,
    /// The logs that could not be read.
    pub unreadable: Vec<EventLog>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(provider: &str, event_id: u32) -> EventRecord {
        EventRecord {
            provider: provider.into(),
            event_id,
            ..EventRecord::default()
        }
    }

    #[test]
    fn levels_read_as_event_viewer_shows_them() {
        assert_eq!(EventLevel::from_raw(1), EventLevel::Critical);
        assert_eq!(EventLevel::from_raw(2), EventLevel::Error);
        assert_eq!(EventLevel::from_raw(3), EventLevel::Warning);
        assert_eq!(EventLevel::from_raw(4), EventLevel::Information);
        // Classic sources record information as "log always".
        assert_eq!(EventLevel::from_raw(0), EventLevel::Information);
        assert_eq!(EventLevel::from_raw(5), EventLevel::Verbose);
        assert_eq!(EventLevel::from_raw(17), EventLevel::Verbose);
        // The most severe sorts first.
        assert!(EventLevel::Critical < EventLevel::Error);
        assert!(EventLevel::Warning < EventLevel::Information);
    }

    #[test]
    fn a_source_is_the_classic_name_or_the_provider_without_the_windows_prefix() {
        assert_eq!(
            shown_source(
                "Microsoft-Windows-WER-SystemErrorReporting",
                Some("BugCheck")
            ),
            "BugCheck"
        );
        assert_eq!(
            shown_source("Microsoft-Windows-Kernel-Power", None),
            "Kernel-Power"
        );
        assert_eq!(
            shown_source("Microsoft-Windows-Kernel-Power", Some(" ")),
            "Kernel-Power"
        );
        assert_eq!(
            shown_source("Application Error", Some("Application Error")),
            "Application Error"
        );
        assert_eq!(shown_source("Contoso Updater", None), "Contoso Updater");
        assert_eq!(
            shown_source("Microsoft-Windows-", None),
            "Microsoft-Windows-"
        );
    }

    #[test]
    fn crashes_and_stop_errors_are_told_by_provider_and_id() {
        for (provider, id) in [
            ("Application Error", 1000),
            ("application error", 1000),
            ("Application Hang", 1002),
            (".NET Runtime", 1026),
            ("Windows Error Reporting", 1001),
            ("Microsoft-Windows-WER-SystemErrorReporting", 1001),
            ("Microsoft-Windows-Kernel-Power", 41),
            ("EventLog", 6008),
        ] {
            assert!(record(provider, id).is_crash(), "{provider} {id}");
        }
        for (provider, id) in [
            ("Application Error", 1001),
            ("Microsoft-Windows-Kernel-Power", 42),
            ("Service Control Manager", 7031),
            ("EventLog", 6005),
        ] {
            assert!(!record(provider, id).is_crash(), "{provider} {id}");
        }
    }

    #[test]
    fn the_summary_is_the_first_line_with_text_or_the_values() {
        let mut event = record("Contoso", 1);
        event.message =
            "\n  Faulting application name: contoso.exe  \nException code: 0xc0000005".into();
        assert_eq!(event.summary(), "Faulting application name: contoso.exe");
        event.message.clear();
        event.data = vec!["contoso.exe".into(), "1.2.0.0".into()];
        assert_eq!(event.summary(), "contoso.exe; 1.2.0.0");
        event.data.clear();
        assert_eq!(event.summary(), "");
    }

    #[test]
    fn descriptions_keep_their_lines_without_the_terminator() {
        assert_eq!(tidy_message("One\r\nTwo\r\n\r\n\0garbage"), "One\nTwo");
        assert_eq!(tidy_message("Old\rMac"), "Old\nMac");
        assert_eq!(tidy_message(""), "");
    }

    #[test]
    fn a_window_queries_by_age_and_none_takes_everything() {
        assert_eq!(xpath(None, 1_000), "*");
        assert_eq!(
            xpath(Some(400), 1_000),
            "*[System[TimeCreated[timediff(@SystemTime) <= 600]]]"
        );
        // A window that starts later than now takes what was written now.
        assert_eq!(
            xpath(Some(2_000), 1_000),
            "*[System[TimeCreated[timediff(@SystemTime) <= 0]]]"
        );
    }

    #[test]
    fn records_are_named_by_log_and_number_and_read_back_whole() {
        let event = EventRecord {
            log: EventLog::System,
            record_id: 42,
            time: 1_700_000_000_000,
            level: EventLevel::Critical,
            provider: "Microsoft-Windows-Kernel-Power".into(),
            source: "Kernel-Power".into(),
            event_id: 41,
            message: "The system has rebooted without cleanly shutting down first.".into(),
            data: Vec::new(),
            search_text: SearchText::default(),
        };
        assert_eq!(event.key(), "system|42|1700000000000");
        // Another record under the same number, after the log was cleared.
        let again = EventRecord {
            time: event.time + 1,
            ..event.clone()
        };
        assert_ne!(again.key(), event.key());
        let list = EventList {
            records: vec![Arc::new(event)],
            truncated: vec![EventLog::Application],
            unreadable: Vec::new(),
        };
        let value = serde_json::to_value(&list).unwrap();
        assert_eq!(value["records"][0]["level"], "critical");
        assert_eq!(value["records"][0]["log"], "system");
        assert_eq!(value["truncated"][0], "application");
        let back: EventList = serde_json::from_value(value).unwrap();
        assert_eq!(back, list);
        // What test data leaves out reads as the defaults.
        let sparse: EventRecord =
            serde_json::from_value(serde_json::json!({"eventId": 7})).unwrap();
        assert_eq!(sparse.event_id, 7);
        assert_eq!(sparse.level, EventLevel::Information);
        assert_eq!(sparse.log, EventLog::Application);
    }
}
