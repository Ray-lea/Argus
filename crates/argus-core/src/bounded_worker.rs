//! Bounded background worker for blocking Windows counter and driver queries.
//!
//! Windows PDH calls (`PdhAddEnglishCounterW`, `PdhCollectQueryData`) and
//! synchronous device IOCTLs have no timeout and can stall for several seconds
//! when a counter provider or driver blocks. Running each query on its own
//! worker with a bounded wait keeps startup and the sampling cadence responsive
//! while still delivering readings whenever the provider answers.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

use crate::diagnostics;

pub(crate) const WAIT_BUDGET: Duration = Duration::from_millis(50);
pub(crate) const INIT_WAIT_BUDGET: Duration = Duration::from_millis(800);
pub(crate) const STALE_AFTER: Duration = Duration::from_secs(10);
const INIT_SLOW_LOG_THRESHOLD: Duration = Duration::from_millis(1000);
const COLLECT_SLOW_LOG_THRESHOLD: Duration = Duration::from_millis(500);

pub(crate) struct SampleOutcome<Val> {
    pub(crate) value: Option<Val>,
    pub(crate) stop: bool,
}

impl<Val> SampleOutcome<Val> {
    pub(crate) fn keep(value: Option<Val>) -> Self {
        Self { value, stop: false }
    }

    /// Ends the worker after a definitive initialization error.
    pub(crate) fn stop(value: Option<Val>) -> Self {
        Self { value, stop: true }
    }
}

enum WorkerReply<Val> {
    Ready {
        elapsed: Duration,
    },
    Value {
        value: Option<Val>,
        elapsed: Duration,
        /// When the worker took the reading. A reply can wait in the queue
        /// for a whole sampling interval before it is picked up, so its age
        /// counts from here, not from its delivery.
        observed: Instant,
        stop: bool,
    },
    Stopped,
}

/// A reading `finish_poll` hands out.
pub(crate) struct Reading<'a, Val> {
    pub(crate) value: &'a Val,
    /// True only in the poll that first hands this reading out. While a
    /// provider is slow the last reading stays in place for up to
    /// `stale_after` so the view does not blink; the polls that repeat it
    /// bring no new observation.
    pub(crate) new: bool,
}

struct Latest<Val> {
    /// When the worker took the reading.
    observed: Instant,
    value: Val,
    /// Whether a poll has handed it out yet.
    delivered: bool,
}

enum WorkerState {
    Initializing { wait: bool },
    InitDelayed,
    Idle,
    InFlight,
    Delayed,
    Stopped,
}

pub(crate) struct BoundedWorker<Req, Val> {
    diag_context: &'static str,
    label: &'static str,
    init_budget: Duration,
    wait_budget: Duration,
    stale_after: Duration,
    spawned_at: Instant,
    requests: SyncSender<Req>,
    replies: Receiver<WorkerReply<Val>>,
    state: WorkerState,
    latest: Option<Latest<Val>>,
}

impl<Req: Send + 'static, Val: Send + 'static> BoundedWorker<Req, Val> {
    pub(crate) fn spawn<S>(
        thread_name: &'static str,
        label: &'static str,
        init: impl FnOnce() -> Option<S> + Send + 'static,
        sample: impl FnMut(&mut S, Req) -> SampleOutcome<Val> + Send + 'static,
    ) -> Option<Self> {
        Self::spawn_with_context(
            thread_name,
            "cpu sensors pdh",
            label,
            INIT_WAIT_BUDGET,
            WAIT_BUDGET,
            STALE_AFTER,
            init,
            sample,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_with_context<S>(
        thread_name: &'static str,
        diag_context: &'static str,
        label: &'static str,
        init_budget: Duration,
        wait_budget: Duration,
        stale_after: Duration,
        init: impl FnOnce() -> Option<S> + Send + 'static,
        sample: impl FnMut(&mut S, Req) -> SampleOutcome<Val> + Send + 'static,
    ) -> Option<Self> {
        Self::spawn_with_limits_and_context(
            thread_name,
            diag_context,
            label,
            init_budget,
            wait_budget,
            stale_after,
            init,
            sample,
        )
        .inspect_err(|error| diagnostics::warn(diag_context, diagnostics::io(error)))
        .ok()
    }

    #[allow(dead_code)]
    pub(crate) fn spawn_with_limits<S>(
        thread_name: &'static str,
        label: &'static str,
        init_budget: Duration,
        wait_budget: Duration,
        stale_after: Duration,
        init: impl FnOnce() -> Option<S> + Send + 'static,
        sample: impl FnMut(&mut S, Req) -> SampleOutcome<Val> + Send + 'static,
    ) -> std::io::Result<Self> {
        Self::spawn_with_limits_and_context(
            thread_name,
            "cpu sensors pdh",
            label,
            init_budget,
            wait_budget,
            stale_after,
            init,
            sample,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_with_limits_and_context<S>(
        thread_name: &'static str,
        diag_context: &'static str,
        label: &'static str,
        init_budget: Duration,
        wait_budget: Duration,
        stale_after: Duration,
        init: impl FnOnce() -> Option<S> + Send + 'static,
        mut sample: impl FnMut(&mut S, Req) -> SampleOutcome<Val> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (requests, request_rx) = mpsc::sync_channel::<Req>(1);
        let (reply_tx, replies) = mpsc::sync_channel::<WorkerReply<Val>>(1);
        std::thread::Builder::new()
            .name(thread_name.into())
            .spawn(move || {
                crate::privilege::lower_current_thread_priority();
                let init_started = Instant::now();
                let Some(mut state) = init() else {
                    let _ = reply_tx.send(WorkerReply::Stopped);
                    return;
                };
                if reply_tx
                    .send(WorkerReply::Ready {
                        elapsed: init_started.elapsed(),
                    })
                    .is_err()
                {
                    return;
                }
                while let Ok(req) = request_rx.recv() {
                    let started = Instant::now();
                    let outcome = crate::standby::read(|| sample(&mut state, req))
                        .unwrap_or_else(|| SampleOutcome::keep(None));
                    let observed = Instant::now();
                    let elapsed = observed.saturating_duration_since(started);
                    let stop = outcome.stop;
                    if reply_tx
                        .send(WorkerReply::Value {
                            value: outcome.value,
                            elapsed,
                            observed,
                            stop,
                        })
                        .is_err()
                        || stop
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            diag_context,
            label,
            init_budget,
            wait_budget,
            stale_after,
            spawned_at: Instant::now(),
            requests,
            replies,
            state: WorkerState::Initializing { wait: true },
            latest: None,
        })
    }

    /// Let startup proceed while the provider opens. A ready provider
    /// still gets the normal collection budget on its very first poll.
    pub(crate) fn defer_init(&mut self) {
        if let WorkerState::Initializing { wait } = &mut self.state {
            *wait = false;
        }
    }

    /// Starts or advances a background read without waiting. Call `finish_poll`
    /// after any overlapping work (such as PCW clocks) to collect the reply
    /// within the bounded wait budget.
    pub(crate) fn start_poll(&mut self, req: Req) {
        match self.state {
            WorkerState::Stopped | WorkerState::InFlight => {}
            WorkerState::Initializing { .. } => match self.replies.try_recv() {
                Ok(WorkerReply::Ready { elapsed }) => {
                    self.log_slow("init", elapsed);
                    self.dispatch(req, WorkerState::InFlight);
                }
                Ok(WorkerReply::Stopped | WorkerReply::Value { .. })
                | Err(TryRecvError::Disconnected) => {
                    self.stop();
                }
                Err(TryRecvError::Empty) => {}
            },
            WorkerState::InitDelayed => match self.replies.try_recv() {
                Ok(WorkerReply::Ready { elapsed }) => {
                    self.log_slow("init", elapsed);
                    // Init already exceeded the wait budget; queue the first
                    // collection asynchronously without waiting another budget.
                    self.dispatch(req, WorkerState::Delayed);
                }
                Ok(WorkerReply::Stopped | WorkerReply::Value { .. })
                | Err(TryRecvError::Disconnected) => {
                    self.stop();
                }
                Err(TryRecvError::Empty) => {}
            },
            WorkerState::Idle => {
                self.dispatch(req, WorkerState::InFlight);
            }
            WorkerState::Delayed => match self.replies.try_recv() {
                Ok(WorkerReply::Value {
                    value,
                    elapsed,
                    observed,
                    stop,
                }) => {
                    self.accept(observed, value, elapsed, stop);
                    if !stop {
                        // A slow provider starts the next asynchronous read
                        // immediately so the next tick does not burn
                        // WAIT_BUDGET; a fast provider returns to Idle so we
                        // never issue two back-to-back zero-interval reads.
                        if elapsed > self.wait_budget {
                            self.dispatch(req, WorkerState::Delayed);
                        } else {
                            self.state = WorkerState::Idle;
                        }
                    }
                }
                Ok(WorkerReply::Stopped | WorkerReply::Ready { .. })
                | Err(TryRecvError::Disconnected) => {
                    self.stop();
                }
                Err(TryRecvError::Empty) => {}
            },
        }
    }

    /// Waits at most `wait_budget` from `poll_started` for an in-flight read
    /// and returns the freshest value taken within `stale_after`, new only
    /// the first time it is handed out.
    pub(crate) fn finish_poll(
        &mut self,
        poll_started: Instant,
        req_if_ready: impl FnOnce() -> Req,
    ) -> Option<Reading<'_, Val>> {
        let mut req_if_ready = Some(req_if_ready);
        let mut collect_started = poll_started;
        loop {
            match self.state {
                WorkerState::Stopped => return None,
                WorkerState::Initializing { wait } => {
                    // A background open may span several polls. Keep the
                    // original deadline and report a timeout only once.
                    let from_spawn = self.init_budget.saturating_sub(self.spawned_at.elapsed());
                    if !wait && !from_spawn.is_zero() {
                        break;
                    }
                    let timeout = if wait {
                        from_spawn.max(self.wait_budget.saturating_sub(poll_started.elapsed()))
                    } else {
                        Duration::ZERO
                    };
                    match self.replies.recv_timeout(timeout) {
                        Ok(WorkerReply::Ready { elapsed }) => {
                            self.log_slow("init", elapsed);
                            if let Some(make_req) = req_if_ready.take() {
                                collect_started = Instant::now();
                                self.dispatch(make_req(), WorkerState::InFlight);
                                continue;
                            }
                            self.state = WorkerState::Idle;
                        }
                        Ok(WorkerReply::Stopped | WorkerReply::Value { .. })
                        | Err(RecvTimeoutError::Disconnected) => {
                            self.stop();
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            self.state = WorkerState::InitDelayed;
                            diagnostics::warn(
                                self.diag_context,
                                format!(
                                    "query={}; stage=init; exceeded {} ms; continuing asynchronously",
                                    self.label,
                                    self.init_budget.as_millis()
                                ),
                            );
                        }
                    }
                    break;
                }
                WorkerState::InFlight => {
                    let wait = self.wait_budget.saturating_sub(collect_started.elapsed());
                    match self.replies.recv_timeout(wait) {
                        Ok(WorkerReply::Value {
                            value,
                            elapsed,
                            observed,
                            stop,
                        }) => {
                            self.accept(observed, value, elapsed, stop);
                            if !stop {
                                self.state = WorkerState::Idle;
                            }
                        }
                        Ok(WorkerReply::Stopped | WorkerReply::Ready { .. })
                        | Err(RecvTimeoutError::Disconnected) => {
                            self.stop();
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            self.state = WorkerState::Delayed;
                            diagnostics::warn(
                                self.diag_context,
                                format!(
                                    "query={}; stage=collect; exceeded {} ms; retaining reply for next poll",
                                    self.label,
                                    self.wait_budget.as_millis()
                                ),
                            );
                        }
                    }
                    break;
                }
                WorkerState::InitDelayed | WorkerState::Idle | WorkerState::Delayed => break,
            }
        }
        self.fresh_value(Instant::now())
    }

    pub(crate) fn is_stopped(&self) -> bool {
        matches!(self.state, WorkerState::Stopped)
    }

    fn dispatch(&mut self, req: Req, next_state: WorkerState) {
        match self.requests.try_send(req) {
            Ok(()) => self.state = next_state,
            Err(mpsc::TrySendError::Full(_)) => self.state = WorkerState::Delayed,
            Err(mpsc::TrySendError::Disconnected(_)) => self.stop(),
        }
    }

    fn accept(&mut self, observed: Instant, value: Option<Val>, elapsed: Duration, stop: bool) {
        self.log_slow("collect", elapsed);
        if stop {
            self.stop();
            return;
        }
        // Replies arrive in the order they were taken (one request in flight
        // at a time), so a reply is never older than the one before it; it
        // may still be too old to stand for this sample (`fresh_value`).
        self.latest = value.map(|value| Latest {
            observed,
            value,
            delivered: false,
        });
    }

    fn stop(&mut self) {
        self.state = WorkerState::Stopped;
        self.latest = None;
    }

    fn log_slow(&self, stage: &'static str, elapsed: Duration) {
        let threshold = if stage == "init" {
            INIT_SLOW_LOG_THRESHOLD
        } else {
            COLLECT_SLOW_LOG_THRESHOLD
        };
        if elapsed >= threshold {
            diagnostics::warn_with_detail(
                self.diag_context,
                format_args!("query={}; stage={stage}", self.label),
                format_args!("; elapsed_ms={}", elapsed.as_millis()),
            );
        }
    }

    fn fresh_value(&mut self, now: Instant) -> Option<Reading<'_, Val>> {
        if self.is_stopped() {
            return None;
        }
        let expired = self.latest.as_ref().is_some_and(|latest| {
            now.saturating_duration_since(latest.observed) > self.stale_after
        });
        if expired {
            self.latest = None;
        }
        self.latest.as_mut().map(|latest| Reading {
            new: !std::mem::replace(&mut latest.delivered, true),
            value: &latest.value,
        })
    }
}

/// Keeps the worker's replies back and hands them over one at a time, so that
/// a test decides which poll meets a reply; how soon the worker gets to run
/// no longer does.
#[cfg(all(test, windows))]
pub(crate) struct HeldReplies<Val> {
    replies: Receiver<WorkerReply<Val>>,
    queue: SyncSender<WorkerReply<Val>>,
}

#[cfg(all(test, windows))]
impl<Req, Val> BoundedWorker<Req, Val> {
    /// From here on polls wait `wait_budget` and find only the replies
    /// `deliver` puts in the queue.
    pub(crate) fn hold_replies(&mut self, wait_budget: Duration) -> HeldReplies<Val> {
        self.wait_budget = wait_budget;
        let (queue, held) = mpsc::sync_channel(1);
        HeldReplies {
            replies: std::mem::replace(&mut self.replies, held),
            queue,
        }
    }
}

#[cfg(all(test, windows))]
impl<Val> HeldReplies<Val> {
    /// Waits for the worker's next reply and leaves it for the next poll.
    pub(crate) fn deliver(&self) {
        let reply = self.replies.recv_timeout(Duration::from_secs(60));
        let reply = reply.expect("the worker never answered");
        assert!(self.queue.send(reply).is_ok(), "nobody polls any more");
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundedWorker, SampleOutcome};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// How long a reply may take where no time limit is being tested. The
    /// worker runs at a lower priority and may wait long for its turn; only
    /// a hang reaches this.
    const PATIENCE: Duration = Duration::from_secs(60);

    #[test]
    fn slow_query_warnings_keep_one_elapsed_time_per_stage() {
        const LABEL: &str = "test-pdh-dedup";
        crate::diagnostics::capture_helper_failures();
        let worker = BoundedWorker::spawn(
            LABEL,
            LABEL,
            || Some(()),
            |_, ()| SampleOutcome::keep(Some(())),
        )
        .unwrap();
        worker.log_slow("collect", Duration::from_millis(510));
        worker.log_slow("collect", Duration::from_millis(517));
        worker.log_slow("init", Duration::from_millis(1200));
        let logs = crate::diagnostics::captured_failures();
        let matching: Vec<_> = logs
            .iter()
            .filter(|entry| entry.message.contains(LABEL))
            .collect();
        assert_eq!(matching.len(), 2);
        assert!(matching[0].message.contains("elapsed_ms=510"));
        assert!(matching[1].message.contains("elapsed_ms=1200"));
    }

    #[test]
    fn fast_worker_delivers_fresh_values_synchronously() {
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-fast",
            "fast",
            PATIENCE,
            PATIENCE,
            PATIENCE,
            || Some(0u32),
            |state, add: u32| {
                *state += add;
                SampleOutcome::keep(Some(*state))
            },
        )
        .unwrap();

        for expected in [1, 3, 6] {
            let started = Instant::now();
            let add = if expected == 1 {
                1
            } else if expected == 3 {
                2
            } else {
                3
            };
            worker.start_poll(add);
            let value = worker
                .finish_poll(started, || add)
                .map(|reading| *reading.value);
            assert_eq!(value, Some(expected));
        }
    }

    #[test]
    fn a_background_init_skips_the_wait_and_collects_on_the_first_ready_poll() {
        let (release, gate) = mpsc::channel();
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-background",
            "background",
            PATIENCE,
            PATIENCE,
            PATIENCE,
            move || gate.recv_timeout(PATIENCE).ok(),
            |_, req: u32| SampleOutcome::keep(Some(req)),
        )
        .unwrap();
        worker.defer_init();
        // The discarded baseline and the first snapshot need no PDH data.
        for req in [1, 2] {
            worker.start_poll(req);
            assert!(worker.finish_poll(Instant::now(), || req).is_none());
            assert!(matches!(
                worker.state,
                super::WorkerState::Initializing { wait: false }
            ));
        }
        release.send(()).unwrap();
        let start = Instant::now();
        loop {
            worker.start_poll(3);
            if !matches!(worker.state, super::WorkerState::Initializing { .. }) {
                break;
            }
            assert!(start.elapsed() < PATIENCE);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(*worker.finish_poll(Instant::now(), || 3).unwrap().value, 3);
        worker.start_poll(4);
        assert_eq!(*worker.finish_poll(Instant::now(), || 4).unwrap().value, 4);
    }

    #[test]
    fn a_background_open_keeps_its_original_deadline() {
        let (release, gate) = mpsc::channel();
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-deadline",
            "deadline",
            Duration::ZERO,
            Duration::from_secs(1),
            Duration::from_secs(5),
            move || gate.recv_timeout(PATIENCE).ok(),
            |_, ()| SampleOutcome::keep(Some(())),
        )
        .unwrap();
        worker.defer_init();
        worker.start_poll(());
        assert!(worker.finish_poll(Instant::now(), || ()).is_none());
        assert!(matches!(worker.state, super::WorkerState::InitDelayed));
        release.send(()).unwrap();
    }

    #[test]
    fn slow_init_and_collect_never_block_caller_and_deliver_late_values() {
        let (release_init, init_gate) = mpsc::channel();
        let (release_sample, sample_gate) = mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = calls.clone();

        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-slow",
            "slow",
            Duration::from_millis(30),
            Duration::from_millis(30),
            PATIENCE,
            move || {
                let _ = init_gate.recv_timeout(PATIENCE);
                Some(())
            },
            move |_, ()| {
                let n = calls_ref.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 1 {
                    let _ = sample_gate.recv_timeout(PATIENCE);
                }
                SampleOutcome::keep(Some(n))
            },
        )
        .unwrap();

        let started = Instant::now();
        worker.start_poll(());
        assert!(worker.finish_poll(started, || ()).is_none());
        assert!(matches!(worker.state, super::WorkerState::InitDelayed));

        // No later poll waits for the delayed worker: one that did would now
        // spend the whole budget.
        worker.init_budget = PATIENCE;
        worker.wait_budget = PATIENCE;
        let started = Instant::now();
        for _ in 0..10 {
            worker.start_poll(());
            assert!(worker.finish_poll(started, || ()).is_none());
        }
        assert!(started.elapsed() < PATIENCE);

        release_init.send(()).unwrap();
        let deadline = Instant::now() + PATIENCE;
        while calls.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline);
            worker.start_poll(());
            let _ = worker.finish_poll(Instant::now(), || ());
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        release_sample.send(()).unwrap();
        let deadline = Instant::now() + PATIENCE;
        let mut seen = None;
        while seen != Some(1) {
            assert!(Instant::now() < deadline);
            let started = Instant::now();
            worker.start_poll(());
            seen = worker
                .finish_poll(started, || ())
                .map(|reading| *reading.value);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(seen, Some(1));
    }

    #[test]
    fn an_answer_that_waited_in_the_queue_expires_before_delivery() {
        let timeout = PATIENCE;
        let stale = Duration::from_millis(40);
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-queued-age",
            "queued-age",
            timeout,
            Duration::from_millis(10),
            stale,
            || Some(()),
            |_, ()| SampleOutcome::keep(Some(7)),
        )
        .unwrap();
        assert!(matches!(
            worker.replies.recv_timeout(timeout),
            Ok(super::WorkerReply::Ready { .. })
        ));
        worker.dispatch((), super::WorkerState::Delayed);
        let reply = worker.replies.recv_timeout(timeout).unwrap();
        let (forward, held) = mpsc::sync_channel(1);
        assert!(forward.send(reply).is_ok());
        worker.replies = held;
        std::thread::sleep(stale + Duration::from_millis(30));
        let started = Instant::now();
        worker.start_poll(());
        assert_eq!(
            worker
                .finish_poll(started, || ())
                .map(|reading| *reading.value),
            None
        );
    }

    #[test]
    fn stopped_worker_clears_cached_value_and_stops_polling() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = calls.clone();
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-stop",
            "energy-meter",
            PATIENCE,
            PATIENCE,
            PATIENCE,
            || Some(()),
            move |_, ()| {
                let n = calls_ref.fetch_add(1, Ordering::SeqCst) + 1;
                if n < 2 {
                    SampleOutcome::keep(Some(n))
                } else {
                    SampleOutcome::stop(None)
                }
            },
        )
        .unwrap();

        let started = Instant::now();
        worker.start_poll(());
        assert_eq!(
            worker
                .finish_poll(started, || ())
                .map(|reading| *reading.value),
            Some(1)
        );
        assert!(!worker.is_stopped());

        let started = Instant::now();
        worker.start_poll(());
        assert!(worker.finish_poll(started, || ()).is_none());
        assert!(worker.is_stopped());

        for _ in 0..5 {
            let started = Instant::now();
            worker.start_poll(());
            assert!(worker.finish_poll(started, || ()).is_none());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn retained_value_expires_after_stale_after_and_drop_is_non_blocking() {
        let (release, gate) = mpsc::channel();
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-stale",
            "stale",
            PATIENCE,
            PATIENCE,
            PATIENCE,
            || Some(0u32),
            move |state, ()| {
                *state += 1;
                if *state == 2 {
                    let _ = gate.recv_timeout(PATIENCE);
                }
                SampleOutcome::keep(Some(*state))
            },
        )
        .unwrap();

        let started = Instant::now();
        worker.start_poll(());
        assert_eq!(
            worker
                .finish_poll(started, || ())
                .map(|reading| *reading.value),
            Some(1)
        );

        // The second read is held: its poll times out and repeats the first.
        worker.wait_budget = Duration::from_millis(20);
        let started = Instant::now();
        worker.start_poll(());
        assert_eq!(
            worker
                .finish_poll(started, || ())
                .map(|reading| *reading.value),
            Some(1)
        );
        assert!(matches!(worker.state, super::WorkerState::Delayed));

        // As if the first had been taken just over `stale_after` ago.
        let age = Duration::from_millis(80);
        worker.stale_after = age;
        worker.latest.as_mut().unwrap().observed = Instant::now() - age - Duration::from_millis(1);
        let started = Instant::now();
        worker.start_poll(());
        assert!(worker.finish_poll(started, || ()).is_none());

        drop(worker);
        assert!(
            release.send(()).is_ok(),
            "the drop left the held read alone"
        );
    }

    #[test]
    fn a_late_reply_is_new_once_in_the_poll_that_takes_it() {
        let (release, gate) = mpsc::channel::<()>();
        let mut worker = BoundedWorker::spawn_with_limits(
            "test-pdh-late",
            "late",
            PATIENCE,
            Duration::from_millis(10),
            PATIENCE,
            || Some(0u32),
            move |calls, ()| {
                *calls += 1;
                let _ = gate.recv_timeout(PATIENCE);
                SampleOutcome::keep(Some(*calls))
            },
        )
        .unwrap();
        let poll = |worker: &mut BoundedWorker<(), u32>| {
            let started = Instant::now();
            worker.start_poll(());
            worker
                .finish_poll(started, || ())
                .map(|reading| (*reading.value, reading.new))
        };
        assert_eq!(poll(&mut worker), None);
        release.send(()).unwrap();
        let deadline = Instant::now() + PATIENCE;
        let mut taken = poll(&mut worker);
        while taken.is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
            taken = poll(&mut worker);
        }
        assert_eq!(taken, Some((1, true)));
        assert_eq!(poll(&mut worker), Some((1, false)));
        assert_eq!(poll(&mut worker), Some((1, false)));
        drop(worker);
        let _ = release.send(());
    }
}
