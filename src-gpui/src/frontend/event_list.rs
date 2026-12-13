//! The event page: the Application and System logs read on demand, how far
//! back, the visibility toggle in its page bar and the summary under its list.
//!
//! The rows are built like the other lists' (`lists::list_rows`). A read
//! can take seconds on a cold cache: the page reads again only while
//! shown, and every `POLL` at most.
mod panel;

use super::lists::EventRead;
use super::theme::label;
use super::*;
use crate::app_command::{AppCommand, RequestMeta};
use argus_core::eventlog::{EventLevel, EventList, EventLog, EventQuery, LIMIT_PER_LOG};

/// How far back the page reads (`EventSpan`).
pub(in crate::frontend) const SPAN: &str = "events.span";
/// The page bar's eye hides every level except errors and warnings.
pub(in crate::frontend) const ERRORS_WARNINGS: &str = "events.errorsAndWarnings";
/// The independent crash filter in the level menu.
pub(in crate::frontend) const CRASHES: &str = "events.crashes";
/// How often the shown page reads the logs again.
pub(in crate::frontend) const POLL: Duration = Duration::from_secs(15);

impl Desktop {
    /// How far back the page reads, as chosen.
    pub(in crate::frontend) fn event_span(&self) -> EventSpan {
        EventSpan::saved(&self.prefs.get::<String>(SPAN, String::new()))
    }

    /// Whether the page lists only crashes and stop errors.
    pub(in crate::frontend) fn event_crashes(&self) -> bool {
        self.prefs.get::<bool>(CRASHES, false)
    }

    /// Reads the logs as far back as chosen, unless a read is under way: its
    /// answer reads again if the choice changed meanwhile (`events_read`).
    pub(in crate::frontend) fn read_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awaits(&Answer::Events) {
            return;
        }
        let span = self.event_span();
        self.net_lists.events_asked = span;
        // The next refresh is a whole interval after this read, whether the
        // page asked for it on entering, at start or for another span.
        self.last_poll = Instant::now();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        self.request(
            AppCommand::ListEvents {
                query: EventQuery {
                    since: span.since(now),
                },
            },
            Some(Answer::Events),
            RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Keeps a read of the logs; returns whether the list changed.
    pub(in crate::frontend) fn set_events(&mut self, list: EventList) -> bool {
        let span = self.net_lists.events_asked;
        if self.net_lists.events.as_ref().is_some_and(|kept| {
            kept.span == span
                && kept.truncated == list.truncated
                && kept.unreadable == list.unreadable
                && kept.records.len() == list.records.len()
                && kept
                    .records
                    .iter()
                    .zip(&list.records)
                    .all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
        }) {
            return false;
        }
        // Do not scan the logs again on each frame of the panel transition.
        let (mut errors, mut warnings) = (0, 0);
        for record in &list.records {
            match record.level {
                EventLevel::Critical | EventLevel::Error => errors += 1,
                EventLevel::Warning => warnings += 1,
                EventLevel::Information | EventLevel::Verbose => {}
            }
        }
        self.net_lists.events = Some(EventRead {
            errors,
            warnings,
            levels: Default::default(),
            records: Arc::new(list.records),
            truncated: list.truncated,
            unreadable: list.unreadable,
            span,
        });
        true
    }

    /// Takes a read of the logs: shows it, and reads again at once when
    /// another span was chosen while it ran.
    pub(in crate::frontend) fn events_read(
        &mut self,
        list: EventList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A late reply must not rebuild another page or show rows for the
        // old span under the newly selected one.
        if self.nav.page != Page::Events {
            return;
        }
        if self.net_lists.events_asked != self.event_span() {
            self.read_events(window, cx);
        } else if self.set_events(list) {
            self.rebuild_rows(false, cx);
            cx.notify();
        }
    }

    pub(in crate::frontend) fn event_level_color(&self, level: EventLevel) -> Hsla {
        let p = self.nav.palette;
        match level {
            EventLevel::Critical | EventLevel::Error => p.danger,
            EventLevel::Warning => p.io,
            EventLevel::Information => p.cpu,
            EventLevel::Verbose => p.faint,
        }
    }

    /// The page's summary under its list, and the note beside it: logs the
    /// read could not open or took only part of, else what the page reads.
    pub(in crate::frontend) fn event_footer(&self) -> (String, String) {
        let Some(read) = self.net_lists.events.as_ref() else {
            return (label("events.loading"), label("events.note"));
        };
        let figure = |value: usize| theme::count(value as f64);
        let visible = self.process.rows.len();
        let summary = if visible < read.records.len() {
            tr!(
                "events.filteredSummary",
                errors = figure(read.errors),
                warnings = figure(read.warnings),
                visible = figure(visible),
                total = figure(read.records.len())
            )
        } else {
            tr!(
                "events.summary",
                errors = figure(read.errors),
                warnings = figure(read.warnings),
                total = figure(read.records.len())
            )
        };
        // One log by its name, or both.
        let logs = |logs: &[EventLog]| match logs {
            [log] => label(&format!("events.logName.{}", log.as_str())),
            _ => label("events.bothLogs"),
        };
        // A log that could not be read does not hide that the other one was
        // read only in part: the list then lacks records either way.
        let notes: Vec<String> = [
            (!read.unreadable.is_empty())
                .then(|| tr!("events.unreadable", logs = logs(&read.unreadable))),
            (!read.truncated.is_empty()).then(|| {
                tr!(
                    "events.truncated",
                    logs = logs(&read.truncated),
                    limit = theme::count(LIMIT_PER_LOG as f64)
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let note = if notes.is_empty() {
            label("events.note")
        } else {
            notes.join(" · ")
        };
        (summary, note)
    }

    /// Time range and the same visibility control as on the connections page.
    pub(in crate::frontend) fn event_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let span = self.event_span();
        let spans = EventSpan::ALL
            .iter()
            .map(|&choice| {
                (
                    label(&format!("events.span.{}", choice.as_str())),
                    None,
                    FrontendAction::Preference(SPAN.into(), json!(choice.as_str())),
                    choice == span,
                )
            })
            .collect();
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(self.segments("event-span", spans, cx))
            .child(self.visibility_controls(cx))
            .into_any_element()
    }

    /// Chooses how far back the page reads, and reads that far.
    pub(in crate::frontend) fn set_event_span(
        &mut self,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let span = EventSpan::saved(value.as_str().unwrap_or_default());
        if span == self.event_span() {
            return;
        }
        self.prefs.set(SPAN, span.as_str());
        self.net_lists.events = None;
        self.rebuild_rows(false, cx);
        self.read_events(window, cx);
        cx.notify();
    }
}
