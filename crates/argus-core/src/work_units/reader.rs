//! The sampler never opens, waits for, or closes a PerfLib query. Keep at
//! most one request outstanding, even when a provider stops responding.

use super::{HostWorkUnits, native::PerfQuery};
use crate::bounded_worker::STALE_AFTER;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::time::{Duration, Instant};

const REFRESH: Duration = Duration::from_millis(950);
const OPEN_RETRY: Duration = Duration::from_secs(30);

pub(crate) struct Reading {
    started: Instant,
    finished: Instant,
    pub(crate) by_host: HashMap<u32, HostWorkUnits>,
}

impl Reading {
    /// The tracker keys first_seen and the held handle by (PID, NT birth
    /// ticks). Without a handle, a prefetched or late snapshot may still
    /// list the previous owner of a PID that changed hands during the read.
    pub(crate) fn covers(&self, first_seen: Instant, held: bool, snapshot: Instant) -> bool {
        first_seen <= self.started && (held || snapshot >= self.finished)
    }
}

pub(crate) struct WorkUnitTracker {
    ask: SyncSender<()>,
    replies: Receiver<Option<Reading>>,
    asked: Option<Instant>,
    pending: bool,
    latest: Option<Reading>,
}

impl WorkUnitTracker {
    pub(crate) fn new() -> Self {
        Self::spawn(PerfQuery::open, PerfQuery::read)
    }

    fn spawn<Q>(
        mut open: impl FnMut() -> Option<Q> + Send + 'static,
        mut read: impl FnMut(&mut Q) -> Option<HashMap<u32, HostWorkUnits>> + Send + 'static,
    ) -> Self {
        let (ask, requests) = mpsc::sync_channel(1);
        let (reply, replies) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new()
            .name("argus-work-units".into())
            .spawn(move || {
                let mut query = None;
                let mut retry = Instant::now();
                for () in requests {
                    if query.is_none() && Instant::now() >= retry {
                        query = open();
                        if query.is_none() {
                            // The counter set may be unavailable on this system.
                            retry = Instant::now() + OPEN_RETRY;
                        }
                    }
                    let started = Instant::now();
                    let result = query.as_mut().and_then(&mut read).map(|by_host| Reading {
                        started,
                        finished: Instant::now(),
                        by_host,
                    });
                    let failed = result.is_none();
                    if reply.send(result).is_err() {
                        break;
                    }
                    if failed {
                        // Publish the failure before a potentially slow close.
                        query = None;
                    }
                }
            })
            .inspect_err(|e| {
                crate::diagnostics::warn("work unit worker", crate::diagnostics::io(e))
            });
        Self {
            ask,
            replies,
            asked: None,
            pending: false,
            latest: None,
        }
    }

    pub(crate) fn sample(&mut self, background: bool) -> Option<&Reading> {
        self.poll(background, Instant::now())
    }

    fn poll(&mut self, background: bool, now: Instant) -> Option<&Reading> {
        if background {
            // Discard an outstanding reply on return, even if the same
            // renderer is still running. It may have navigated elsewhere.
            self.asked = None;
            self.latest = None;
            return None;
        }
        if self.pending {
            match self.replies.try_recv() {
                Ok(reading) => {
                    self.pending = false;
                    if self.asked.is_some() {
                        self.latest = reading;
                    }
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.latest = None;
                    return None;
                }
            }
        }
        if !self.pending
            && self
                .asked
                .is_none_or(|at| now.saturating_duration_since(at) >= REFRESH)
            && self.ask.try_send(()).is_ok()
        {
            self.pending = true;
            self.asked = Some(now);
        }
        // Count from the start of the native call, including a slow provider
        // and time spent waiting for the next sampler tick.
        if self
            .latest
            .as_ref()
            .is_some_and(|r| now.saturating_duration_since(r.started) > STALE_AFTER)
        {
            self.latest = None;
        }
        self.latest.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(tracker: &mut WorkUnitTracker, at: Instant) -> Option<&Reading> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while tracker.pending {
            assert!(Instant::now() < deadline);
            tracker.poll(false, at);
            std::thread::yield_now();
        }
        tracker.latest.as_ref()
    }

    #[test]
    fn open_and_first_read_do_not_block_the_sampler() {
        let (gate, wait) = mpsc::channel();
        let (notify, started) = mpsc::channel();
        let mut tracker = WorkUnitTracker::spawn(
            move || {
                notify.send(std::thread::current().id()).unwrap();
                wait.recv_timeout(Duration::from_secs(3)).ok()
            },
            |_: &mut ()| Some(HashMap::new()),
        );
        let now = Instant::now();
        assert!(tracker.poll(false, now).is_none());
        assert_ne!(
            started.recv_timeout(Duration::from_secs(3)).unwrap(),
            std::thread::current().id()
        );
        assert!(tracker.poll(false, now + REFRESH).is_none());
        assert_eq!(tracker.asked, Some(now));
        gate.send(()).unwrap();
        assert!(collect(&mut tracker, now + REFRESH / 2).is_some());
    }

    #[test]
    fn failures_drop_the_old_reading_and_reopen_the_query() {
        let mut tracker = WorkUnitTracker::spawn(
            || Some(true),
            |first| std::mem::take(first).then(HashMap::new),
        );
        let now = Instant::now();
        tracker.poll(false, now);
        assert!(collect(&mut tracker, now).is_some());
        tracker.poll(false, now + REFRESH);
        assert!(collect(&mut tracker, now + REFRESH).is_none());
        tracker.poll(false, now + REFRESH * 2);
        assert!(collect(&mut tracker, now + REFRESH * 2).is_some());
    }

    #[test]
    fn stalled_or_hidden_queries_do_not_keep_titles_alive() {
        let (gate, wait) = mpsc::channel();
        let mut tracker = WorkUnitTracker::spawn(
            || Some(()),
            move |_| {
                wait.recv_timeout(Duration::from_secs(3))
                    .ok()
                    .map(|()| HashMap::new())
            },
        );
        let now = Instant::now();
        tracker.poll(false, now);
        gate.send(()).unwrap();
        let first = collect(&mut tracker, now).unwrap().started;
        assert!(tracker.poll(false, first + REFRESH).is_some());
        assert!(tracker.poll(false, first + STALE_AFTER + REFRESH).is_none());
        assert!(tracker.poll(true, first + STALE_AFTER + REFRESH).is_none());
        gate.send(()).unwrap();
        let resume = first + STALE_AFTER + REFRESH * 2;
        let deadline = Instant::now() + Duration::from_secs(3);
        while tracker.asked.is_none() {
            assert!(Instant::now() < deadline);
            assert!(tracker.poll(false, resume).is_none());
            std::thread::yield_now();
        }
        assert!(tracker.pending);
    }

    #[test]
    fn an_unheld_instance_must_bracket_the_whole_counter_read() {
        let start = Instant::now();
        let end = start + Duration::from_millis(30);
        let read = Reading {
            started: start,
            finished: end,
            by_host: HashMap::new(),
        };
        let during = start + Duration::from_millis(10);
        assert!(!read.covers(start, false, during));
        assert!(read.covers(start, false, end));
        assert!(read.covers(start, true, during));
        assert!(!read.covers(during, true, end));
        assert!(!read.covers(during, false, end));
    }
}
