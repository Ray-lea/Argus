//! On-demand controller and DIMM samples, independent of CPU sensor cadence.
use super::{HostSnapshotPoller, SensorMonitor, cpu};
use crate::snapshot::{Policy, Reader};
use argus_core::hardware::{MemorySensors, SensorState};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_secs(2);
const MAX_AGE: Duration = Duration::from_secs(5);
// Allow for transport jitter between two polls. At expiry wait for the new
// sample on the dedicated client thread, not for another polling interval.
const CACHE: Duration = Duration::from_millis(1500);

impl SensorMonitor {
    #[cfg(test)]
    pub(crate) fn with_memory_reader(read: impl FnMut() -> MemorySensors + Send + 'static) -> Self {
        let mut monitor = Self::disabled();
        monitor.memory = Some(std::sync::OnceLock::from(Reader::spawn(
            "test-memory",
            Policy {
                period: PERIOD,
                max_age: MAX_AGE,
                idle: Duration::from_secs(15),
            },
            move || crate::snapshot::tests::Callback(read),
        )));
        monitor
    }

    pub(crate) fn memory(&self) -> Option<MemorySensors> {
        let reader = self.memory.as_ref()?.get_or_init(|| {
            Reader::spawn(
                "argus-memory-sensors",
                Policy {
                    period: CACHE,
                    max_age: CACHE,
                    idle: Duration::from_secs(15),
                },
                cpu::memory::Source::default,
            )
        });
        reader.snapshot().as_deref().cloned()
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
    pub(super) fn sample(&mut self) -> Option<Arc<MemorySensors>> {
        let now = Instant::now();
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
            .filter(|c| c.received >= since && c.received.elapsed() <= MAX_AGE)
            .map(|c| c.value.clone())
    }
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
    fn request_coalesces_and_never_travels_with_serialized_data() {
        let info = argus_core::hardware::MemoryInfo::default();
        info.request_sensors();
        info.request_sensors();
        let copy: argus_core::hardware::MemoryInfo =
            serde_json::from_value(serde_json::to_value(&info).unwrap()).unwrap();
        assert!(!copy.take_sensor_request());
        assert!(info.take_sensor_request());
        assert!(!info.take_sensor_request());
    }
}
