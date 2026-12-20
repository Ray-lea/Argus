//! One cold start per owning process. Sampling and graphics run concurrently,
//! so the last step is determined by its timestamp, not its column number.
use argus_service::taskmgr::ready::{Entry, Progress};
use std::fmt::Write;
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Instant;

static TIMELINE: OnceLock<Timeline> = OnceLock::new();

#[derive(Clone, Copy)]
pub(crate) enum Step {
    LogReady,
    PresentationProbe,
    DeviceReady,
    WindowCreated,
    CollectorBuilt,
    NetworkReady,
    FirstSnapshotSent,
    FirstSnapshotAccepted,
    ReadySet,
    CommitReceived,
    Shown,
    Done,
}

const NAMES: [&str; Step::Done as usize + 1] = [
    "log_ready",
    "presentation_probe",
    "device_ready",
    "window_created",
    "collector_built",
    "network_ready",
    "first_snapshot_sent",
    "first_snapshot_accepted",
    "ready_set",
    "commit_received",
    "shown",
    "done",
];

struct Timeline {
    started: Instant,
    entry: Entry,
    times: [AtomicU64; NAMES.len()],
    presentation: OnceLock<bool>,
    written: AtomicBool,
}

pub(crate) fn label(entry: Option<Entry>) -> &'static str {
    match entry {
        Some(Entry::Show) => "show",
        Some(Entry::Probe) => "probe",
        Some(Entry::Invalid) => "invalid",
        None => "none",
    }
}

impl Timeline {
    fn new(started: Instant, entry: Entry) -> Self {
        Self {
            started,
            entry,
            times: [const { AtomicU64::new(0) }; NAMES.len()],
            presentation: OnceLock::new(),
            written: AtomicBool::new(false),
        }
    }

    fn mark(&self, step: Step) {
        let slot = &self.times[step as usize];
        if slot.load(Ordering::Relaxed) == 0 {
            // Preserve ordering even when several events share a millisecond.
            let at = self.started.elapsed().as_nanos() as u64 + 1;
            let _ = slot.compare_exchange(0, at, Ordering::Release, Ordering::Relaxed);
        }
    }

    fn line(&self, incomplete: bool) -> Option<String> {
        if self.written.swap(true, Ordering::AcqRel) {
            return None;
        }
        let mut line = format!(
            "startup timeline: entry={}; unit=ms",
            label(Some(self.entry))
        );
        let mut last = (0, "none");
        for (name, time) in NAMES.iter().zip(&self.times) {
            let at = time.load(Ordering::Acquire);
            if at == 0 {
                let _ = write!(line, "; {name}=-");
            } else {
                let _ = write!(line, "; {name}={}", (at - 1) / 1_000_000);
                if at >= last.0 {
                    last = (at, name);
                }
            }
        }
        let result = match self.presentation.get() {
            Some(true) => "accepted",
            Some(false) => "rejected",
            None => "-",
        };
        let _ = write!(line, "; presentation_result={result}");
        if incomplete {
            let _ = write!(line, "; last={}", last.1);
        }
        Some(line)
    }
}

/// Covers an early return before the watchdog or event loop was installed.
pub(crate) struct Startup;

impl Drop for Startup {
    fn drop(&mut self) {
        finish(true);
    }
}

pub(crate) fn start(started: Instant, entry: Option<Entry>) -> Startup {
    if let Some(entry) = entry {
        use gpui_windows::ui_activity::{Milestone, observe_startup};
        let timeline = TIMELINE.get_or_init(|| Timeline::new(started, entry));
        timeline.mark(Step::LogReady);
        observe_startup(|milestone| {
            mark(match milestone {
                Milestone::DeviceReady => Step::DeviceReady,
                Milestone::WindowCreated => Step::WindowCreated,
            });
        });
    }
    Startup
}

pub(crate) fn mark(step: Step) {
    if let Some(timeline) = TIMELINE.get() {
        timeline.mark(step);
    }
}

pub(crate) fn handshake(progress: Progress) {
    mark(match progress {
        Progress::Ready => Step::ReadySet,
        Progress::Commit => Step::CommitReceived,
    });
}

pub(crate) fn presentation(accepted: bool) {
    if let Some(timeline) = TIMELINE.get() {
        let _ = timeline.presentation.set(accepted);
        timeline.mark(Step::PresentationProbe);
    }
}

pub(crate) fn finish(incomplete: bool) {
    if let Some(timeline) = TIMELINE.get() {
        if !incomplete {
            timeline.mark(Step::Done);
        }
        if let Some(line) = timeline.line(incomplete) {
            log::info!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Instant, NAMES, Ordering, Step, Timeline};

    #[test]
    fn invalid_entry_is_distinct_from_an_ordinary_launch() {
        assert_eq!(super::label(None), "none");
        let timeline = Timeline::new(Instant::now(), Entry::Invalid);
        assert!(timeline.line(true).unwrap().contains("entry=invalid;"));
    }

    #[test]
    fn one_line_has_all_columns_and_preserves_zero_and_absent_steps() {
        let t = Timeline::new(Instant::now(), Entry::Probe);
        t.times[Step::LogReady as usize].store(1, Ordering::Relaxed);
        t.presentation.set(true).unwrap();
        t.mark(Step::PresentationProbe);
        t.mark(Step::Done);
        let line = t.line(false).unwrap();
        assert_eq!(line.lines().count(), 1);
        for name in NAMES {
            let value = line
                .split_once(&format!("; {name}="))
                .unwrap()
                .1
                .split(';')
                .next()
                .unwrap();
            assert!(value == "-" || value.parse::<u64>().is_ok());
        }
        assert!(line.contains("entry=probe;"));
        assert!(line.contains("log_ready=0;"));
        assert!(line.contains("shown=-;"));
        assert!(line.contains("presentation_result=accepted"));
        assert!(!line.contains("last="));
        assert!(t.line(true).is_none());
    }

    #[test]
    fn timeout_uses_the_last_completed_step_across_threads() {
        let t = Timeline::new(Instant::now(), Entry::Show);
        t.times[Step::CollectorBuilt as usize].store(2, Ordering::Relaxed);
        t.times[Step::DeviceReady as usize].store(3, Ordering::Relaxed);
        t.mark(Step::CollectorBuilt);
        let line = t.line(true).unwrap();
        assert!(line.contains("entry=show;"));
        assert!(line.contains("done=-;"));
        assert!(line.ends_with("last=device_ready"));
        assert!(t.line(false).is_none());
    }
}
