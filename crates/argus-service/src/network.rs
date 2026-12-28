//! One leased ETW reader; cumulative snapshots never consume another client's
//! traffic. Idle clients let the session close, including after a GUI crash.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use argus_core::net_process::{NetworkBytes, NetworkRetry, NetworkTracker, StartError};
use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::CoCreateGuid;

const IDLE: Duration = Duration::from_secs(15);
const POLICY: crate::snapshot::Policy = crate::snapshot::Policy {
    period: Duration::from_millis(250),
    max_age: Duration::from_secs(2),
    idle: IDLE,
};
const RESTART: Duration = Duration::from_secs(30);
const RETAIN: Duration = Duration::from_secs(30);
/// The most a reply holds with every counter at its largest.
pub(crate) const MAX_COUNTERS: usize = 7168;
pub(crate) const SESSION: &str = if cfg!(debug_assertions) {
    "Argus Service Network (dev)"
} else {
    "Argus Service Network"
};

/// Tuples keep a bounded, large process set comfortably below the reply limit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkFrame {
    pub epoch: String,
    pub elapsed_us: u64,
    /// PID, counter generation, first observation (us), sent bytes, received
    /// bytes. Traffic within this computer is not among them, except from a
    /// privileged service built before it was told apart.
    pub counters: Vec<(u32, u64, u64, u64, u64)>,
    /// Bytes each process in `counters` sent and received within this
    /// computer, in the same order. An older service leaves this empty, and an
    /// older host ignores it, so the protocol stays as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loopback: Vec<(u64, u64)>,
}

/// One process's cumulative counters in a frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FrameCounter {
    pub pid: u32,
    pub generation: u64,
    pub first_us: u64,
    pub bytes: NetworkBytes,
}

impl NetworkFrame {
    /// Traffic within this computer is told apart for every process.
    pub(crate) fn splits_loopback(&self) -> bool {
        self.loopback.len() == self.counters.len()
    }

    pub(crate) fn counts(&self) -> impl Iterator<Item = FrameCounter> + '_ {
        let loopback = self.splits_loopback().then_some(&self.loopback);
        self.counters.iter().enumerate().map(
            move |(i, &(pid, generation, first_us, sent, received))| {
                let (loopback_sent, loopback_received) =
                    loopback.map(|all| all[i]).unwrap_or_default();
                FrameCounter {
                    pid,
                    generation,
                    first_us,
                    bytes: NetworkBytes {
                        sent,
                        received,
                        loopback_sent,
                        loopback_received,
                    },
                }
            },
        )
    }
}

struct Counter {
    generation: u64,
    first_us: u64,
    last: Instant,
    bytes: NetworkBytes,
}

struct Counters {
    epoch: String,
    start: Instant,
    next: u64,
    values: HashMap<u32, Counter>,
}

impl Counters {
    fn new() -> Option<Self> {
        Some(Self {
            epoch: format!("{:?}", unsafe { CoCreateGuid() }.ok()?),
            start: Instant::now(),
            next: 0,
            values: HashMap::new(),
        })
    }

    fn update(&mut self, deltas: HashMap<u32, NetworkBytes>, now: Instant) -> Option<NetworkFrame> {
        self.values
            .retain(|_, entry| now.duration_since(entry.last) <= RETAIN);
        let reserve = self.values.len() + 32;
        if self.values.capacity() > reserve * 2 {
            self.values.shrink_to(reserve);
        }
        let elapsed_us = now
            .duration_since(self.start)
            .as_micros()
            .min(u64::MAX as u128) as u64;
        for (pid, bytes) in deltas {
            if !self.values.contains_key(&pid) && self.values.len() == MAX_COUNTERS {
                return None;
            }
            let entry = self.values.entry(pid).or_insert_with(|| {
                self.next += 1;
                Counter {
                    generation: self.next,
                    first_us: elapsed_us,
                    last: now,
                    bytes: NetworkBytes::default(),
                }
            });
            entry.bytes = entry.bytes.checked_add(bytes)?;
            entry.last = now;
        }
        Some(NetworkFrame {
            epoch: self.epoch.clone(),
            elapsed_us,
            counters: self
                .values
                .iter()
                .map(|(&pid, c)| {
                    (
                        pid,
                        c.generation,
                        c.first_us,
                        c.bytes.sent,
                        c.bytes.received,
                    )
                })
                .collect(),
            loopback: self
                .values
                .values()
                .map(|c| (c.bytes.loopback_sent, c.bytes.loopback_received))
                .collect(),
        })
    }
}

pub(crate) struct NetworkMonitor {
    reader: crate::snapshot::Reader<Option<NetworkFrame>>,
}

impl NetworkMonitor {
    pub fn spawn() -> Self {
        Self {
            reader: crate::snapshot::Reader::spawn("argus-service-network", POLICY, || {
                NativeSource::with_factory(|| NetworkTracker::try_start(SESSION))
            }),
        }
    }

    pub fn snapshot(&self) -> Option<NetworkFrame> {
        self.reader.snapshot().and_then(|frame| (*frame).clone())
    }

    pub fn shutdown(&self) {
        self.reader.stop();
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            reader: crate::snapshot::Reader::disabled(POLICY),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_reader(read: impl FnMut() -> Option<NetworkFrame> + Send + 'static) -> Self {
        Self {
            reader: crate::snapshot::Reader::spawn(
                "network-test",
                crate::snapshot::tests::POLICY,
                move || crate::snapshot::tests::Callback(read),
            ),
        }
    }
}

impl Drop for NetworkMonitor {
    fn drop(&mut self) {
        self.reader.stop_and_join();
    }
}

trait Traffic {
    fn deltas(&mut self) -> Option<HashMap<u32, NetworkBytes>>;
}

impl Traffic for NetworkTracker {
    fn deltas(&mut self) -> Option<HashMap<u32, NetworkBytes>> {
        if !self.is_active() {
            return None;
        }
        // Draining the counters also checks the trace's loss statistics.
        let deltas = self.take_bytes();
        self.is_active().then_some(deltas)
    }
}

struct NativeSource<F, T> {
    factory: F,
    tracker: Option<T>,
    counters: Option<Counters>,
    retry: NetworkRetry,
    restart_at: Option<Instant>,
}

impl<F: FnMut() -> Result<T, StartError>, T: Traffic> NativeSource<F, T> {
    fn with_factory(factory: F) -> Self {
        Self {
            factory,
            tracker: None,
            counters: None,
            retry: NetworkRetry::default(),
            restart_at: None,
        }
    }

    fn read_at(&mut self, now: Instant) -> Option<NetworkFrame> {
        if self.tracker.is_none() {
            if !self.retry.due(now) || self.restart_at.is_some_and(|at| now < at) {
                return None;
            }
            self.restart_at = Some(now + RESTART);
            let counters = Counters::new()?;
            match (self.factory)() {
                Ok(tracker) => {
                    if let Some(summary) = self.retry.recovered(now) {
                        // Only warnings reach the service's diagnostic ring.
                        argus_core::diagnostics::warn("network ETW recovered", summary);
                    }
                    self.tracker = Some(tracker);
                    self.counters = Some(counters);
                }
                Err(error) => {
                    self.retry.failed(SESSION, error, now);
                    return None;
                }
            }
        }
        let frame = self
            .tracker
            .as_mut()?
            .deltas()
            .and_then(|deltas| self.counters.as_mut()?.update(deltas, Instant::now()));
        if frame.is_none() {
            self.tracker = None;
            self.counters = None;
        }
        frame
    }
}

impl<F: FnMut() -> Result<T, StartError> + 'static, T: Traffic + 'static> crate::snapshot::Source
    for NativeSource<F, T>
{
    type Value = Option<NetworkFrame>;
    fn read(&mut self) -> Self::Value {
        self.read_at(Instant::now())
    }

    fn idle(&mut self) {
        self.tracker = None;
        self.counters = None;
        self.retry.retry_on_next_request();
        self.restart_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(sent: u64, received: u64) -> NetworkBytes {
        NetworkBytes {
            sent,
            received,
            ..Default::default()
        }
    }

    #[test]
    fn loopback_bytes_travel_beside_the_counters_and_older_frames_lack_them() {
        let mut counters = Counters::new().unwrap();
        let now = counters.start + Duration::from_secs(1);
        let bytes = |pid: u32| NetworkBytes {
            sent: u64::from(pid),
            received: 2,
            loopback_sent: u64::from(pid) * 10,
            loopback_received: 4,
        };
        let deltas = |pids: std::ops::Range<u32>| pids.map(|pid| (pid, bytes(pid))).collect();
        counters.update(deltas(1..40), now).unwrap();
        let frame = counters.update(deltas(1..40), now).unwrap();
        assert!(frame.splits_loopback());
        for counter in frame.counts() {
            let once = bytes(counter.pid);
            assert_eq!(Some(counter.bytes), once.checked_add(once));
        }
        // What a service from before the split sends, and what its hosts read.
        let mut json = serde_json::to_value(&frame).unwrap();
        json.as_object_mut().unwrap().remove("loopback");
        let older: NetworkFrame = serde_json::from_value(json).unwrap();
        assert!(!older.splits_loopback());
        assert_eq!(older.counters, frame.counters);
        assert!(older.counts().all(|c| c.bytes.loopback_sent == 0));
    }

    #[test]
    fn new_lease_retries_immediately_and_keeps_backoff_until_recovery() {
        use crate::snapshot::Source;
        use argus_core::net_process::Stage;
        struct Fake;
        impl Traffic for Fake {
            fn deltas(&mut self) -> Option<HashMap<u32, NetworkBytes>> {
                Some(HashMap::from([(42, moved(31, 79))]))
            }
        }
        let full = StartError {
            system: (Stage::StartSystem, 1450),
            manifest: (Stage::EnableProvider, 1450),
        };
        let mut attempts = [
            Err(full),
            Err(full),
            Ok(Fake),
            Err(full),
            Ok(Fake),
            Err(full),
            Ok(Fake),
        ]
        .into_iter();
        let mut source =
            NativeSource::with_factory(move || attempts.next().expect("unexpected extra attempt"));
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        assert!(source.read_at(start).is_none());
        source.idle();
        // The new lease fails at 16s, then waits the second delay (60s).
        assert!(source.read_at(at(16)).is_none());
        assert!(source.read_at(at(75)).is_none());
        let first = source.read_at(at(76)).unwrap();
        assert_eq!(first.counters[0].3, 31);
        source.idle();
        assert!(source.read_at(at(110)).is_none());
        assert!(source.read_at(at(139)).is_none());
        let next = source.read_at(at(140)).unwrap();
        assert_ne!(next.epoch, first.epoch);
        assert_eq!(next.counters[0].4, 79);
        source.idle();
        assert!(source.read_at(at(160)).is_none());
        source.idle();
        assert!(source.read_at(at(176)).is_some());
    }

    #[test]
    fn readers_do_not_consume_each_others_bytes_and_expired_pids_get_new_generation() {
        let mut c = Counters::new().unwrap();
        let now = c.start + Duration::from_secs(1);
        let a = c
            .update(HashMap::from([(42, moved(100, 200))]), now)
            .unwrap();
        let b = c
            .update(HashMap::new(), now + Duration::from_secs(1))
            .unwrap();
        assert_eq!(a.counters, b.counters);
        let d = c
            .update(
                HashMap::from([(42, moved(20, 40))]),
                now + RETAIN + Duration::from_secs(1),
            )
            .unwrap();
        assert_ne!(a.counters[0].1, d.counters[0].1);
        assert_eq!((d.counters[0].3, d.counters[0].4), (20, 40));
    }

    #[test]
    fn denied_trace_returns_unavailable_without_elevation() {
        assert!(NetworkMonitor::disabled().snapshot().is_none());
    }

    #[test]
    fn thirty_days_of_expiring_network_processes_do_not_accumulate_counters() {
        let mut counters = Counters::new().unwrap();
        for hour in 0..720u32 {
            let now = counters.start + Duration::from_secs(u64::from(hour) * 3600);
            let deltas = (0..128)
                .map(|i| (hour * 128 + i, moved(100, 200)))
                .collect();
            let frame = counters.update(deltas, now).unwrap();
            assert_eq!(frame.counters.len(), 128);
            let expired = counters
                .update(HashMap::new(), now + RETAIN + Duration::from_secs(1))
                .unwrap();
            assert!(expired.counters.is_empty());
            assert!(counters.values.capacity() <= 512);
        }
    }
}
