//! Measure an active dispatch, never the time between messages. The UI
//! publishes a timestamp and a nested stage. Only the observer reads counters.
mod counters;

use counters::Counters;
use gpui_windows::ui_activity::{self, Stage};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use windows::Win32::System::{
    Threading::GetCurrentThreadId, WindowsProgramming::QueryUnbiasedInterruptTime,
};

const THRESHOLD_MS: u64 = 2_000;
static WORK: Activity = Activity::new(THRESHOLD_MS);
static CHECKING: AtomicBool = AtomicBool::new(false);

pub(crate) fn install() {
    ui_activity::observe_stages(|stage| WORK.transition(stage));
    let ui = unsafe { GetCurrentThreadId() };
    let result = std::thread::Builder::new()
        .name("argus-ui-stall".into())
        .spawn(move || {
            argus_core::privilege::lower_current_thread_priority();
            let mut monitor = Monitor::new(ui);
            loop {
                std::thread::sleep(Duration::from_secs(1));
                monitor.check(&WORK, |line| log::warn!("{line}"));
            }
        });
    if let Err(error) = result {
        argus_core::diagnostics::warn("UI stall monitor", argus_core::diagnostics::io(&error));
    }
}

// Authentication runs on a blocking worker. Annotate concurrent stalls,
// but never charge a worker's wait to an idle UI thread.
pub(crate) fn checking<T>(check: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CHECKING.store(false, Ordering::Relaxed);
        }
    }
    CHECKING.store(true, Ordering::Relaxed);
    let _reset = Reset;
    check()
}

fn now() -> u64 {
    // 100 ns ticks of awake time. Keep zero for the idle sentinel.
    let mut ticks = 0;
    let _ = unsafe { QueryUnbiasedInterruptTime(&mut ticks) };
    (ticks / 10_000).max(1)
}

// The low byte holds Stage. A zero timestamp means the thread is idle.
#[derive(Clone, Copy, Default)]
struct Work(u64);

impl Work {
    fn new(start: u64, stage: Stage) -> Self {
        Self((start << 8) | stage as u64)
    }

    fn start(self) -> u64 {
        self.0 >> 8
    }

    fn dispatch(self) -> bool {
        self.0 as u8 == Stage::Dispatch as u8
    }

    fn waiting_for_messages(self, state: u32, reason: u32) -> bool {
        // Synchronous shell calls can have the same wait reason.
        const WAITING: u32 = 5;
        const WR_USER_REQUEST: u32 = 13;
        self.dispatch() && state == WAITING && reason == WR_USER_REQUEST
    }

    fn stage(self) -> &'static str {
        match self.0 as u8 {
            n if n == Stage::Frame as u8 => "frame",
            n if n == Stage::Present as u8 => "present",
            n if n == Stage::Commit as u8 => "commit",
            n if n == Stage::Device as u8 => "device",
            n if n == Stage::Recovery as u8 => "recovery",
            n if n == Stage::Ready as u8 => "ready",
            n if n == Stage::TrayRect as u8 => "tray_rect",
            n if n == Stage::WindowRelaunch as u8 => "window_relaunch",
            _ => "dispatch",
        }
    }
}

struct Activity {
    threshold: u64,
    current: AtomicU64,
    finished: AtomicU64,
    duration: AtomicU64,
}

impl Activity {
    const fn new(threshold: u64) -> Self {
        Self {
            threshold,
            current: AtomicU64::new(0),
            finished: AtomicU64::new(0),
            duration: AtomicU64::new(0),
        }
    }

    fn transition(&self, stage: Stage) {
        let previous = Work(self.current.load(Ordering::Relaxed));
        if stage == Stage::Idle {
            let elapsed = now().saturating_sub(previous.start());
            if previous.0 != 0 && elapsed >= self.threshold {
                // Preserve the exact duration even when the UI recovered
                // between two checks. Only slow work touches these slots.
                self.duration.store(elapsed, Ordering::Relaxed);
                self.finished.store(previous.0, Ordering::Release);
            }
            self.current.store(0, Ordering::Release);
        } else {
            let start = if previous.0 == 0 {
                now()
            } else {
                previous.start()
            };
            self.current
                .store(Work::new(start, stage).0, Ordering::Release);
        }
    }

    fn restart_dispatch(&self, observed: Work) {
        // The UI may have moved on while the observer queried the system.
        let _ = self.current.compare_exchange(
            observed.0,
            Work::new(now(), Stage::Dispatch).0,
            Ordering::AcqRel,
            Ordering::Relaxed,
        );
    }
}

struct Monitor {
    ui: counters::Thread,
    observed: Work,
    baseline: Option<Counters>,
    reported: bool,
}

impl Monitor {
    fn new(ui: u32) -> Self {
        Self {
            ui: counters::Thread::open(ui),
            observed: Work::default(),
            baseline: None,
            reported: false,
        }
    }

    fn check(&mut self, activity: &Activity, mut log: impl FnMut(String)) {
        let active = Work(activity.current.load(Ordering::Acquire));
        let finished = Work(activity.finished.swap(0, Ordering::Acquire));
        let elapsed = now().saturating_sub(active.start());
        let due = active.0 != 0 && elapsed >= activity.threshold / 4;
        let inspect_wait = due && active.dispatch();
        // At most one bounded NT snapshot per observer tick, even when a
        // completed stall and a new long dispatch share the same check.
        let mut sample = None;
        if finished.0 != 0 {
            let ms = activity.duration.load(Ordering::Relaxed);
            if finished.start() != self.observed.start() {
                self.observe(finished);
            }
            if !self.reported {
                let counters = sample.insert(self.ui.sample(false, inspect_wait));
                self.report(ms, counters, &mut log);
            }
            log(format!("ui thread recovered; ms={ms}"));
            self.observe(Work::default());
            if active.start() == finished.start() {
                return;
            }
        }
        if active.start() != self.observed.start() {
            self.observe(active);
        }
        if !due || self.reported {
            return;
        }
        self.observed = active;
        let stalled = elapsed >= activity.threshold;
        if !stalled && self.baseline.is_some() && !inspect_wait {
            return;
        }
        let counters = sample.unwrap_or_else(|| {
            self.ui
                .sample(!stalled && self.baseline.is_none(), inspect_wait)
        });
        if let Some((state, reason)) = counters.thread
            && active.waiting_for_messages(state, reason)
        {
            activity.restart_dispatch(active);
            return;
        }
        if stalled {
            self.report(elapsed, &counters, &mut log);
        } else if self.baseline.is_none() {
            self.baseline = Some(counters);
        }
    }

    fn observe(&mut self, work: Work) {
        self.observed = work;
        self.baseline = None;
        self.reported = false;
    }

    fn report(&mut self, ms: u64, counters: &Counters, log: &mut impl FnMut(String)) {
        self.reported = true;
        let metrics = counters.delta(self.baseline.as_ref());
        log(format!(
            "ui thread stalled; ms={ms}; stage={}; {metrics}; ready_worker={}",
            self.observed.stage(),
            CHECKING.load(Ordering::Relaxed)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{Activity, GetCurrentThreadId, Monitor, Stage, Work};
    use std::{
        sync::{atomic::Ordering, mpsc},
        thread,
        time::Duration,
    };

    #[test]
    fn a_modal_loop_times_inner_dispatches_and_restarts_the_outer_clock() {
        use gpui_windows::ui_activity::{enter, observe_stages};
        static WORK: Activity = Activity::new(150);
        let current = || Work(WORK.current.load(Ordering::Acquire));
        observe_stages(|stage| WORK.transition(stage));
        let mut monitor = Monitor::new(unsafe { GetCurrentThreadId() });
        let outer = enter(Stage::Dispatch);
        let before = current().start();
        {
            let _modal = enter(Stage::Idle);
            for _ in 0..3 {
                thread::sleep(Duration::from_millis(70));
                assert_eq!(current().0, 0);
                monitor.check(&WORK, |_| panic!("modal wait"));
                let _inner = enter(Stage::Dispatch);
                assert!(current().dispatch() && current().start() > before);
                monitor.check(&WORK, |_| panic!("short inner dispatch"));
            }
        }
        assert!(current().dispatch());
        assert!(current().start() >= before + WORK.threshold);
        monitor.check(&WORK, |_| panic!("stale outer clock"));
        drop(outer);
        monitor.check(&WORK, |_| panic!("spurious recovery"));
    }

    #[test]
    fn only_a_plain_dispatch_waiting_for_messages_is_idle() {
        let dispatch = Work::new(1, Stage::Dispatch);
        assert!(dispatch.waiting_for_messages(5, 13));
        assert!(!dispatch.waiting_for_messages(2, 13));
        assert!(!dispatch.waiting_for_messages(5, 6));
        for stage in [
            Stage::Idle,
            Stage::Frame,
            Stage::Present,
            Stage::Commit,
            Stage::Device,
            Stage::Recovery,
            Stage::Ready,
            Stage::TrayRect,
            Stage::WindowRelaunch,
        ] {
            assert!(!Work::new(1, stage).waiting_for_messages(5, 13));
        }
    }

    #[test]
    fn a_wait_sample_cannot_reset_a_newer_stage() {
        let activity = Activity::new(40);
        let dispatch = Work::new(1, Stage::Dispatch);
        activity.current.store(dispatch.0, Ordering::Release);
        activity.restart_dispatch(dispatch);
        let restarted = Work(activity.current.load(Ordering::Acquire));
        assert!(restarted.start() > dispatch.start());
        activity.transition(Stage::TrayRect);
        activity.restart_dispatch(restarted);
        let current = Work(activity.current.load(Ordering::Acquire));
        assert_eq!(current.stage(), "tray_rect");
        assert_eq!(current.start(), restarted.start());
    }

    #[test]
    fn a_panicking_ready_worker_clears_its_marker() {
        let result = std::panic::catch_unwind(|| {
            super::checking(|| {
                assert!(super::CHECKING.load(Ordering::Relaxed));
                panic!("worker failed");
            })
        });
        assert!(result.is_err());
        assert!(!super::CHECKING.load(Ordering::Relaxed));
    }

    #[test]
    fn one_blocked_dispatch_logs_once_then_recovers() {
        use gpui_windows::ui_activity::{enter, observe_stages};
        static ACTIVITY: Activity = Activity::new(100);
        let (started, receive) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        thread::scope(|scope| {
            let work = &ACTIVITY;
            let ui = scope.spawn(move || {
                observe_stages(|stage| ACTIVITY.transition(stage));
                let _dispatch = enter(Stage::Dispatch);
                let _frame = enter(Stage::Frame);
                let _present = enter(Stage::Present);
                started.send(unsafe { GetCurrentThreadId() }).unwrap();
                blocked.recv().unwrap();
            });
            let mut monitor = Monitor::new(receive.recv().unwrap());
            let mut lines = Vec::new();
            monitor.check(work, |line| lines.push(line));
            thread::sleep(Duration::from_millis(45));
            monitor.check(work, |line| lines.push(line));
            thread::sleep(Duration::from_millis(100));
            for _ in 0..4 {
                monitor.check(work, |line| lines.push(line));
            }
            release.send(()).unwrap();
            ui.join().unwrap();
            assert_eq!(lines.len(), 1);
            for field in [
                "ms=",
                "stage=present",
                "cycles_ms=",
                "hard_faults=",
                "available_mb=",
            ] {
                assert!(lines[0].contains(field));
            }
            for _ in 0..3 {
                monitor.check(work, |line| lines.push(line));
            }
            assert_eq!(lines.len(), 2);
            assert!(lines[1].contains("recovered; ms="));
        });
    }

    #[test]
    fn idle_is_quiet_and_a_stall_between_checks_is_retained() {
        let activity = Activity::new(40);
        let mut monitor = Monitor::new(unsafe { GetCurrentThreadId() });
        thread::sleep(Duration::from_millis(80));
        monitor.check(&activity, |_| panic!("idle"));
        activity.transition(Stage::Frame);
        thread::sleep(Duration::from_millis(80));
        activity.transition(Stage::Idle);
        let mut lines = Vec::new();
        monitor.check(&activity, |line| lines.push(line));
        monitor.check(&activity, |_| panic!("duplicate"));
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("stage=frame"));
    }
}
