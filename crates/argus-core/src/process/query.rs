//! Bounded native queries. Slow successful replies keep their original clock
//! readings. An overlapping refresh gets a second buffer while its fallback is in use.
use crate::cpu::{CycleStamp, SystemCycles};
use crate::diagnostics;
use crate::nt::query_system_information;
use crate::util::{AlignedBuf, filetime_ticks};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};
use windows::Wdk::System::SystemInformation::SystemProcessInformation;
use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;

const WAIT_BUDGET: Duration = Duration::from_millis(50);
const INITIAL_BYTES: usize = 512 * 1024;
const KEEP_SPARE: Duration = Duration::from_secs(60);
/// Consecutive queries slower than `WAIT_BUDGET` before cooling down so a
/// single scheduling hitch never skips the next refresh.
const SLOW_STREAK_THRESHOLD: u32 = 2;
/// Target maximum share of one core spent inside `SystemProcessInformation`
/// during sustained slowness (1 / 20 = 5%).
const SLOW_QUERY_DUTY_FACTOR: u32 = 20;
/// Keep the cooldown below `cache_expired`'s 10 s window so slow queries
/// still refresh before rows dim as stale.
const MAX_SLOW_COOLDOWN: Duration = Duration::from_secs(8);

fn slow_cooldown(elapsed: Duration, slow_streak: &mut u32) -> Option<Duration> {
    if elapsed > WAIT_BUDGET {
        *slow_streak = slow_streak.saturating_add(1);
        (*slow_streak >= SLOW_STREAK_THRESHOLD).then(|| {
            elapsed
                .saturating_mul(SLOW_QUERY_DUTY_FACTOR)
                .min(MAX_SLOW_COOLDOWN)
        })
    } else {
        *slow_streak = 0;
        None
    }
}

pub(super) struct Observation {
    pub started: Instant,
    pub clock: CycleStamp,
    pub systime: i64,
    pub cycles: Option<SystemCycles>,
    pub logical_cpus: u32,
}
struct Reply {
    buffer: AlignedBuf,
    result: Result<usize, NTSTATUS>,
    observation: Observation,
    elapsed: Duration,
    finished_at: Instant,
}
enum QueryState {
    Idle,
    /// A previous poll exceeded `WAIT_BUDGET`; check for completion without blocking.
    Delayed,
    /// Dispatched at `started`; `fallback` carries an accepted delayed reply if one
    /// completed right before this fresh dispatch.
    InFlight {
        started: Instant,
        fallback: Option<(usize, Observation)>,
    },
    /// A delayed reply was accepted during `prefetch`, and a replacement dispatch
    /// could not be queued immediately.
    Ready {
        started: Instant,
        reply: Option<(usize, Observation)>,
    },
    /// A previous delayed query was still running when `prefetch` checked at `started`.
    DelayedAt {
        started: Instant,
    },
}

pub(super) struct ProcessQuery {
    request: SyncSender<(AlignedBuf, u32)>,
    response: Receiver<Reply>,
    current: AlignedBuf,
    spare: Option<AlignedBuf>,
    last_overlap: Option<Instant>,
    slow_streak: u32,
    cooldown_until: Option<Instant>,
    state: QueryState,
}
impl ProcessQuery {
    pub fn new() -> Option<Self> {
        let mut last_returned = 0usize;
        Self::spawn(move |buffer| {
            if last_returned > 0 && buffer.len() > (last_returned * 4).max(2 * 1024 * 1024) {
                buffer.reset_to((last_returned * 2).max(512 * 1024));
            }
            let result = diagnostics::sample_phase("process-query", || {
                query_system_information(SystemProcessInformation, buffer)
            });
            if let Ok(returned) = result {
                last_returned = returned;
            }
            result
        })
        .inspect_err(|error| diagnostics::warn("process query worker", diagnostics::io(error)))
        .ok()
    }
    pub(super) fn spawn(
        mut query: impl FnMut(&mut AlignedBuf) -> Result<usize, NTSTATUS> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (request, requests) = mpsc::sync_channel::<(AlignedBuf, u32)>(1);
        let (replies, response) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("argus-process-query".into())
            .spawn(move || {
                while let Ok((mut buffer, logical_cpus)) = requests.recv() {
                    let started = Instant::now();
                    let result = query(&mut buffer);
                    let finished_at = Instant::now();
                    let elapsed = finished_at.saturating_duration_since(started);
                    let observation = Observation {
                        started,
                        cycles: SystemCycles::read(logical_cpus),
                        clock: CycleStamp::capture(),
                        systime: filetime_ticks(unsafe { GetSystemTimePreciseAsFileTime() }),
                        logical_cpus,
                    };
                    #[cfg(debug_assertions)]
                    {
                        let delay = super::testing::take_delay();
                        if delay > 0 {
                            super::testing::active(true);
                            std::thread::sleep(Duration::from_millis(delay));
                            super::testing::active(false);
                        }
                    }
                    if replies
                        .send(Reply {
                            buffer,
                            result,
                            observation,
                            elapsed,
                            finished_at,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            request,
            response,
            current: AlignedBuf::with_capacity(0),
            spare: Some(AlignedBuf::with_capacity(INITIAL_BYTES)),
            last_overlap: None,
            slow_streak: 0,
            cooldown_until: None,
            state: QueryState::Idle,
        })
    }
    fn accept(&mut self, reply: Reply) -> Option<(usize, Observation)> {
        self.cooldown_until = slow_cooldown(reply.elapsed, &mut self.slow_streak)
            .map(|wait| reply.finished_at + wait);
        match reply.result {
            Ok(returned) => {
                self.spare = Some(std::mem::replace(&mut self.current, reply.buffer));
                Some((returned, reply.observation))
            }
            Err(status) => {
                self.spare = Some(reply.buffer);
                diagnostics::warn("process query", diagnostics::code(status.0 as u32));
                None
            }
        }
    }
    fn dispatch(
        &mut self,
        logical_cpus: u32,
        started: Instant,
        fallback: Option<(usize, Observation)>,
    ) -> QueryState {
        if self.cooldown_until.is_some_and(|until| started < until) {
            return QueryState::Ready {
                started,
                reply: fallback,
            };
        }
        let Some(mut buffer) = self.spare.take() else {
            return QueryState::Ready {
                started,
                reply: fallback,
            };
        };
        if fallback.is_some() {
            // The caller may still need this reply if the new query fails or times out.
            self.last_overlap = Some(started);
            if buffer.len() == 0 {
                buffer.grow_to(self.current.len().max(INITIAL_BYTES));
            }
        } else {
            // The previous borrow ended before prefetch. Send the larger allocation
            // back to the worker and release the smaller one once overlaps subside.
            if self.current.len() > buffer.len() {
                std::mem::swap(&mut buffer, &mut self.current);
            }
            if self
                .last_overlap
                .is_some_and(|at| started.duration_since(at) >= KEEP_SPARE)
            {
                self.current = AlignedBuf::with_capacity(0);
                self.last_overlap = None;
            }
        }
        match self.request.try_send((buffer, logical_cpus)) {
            Ok(()) => QueryState::InFlight { started, fallback },
            Err(error) => {
                let (buffer, _) = match error {
                    mpsc::TrySendError::Full(request)
                    | mpsc::TrySendError::Disconnected(request) => request,
                };
                self.spare = Some(buffer);
                QueryState::Ready {
                    started,
                    reply: fallback,
                }
            }
        }
    }
    /// Starts the next process query early so the worker overlaps independent
    /// GPU and hardware queries on the sampler thread.
    pub fn prefetch(&mut self, logical_cpus: u32) {
        let started = Instant::now();
        self.state = match std::mem::replace(&mut self.state, QueryState::Idle) {
            QueryState::Idle => self.dispatch(logical_cpus, started, None),
            QueryState::Delayed => match self.response.try_recv() {
                Ok(reply) => {
                    let fallback = self.accept(reply);
                    self.dispatch(logical_cpus, started, fallback)
                }
                Err(TryRecvError::Empty) => QueryState::DelayedAt { started },
                Err(TryRecvError::Disconnected) => {
                    diagnostics::warn("process query worker", "worker disconnected");
                    QueryState::Idle
                }
            },
            active => active,
        };
    }
    pub fn read_with_start(
        &mut self,
        logical_cpus: u32,
    ) -> (Option<(&AlignedBuf, usize, Observation)>, Instant) {
        if matches!(self.state, QueryState::Idle | QueryState::Delayed) {
            self.prefetch(logical_cpus);
        }
        let (latest, started) = match std::mem::replace(&mut self.state, QueryState::Idle) {
            QueryState::InFlight { started, fallback } => {
                let wait = WAIT_BUDGET.saturating_sub(started.elapsed());
                match self.response.recv_timeout(wait) {
                    Ok(reply) => (self.accept(reply).or(fallback), started),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        self.state = QueryState::Delayed;
                        diagnostics::warn(
                            "process query",
                            "exceeded 50 ms; retaining reply for next poll",
                        );
                        (fallback, started)
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        diagnostics::warn("process query worker", "worker disconnected");
                        (fallback, started)
                    }
                }
            }
            QueryState::Ready { started, reply } => (reply, started),
            QueryState::DelayedAt { started } => match self.response.try_recv() {
                Ok(reply) => (self.accept(reply), started),
                Err(TryRecvError::Empty) => {
                    self.state = QueryState::Delayed;
                    (None, started)
                }
                Err(TryRecvError::Disconnected) => {
                    diagnostics::warn("process query worker", "worker disconnected");
                    (None, started)
                }
            },
            QueryState::Idle | QueryState::Delayed => (None, Instant::now()),
        };
        (
            latest.map(|(returned, observed)| (&self.current, returned, observed)),
            started,
        )
    }
    #[cfg(test)]
    pub fn read(&mut self, logical_cpus: u32) -> Option<(&AlignedBuf, usize, Observation)> {
        self.read_with_start(logical_cpus).0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        INITIAL_BYTES, KEEP_SPARE, MAX_SLOW_COOLDOWN, ProcessQuery, QueryState, Reply,
        SLOW_QUERY_DUTY_FACTOR, WAIT_BUDGET, slow_cooldown,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::NTSTATUS;

    /// How long the worker may take where no time limit is being tested; only
    /// a hang reaches this.
    const PATIENCE: Duration = Duration::from_secs(60);

    /// Stands between the worker and `query`: a query is slow for as long as
    /// its reply is not passed on, whatever the scheduler does meanwhile.
    struct Replies {
        worker: mpsc::Receiver<Reply>,
        queue: mpsc::SyncSender<Reply>,
    }

    impl Replies {
        fn hold(query: &mut ProcessQuery) -> Self {
            let (queue, held) = mpsc::sync_channel(1);
            let worker = std::mem::replace(&mut query.response, held);
            Self { worker, queue }
        }

        /// Waits for the reply under way and leaves it for the next read.
        fn deliver(&self) {
            let reply = self.worker.recv_timeout(PATIENCE).unwrap();
            assert!(self.queue.send(reply).is_ok());
        }

        /// Passes every further reply on as it comes.
        fn release(self) {
            std::thread::spawn(move || {
                for reply in self.worker {
                    if self.queue.send(reply).is_err() {
                        break;
                    }
                }
            });
        }
    }

    #[test]
    fn buffer_reuse_preserves_a_fallback_and_releases_the_spare_after_quiet_polls() {
        let mut query = ProcessQuery::spawn(|buffer| {
            buffer.grow_to(INITIAL_BYTES * 2);
            Ok(buffer.len())
        })
        .unwrap();
        let complete = |query: &mut ProcessQuery, at, fallback| {
            assert!(matches!(
                query.dispatch(1, at, fallback),
                QueryState::InFlight { .. }
            ));
            let reply = query.response.recv_timeout(PATIENCE).unwrap();
            query.accept(reply).unwrap()
        };
        let start = Instant::now();
        complete(&mut query, start, None);
        let primary = query.current.as_ptr();
        let first = complete(&mut query, start, None);
        assert_eq!(query.current.as_ptr(), primary);
        assert_eq!(query.spare.as_ref().unwrap().len(), 0);

        let second = complete(&mut query, start, Some(first));
        let secondary = query.current.as_ptr();
        assert_ne!(primary, secondary);
        assert_eq!(query.spare.as_ref().unwrap().as_ptr(), primary);
        complete(&mut query, start, Some(second));
        assert_eq!(query.current.as_ptr(), primary);
        assert_eq!(query.spare.as_ref().unwrap().as_ptr(), secondary);

        complete(&mut query, start + KEEP_SPARE, None);
        assert_eq!(query.current.len(), INITIAL_BYTES * 2);
        assert_eq!(query.spare.as_ref().unwrap().len(), 0);
    }

    #[test]
    fn successful_slow_reads_are_delivered() {
        let mut call = 0;
        let mut query = ProcessQuery::spawn(move |_| {
            call += 1;
            Ok(call)
        })
        .unwrap();
        let replies = Replies::hold(&mut query);
        assert!(query.read(1).is_none());
        for expected in 1..=4 {
            replies.deliver();
            // The next query is held as well: this read gives up on it and
            // hands out the completed one with the worker's own clock.
            let before = Instant::now();
            let (_, returned, observed) = query.read(1).expect("completed slow query");
            assert_eq!(returned, expected);
            assert!(observed.clock.at < before);
        }
    }
    #[test]
    fn blocked_query_stays_bounded_and_completed_buffer_is_not_overwritten() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let (release, gate) = mpsc::channel();
        let mut query = ProcessQuery::spawn(move |buffer| {
            let call = count.fetch_add(1, Ordering::SeqCst) + 1;
            unsafe {
                *buffer.as_mut_ptr().cast::<usize>() = call;
            }
            let _ = gate.recv_timeout(PATIENCE);
            Ok(call)
        })
        .unwrap();
        assert!(query.read(1).is_none());
        // The query stays blocked throughout, and no further read waits for it:
        // had each spent its budget, they would have taken this long.
        const READS: u32 = 200;
        let started = Instant::now();
        for _ in 0..READS {
            assert!(query.read(1).is_none());
        }
        assert!(started.elapsed() < WAIT_BUDGET * READS);
        assert!(calls.load(Ordering::SeqCst) <= 1);
        release.send(()).unwrap();
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some((buffer, returned, _)) = query.read(1) {
                assert_eq!(returned, 1);
                assert_eq!(unsafe { *buffer.as_ptr().cast::<usize>() }, 1);
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        // The read above sent one more query, which blocks in turn.
        while calls.load(Ordering::SeqCst) < 2 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        drop(query);
        assert!(
            release.send(()).is_ok(),
            "the drop left the blocked query alone"
        );
    }
    #[test]
    fn failed_refresh_keeps_the_completed_slow_reply() {
        let mut first = true;
        let mut query = ProcessQuery::spawn(move |_| {
            if std::mem::take(&mut first) {
                Ok(42)
            } else {
                Err(NTSTATUS(0xc000_0001u32 as i32))
            }
        })
        .unwrap();
        let replies = Replies::hold(&mut query);
        assert!(query.read(1).is_none());
        replies.deliver();
        // The refresh fails at once, or late when the worker has to wait.
        replies.release();
        assert_eq!(query.read(1).map(|(_, returned, _)| returned), Some(42));
    }

    #[test]
    fn slow_cooldown_waits_for_sustained_slowness_caps_and_recovers() {
        let mut streak = 0;
        assert_eq!(slow_cooldown(WAIT_BUDGET, &mut streak), None);
        assert_eq!(streak, 0);

        // One slow query does not pause the next poll.
        assert_eq!(slow_cooldown(Duration::from_millis(180), &mut streak), None);
        assert_eq!(streak, 1);

        // Sustained slowness targets ~5% duty cycle and stays below staleness.
        assert_eq!(
            slow_cooldown(Duration::from_millis(180), &mut streak),
            Some(Duration::from_millis(180) * SLOW_QUERY_DUTY_FACTOR)
        );
        assert_eq!(
            slow_cooldown(Duration::from_secs(2), &mut streak),
            Some(MAX_SLOW_COOLDOWN)
        );

        // Returning within budget clears both streak and cooldown immediately.
        assert_eq!(slow_cooldown(Duration::from_millis(5), &mut streak), None);
        assert_eq!(streak, 0);
    }

    #[test]
    fn sustained_slow_queries_cool_down_without_dropping_completed_replies() {
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let mut query =
            ProcessQuery::spawn(move |_| Ok(count.fetch_add(1, Ordering::SeqCst) + 1)).unwrap();
        let replies = Replies::hold(&mut query);

        let deliver_with_elapsed = |elapsed: Duration| {
            let mut reply = replies.worker.recv_timeout(PATIENCE).unwrap();
            reply.elapsed = elapsed;
            reply.finished_at = Instant::now();
            assert!(replies.queue.send(reply).is_ok());
        };

        // First slow query: delivered, no cooldown yet.
        assert!(query.read(1).is_none());
        deliver_with_elapsed(Duration::from_millis(180));
        assert_eq!(query.read(1).map(|(_, returned, _)| returned), Some(1));
        assert_eq!(query.slow_streak, 1);
        assert_eq!(query.cooldown_until, None);

        // Second consecutive slow query: delivered, arms cooldown without
        // dispatching a third query immediately.
        deliver_with_elapsed(Duration::from_millis(180));
        assert_eq!(query.read(1).map(|(_, returned, _)| returned), Some(2));
        assert_eq!(query.slow_streak, 2);
        assert!(query.cooldown_until.is_some());

        for _ in 0..5 {
            assert!(query.read(1).is_none());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        // Once the cooldown expires, a fast query clears both streak and cooldown.
        query.cooldown_until = Some(Instant::now() - Duration::from_millis(1));
        assert!(query.read(1).is_none());
        deliver_with_elapsed(Duration::from_millis(5));
        assert_eq!(query.read(1).map(|(_, returned, _)| returned), Some(3));
        assert_eq!(query.slow_streak, 0);
        assert_eq!(query.cooldown_until, None);
    }
}
