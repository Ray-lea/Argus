//! Which event log records the event page shows (the level and log filters in
//! the list's headers, the crash and visibility toggles and the search), and how a record's
//! description reads in a tooltip and when copied.

use argus_core::eventlog::{EventLevel, EventLog, EventRecord};

use crate::search_fold::fold;

/// What narrows the event page's list. The time window is the read's own
/// (`EventQuery::since`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventFilter<'a> {
    pub level: Option<EventLevel>,
    pub log: Option<EventLog>,
    /// Only records of a crash or a stop error (`EventRecord::is_crash`).
    pub crashes: bool,
    /// Only the two named levels; critical is a separate level in the list.
    pub errors_and_warnings: bool,
    /// Folded alternatives from `search_fold::Query::terms`; empty for none.
    pub terms: &'a [String],
}

impl EventFilter<'_> {
    /// Whether the page lists `record`. A search finds a source or provider,
    /// a description or one of the event's values, or, given a number, the
    /// event ID.
    pub fn shows(&self, record: &EventRecord) -> bool {
        if self.level.is_some_and(|level| record.level != level)
            || self.log.is_some_and(|log| record.log != log)
            || (self.errors_and_warnings
                && !matches!(record.level, EventLevel::Error | EventLevel::Warning))
            || (self.crashes && !record.is_crash())
        {
            return false;
        }
        self.terms.is_empty()
            || self.terms.iter().any(|term| {
                term.parse::<u32>().is_ok_and(|id| record.event_id == id)
                    || record
                        .search_text
                        .get_or_init(|| search_text(record))
                        .contains(term)
            })
    }
}

/// What a search looks in, folded: the source, the provider, the description
/// and the event's values, one to a line. Folding the descriptions of
/// thousands of records again on every key typed took longer than a frame.
fn search_text(record: &EventRecord) -> String {
    let parts = [&record.source, &record.provider, &record.message]
        .into_iter()
        .chain(&record.data);
    let mut text = String::new();
    for part in parts {
        text.push_str(part);
        // A query is one line, so it never runs from one part into the next.
        text.push('\n');
    }
    fold(&text)
}

/// The lines a tooltip shows of a description at most.
const PREVIEW_LINES: usize = 12;
/// The characters a tooltip shows of a description at most.
const PREVIEW_CHARS: usize = 1200;

/// A record's description in full, or its values one to a line without one.
pub fn full_text(record: &EventRecord) -> String {
    if record.message.trim().is_empty() {
        record.data.join("\n")
    } else {
        record.message.clone()
    }
}

/// A record's description as a tooltip shows it: its first lines, an
/// ellipsis where it is cut short. None when the list's single line already
/// shows all of it.
pub fn preview(record: &EventRecord) -> Option<String> {
    let values;
    let text = if record.message.trim().is_empty() {
        values = record.data.join("\n");
        values.trim()
    } else {
        record.message.trim()
    };
    // Bound even a single long line before falling back to the cell's tooltip.
    let mut lines = 1;
    for (index, (byte, ch)) in text.char_indices().enumerate() {
        if index == PREVIEW_CHARS || (ch == '\n' && lines == PREVIEW_LINES) {
            return Some(format!("{}…", text[..byte].trim_end()));
        }
        if ch == '\n' {
            lines += 1;
        }
    }
    (lines > 1).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(log: EventLog, level: EventLevel, provider: &str, id: u32) -> EventRecord {
        EventRecord {
            log,
            level,
            time: 1_000,
            provider: provider.into(),
            source: argus_core::eventlog::shown_source(provider, None),
            event_id: id,
            ..EventRecord::default()
        }
    }

    #[test]
    fn the_eye_keeps_only_errors_and_warnings_without_overriding_the_level_filter() {
        let all = EventFilter::default();
        let eye = EventFilter {
            errors_and_warnings: true,
            ..all
        };
        let warnings = EventFilter {
            level: Some(EventLevel::Warning),
            ..eye
        };
        for level in EventLevel::ALL {
            let event = record(EventLog::System, level, "Contoso", 10);
            assert!(all.shows(&event));
            assert_eq!(
                eye.shows(&event),
                matches!(level, EventLevel::Error | EventLevel::Warning)
            );
            assert_eq!(warnings.shows(&event), level == EventLevel::Warning);
        }
    }

    #[test]
    fn the_filters_narrow_together() {
        let power = record(
            EventLog::System,
            EventLevel::Critical,
            "Microsoft-Windows-Kernel-Power",
            41,
        );
        let service = record(
            EventLog::System,
            EventLevel::Error,
            "Service Control Manager",
            7031,
        );
        let crash = record(
            EventLog::Application,
            EventLevel::Error,
            "Application Error",
            1000,
        );
        let all = EventFilter::default();
        for event in [&power, &service, &crash] {
            assert!(all.shows(event));
        }
        let errors = EventFilter {
            level: Some(EventLevel::Error),
            ..all
        };
        assert!(!errors.shows(&power));
        assert!(errors.shows(&service));
        assert!(errors.shows(&crash));
        let system_errors = EventFilter {
            log: Some(EventLog::System),
            ..errors
        };
        assert!(system_errors.shows(&service));
        assert!(!system_errors.shows(&crash));
        let crashes = EventFilter {
            crashes: true,
            ..all
        };
        assert!(crashes.shows(&power));
        assert!(!crashes.shows(&service));
        assert!(crashes.shows(&crash));
    }

    #[test]
    fn a_search_finds_sources_descriptions_values_and_event_ids() {
        let mut event = record(
            EventLog::Application,
            EventLevel::Error,
            "Application Error",
            1000,
        );
        event.message = "Faulting application name: Contoso.exe".into();
        let found = |event: &EventRecord, query: &str| {
            let query = crate::search_fold::Query::parse(query);
            EventFilter {
                terms: query.terms(),
                ..EventFilter::default()
            }
            .shows(event)
        };
        assert!(found(&event, "application error"));
        assert!(found(&event, "CONTOSO"));
        assert!(found(&event, "1000"));
        assert!(found(&event, "fabrikam | 1000"));
        assert!(found(&event, "  |  "));
        assert!(!found(&event, "fabrikam | 100"));
        // A number finds an event ID whole, not a part of one.
        assert!(!found(&event, "100"));
        assert!(!found(&event, "fabrikam"));
        // Searched again, from the text the first search folded.
        assert!(found(&event, "contoso.EXE"));
        // A query does not run from the provider on into the description.
        assert!(!found(&event, "errorfaulting"));
        // Without a description, the event's own values.
        let values = EventRecord {
            message: String::new(),
            data: vec!["fabrikam.dll".into()],
            ..record(
                EventLog::Application,
                EventLevel::Error,
                "Application Error",
                1000,
            )
        };
        assert!(found(&values, "Fabrikam"));
        // The provider as recorded, beside the source as shown.
        let power = record(
            EventLog::System,
            EventLevel::Critical,
            "Microsoft-Windows-Kernel-Power",
            41,
        );
        assert!(found(&power, "microsoft-windows-kernel"));
    }

    #[test]
    fn a_preview_shows_what_the_line_leaves_out_and_cuts_long_text() {
        let mut event = record(EventLog::Application, EventLevel::Error, "Contoso", 1);
        // Nothing to show, or nothing beyond the list's line.
        assert_eq!(preview(&event), None);
        event.message = "One line only.".into();
        assert_eq!(preview(&event), None);
        event.message =
            "Faulting application name: Contoso.exe\nFaulting module: fabrikam.dll".into();
        assert_eq!(preview(&event).as_deref(), Some(event.message.as_str()));
        // Long text: its first lines, then an ellipsis.
        event.message = (1..=40)
            .map(|n| format!("Line {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let shown = preview(&event).unwrap();
        assert_eq!(shown.lines().count(), PREVIEW_LINES);
        assert!(shown.starts_with("Line 1\n"));
        assert!(shown.ends_with("Line 12…"));
        event.message = "x".repeat(PREVIEW_CHARS * 2);
        let shown = preview(&event).unwrap();
        assert_eq!(shown.chars().count(), PREVIEW_CHARS + 1);
        // Without a description, the event's values one to a line.
        event.message.clear();
        event.data = vec!["Contoso.exe".into(), "fabrikam.dll".into()];
        assert_eq!(full_text(&event), "Contoso.exe\nfabrikam.dll");
        assert_eq!(
            preview(&event).as_deref(),
            Some("Contoso.exe\nfabrikam.dll")
        );
    }
}
