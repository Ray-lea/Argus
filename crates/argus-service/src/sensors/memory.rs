//! Controller and DIMM samples follow the host clock independently of the active page.
#[cfg(any(target_arch = "x86_64", test))]
use super::cpu;
use super::{HostSnapshotPoller, SensorMonitor};
#[cfg(any(target_arch = "x86_64", test))]
use crate::snapshot::{Policy, Reader};
use argus_core::hardware::{MemorySensors, SensorState};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_secs(2);
/// The oldest frame shown at the host's quicker cadences; slower ones allow
/// for their own (`max_age`).
const MAX_AGE: Duration = Duration::from_secs(5);
// Allow for transport jitter between two polls. At expiry wait for the new
// sample on the dedicated client thread, not for another polling interval.
#[cfg(any(target_arch = "x86_64", test))]
const CACHE: Duration = Duration::from_millis(1500);
/// The reader keeps its modules, the sensors found on the bus and the scan
/// and retry backoffs for as long as the CPU readers do:
/// one missed request at the slowest host cadence, plus jitter
/// (`COUNTER_GAP`). A 15 s lease lapsed between two requests at the 30 s
/// background cadence, so each one reopened the modules and scanned the bus
/// from cold.
#[cfg(any(target_arch = "x86_64", test))]
const POLICY: Policy = Policy {
    period: CACHE,
    max_age: CACHE,
    idle: super::COUNTER_GAP,
};

impl SensorMonitor {
    #[cfg(test)]
    pub(crate) fn with_memory_reader(read: impl FnMut() -> MemorySensors + Send + 'static) -> Self {
        let mut monitor = Self::disabled();
        monitor.memory = Some(std::sync::OnceLock::from(Reader::spawn(
            "test-memory",
            Policy {
                period: PERIOD,
                max_age: MAX_AGE,
                ..POLICY
            },
            move || crate::snapshot::tests::Callback(read),
        )));
        monitor
    }

    #[cfg(any(target_arch = "x86_64", test))]
    pub(crate) fn memory(&self) -> Option<MemorySensors> {
        let reader = self.memory.as_ref()?.get_or_init(|| {
            Reader::spawn("argus-memory-sensors", POLICY, cpu::memory::Source::default)
        });
        reader.snapshot().as_deref().cloned()
    }

    #[cfg(not(any(target_arch = "x86_64", test)))]
    pub(crate) fn memory(&self) -> Option<MemorySensors> {
        None
    }
}

#[derive(Default)]
pub(super) struct Client {
    worker: Option<HostSnapshotPoller<Arc<MemorySensors>>>,
    last: Option<Instant>,
    enabled_at: Option<Instant>,
}

impl Client {
    pub(super) fn reset(&mut self) {
        self.enabled_at = None;
        self.last = None;
    }
    /// The latest frame young enough to show. A frame requested at one
    /// sample arrives for the next, as old as the cadence between them:
    /// `stale_after` (`SensorClient::enrich`).
    pub(super) fn sample(&mut self, stale_after: Duration) -> Option<Arc<MemorySensors>> {
        let now = Instant::now();
        let max_age = max_age(stale_after);
        let since = *self.enabled_at.get_or_insert(now);
        let worker = self.worker.get_or_insert_with(|| {
            HostSnapshotPoller::spawn_triggered("argus-memory-client", || {
                Arc::new(
                    match crate::service().call(
                        crate::PIPE_NAME,
                        crate::protocol::MemorySnapshotOp,
                        Duration::from_secs(2),
                    ) {
                        Ok(Some(reply)) => reply.unwrap_or_default(),
                        _ => MemorySensors {
                            timing_state: SensorState::ServiceUnavailable,
                            temperature_state: SensorState::ServiceUnavailable,
                            ..Default::default()
                        },
                    },
                )
            })
        });
        if self
            .last
            .is_none_or(|at| now.saturating_duration_since(at) >= PERIOD)
        {
            worker.trigger();
            self.last = Some(now);
        }
        worker
            .poll_latest()
            .filter(|c| c.received >= since && c.received.elapsed() <= max_age)
            .map(|c| c.value.clone())
    }
}

/// How old a frame may be when a sample collects it: three of the host's
/// samples apart, as the CPU's frames may be (`SensorClient::enrich`). A
/// fixed 5 s at the tray's 5 s cadence dropped about every other frame, and
/// the modules' temperature with it, by the jitter of the samples alone.
fn max_age(stale_after: Duration) -> Duration {
    MAX_AGE.max(stale_after * 3)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Operation, Reply};
    #[test]
    fn memory_request_has_no_bus_or_register_parameters() {
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"memorySnapshot","address":80}"#).is_err()
        );
        let request: Operation = serde_json::from_str(r#"{"op":"memorySnapshot"}"#).unwrap();
        assert!(request.validate().is_ok());
        assert!(SensorMonitor::disabled().memory().is_none());
        let response = Reply::Memory(Some(MemorySensors::default()));
        assert!(serde_json::from_slice::<Reply>(&serde_json::to_vec(&response).unwrap()).is_ok());
    }

    #[test]
    fn the_lease_outlasts_a_missed_request_at_the_slowest_host_cadence() {
        use crate::sensors::MAX_SENSOR_POLL;
        // Requests come up to `MAX_SENSOR_POLL` apart, each up to its
        // two-second call late. The reader survives one missed request, as
        // the CPU readers do, and is released once nobody asks.
        assert!(POLICY.idle > MAX_SENSOR_POLL * 2 + Duration::from_secs(2));
        assert!(POLICY.idle < MAX_SENSOR_POLL * 3);
    }

    #[test]
    fn ordinary_snapshots_refresh_memory_only_with_enabled_supported_sensors() {
        use super::super::{SensorClient, tests::empty_snapshot};
        use argus_core::hardware::CpuSensors;
        use std::sync::mpsc;

        let (send, reads) = mpsc::channel();
        let mut client = SensorClient::with_reader(|| CpuSensors {
            state: SensorState::Ready,
            memory_snapshot_available: true,
            ..Default::default()
        });
        client.memory.worker = Some(HostSnapshotPoller::spawn_triggered(
            "test-memory-client",
            move || {
                send.send(()).unwrap();
                Arc::new(MemorySensors {
                    temperature_state: SensorState::Ready,
                    ..Default::default()
                })
            },
        ));
        let mut snapshot = empty_snapshot();
        let tick = Duration::from_secs(1);
        let mut sample = |client: &mut SensorClient, enabled| {
            client.enrich(&mut snapshot, enabled, tick, tick);
            snapshot.hardware.memory_sensors.clone()
        };
        assert!(sample(&mut client, false).is_none());
        assert!(client.memory.last.is_none());
        // No page has been rendered. Wait for the asynchronous CPU and DIMM workers.
        let deadline = Instant::now() + crate::snapshot::tests::PATIENCE;
        let first = loop {
            if let Some(data) = sample(&mut client, true) {
                break data;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(first.temperature_state, SensorState::Ready);
        assert!(Arc::ptr_eq(&first, &sample(&mut client, true).unwrap()));
        assert_eq!(reads.try_iter().count(), 1);

        client.memory.last = Some(Instant::now() - PERIOD);
        sample(&mut client, true);
        reads
            .recv_timeout(crate::snapshot::tests::PATIENCE)
            .unwrap();
        assert!(sample(&mut client, false).is_none());
        assert!(client.memory.last.is_none());
        assert!(client.memory.enabled_at.is_none());

        // A CPU-only service must never receive the memory operation.
        let mut old = SensorClient::with_reader(|| CpuSensors {
            state: SensorState::Ready,
            ..Default::default()
        });
        *old.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            value: Arc::new(CpuSensors {
                state: SensorState::Ready,
                ..Default::default()
            }),
            received: Instant::now(),
        });
        assert!(sample(&mut old, true).is_none());
        assert!(old.memory.worker.is_none());
    }

    #[test]
    fn a_frame_as_old_as_the_cadence_still_shows() {
        let start = Instant::now();
        let ago = |seconds: f32| start.checked_sub(Duration::from_secs_f32(seconds)).unwrap();
        let mut client = Client {
            worker: Some(HostSnapshotPoller::spawn_triggered(
                "test-memory-age",
                || Arc::new(MemorySensors::default()),
            )),
            ..Default::default()
        };
        // Whether a frame received `age` seconds ago shows at `cadence`.
        let mut shown = |age: f32, cadence: u64| {
            client.enabled_at = Some(ago(20.));
            // Requested just now: no new read races the frame set here.
            client.last = Some(Instant::now());
            *client.worker.as_ref().unwrap().cache().lock().unwrap() =
                Some(crate::poller::CachedSnapshot {
                    value: Arc::new(MemorySensors {
                        temperature_state: SensorState::Ready,
                        ..Default::default()
                    }),
                    received: ago(age),
                });
            client.sample(Duration::from_secs(cadence)).is_some()
        };
        // At the tray's 5 s cadence the frame requested at the last sample
        // is a little over 5 s old whenever this sample came a little late.
        assert!(shown(5.2, 5));
        assert!(shown(14.5, 5));
        // Two requests missed.
        assert!(!shown(15.5, 5));
        // Quicker cadences keep the floor.
        assert!(shown(4.8, 1));
        assert!(!shown(5.2, 1));
        // A frame from before the sensors were turned on never shows.
        assert!(!shown(25., 30));
    }
}
