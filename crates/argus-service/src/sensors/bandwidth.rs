//! On-demand traffic samples. The ordinary DIMM polling path never opens this reader.
use super::{HostSnapshotPoller, SensorMonitor, cpu};
use crate::snapshot::{Policy, Reader};
use argus_core::hardware::{Hardware, MemoryBandwidth, SensorState, SmuState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

impl super::SensorClient {
    /// The overview and sampler must agree even before a broker connects.
    /// A missing driver or a transient read failure can be fixed on this CPU.
    pub fn memory_bandwidth_supported(hw: &Hardware) -> bool {
        let cpu = &hw.cpu;
        let sensors = hw.cpu_sensors.as_ref();
        if cpu.sockets != 1
            || sensors.is_some_and(|s| s.state == SensorState::Unsupported)
            || hw
                .memory_bandwidth
                .is_some_and(|b| b.state == SensorState::Unsupported)
        {
            return false;
        }
        match cpu.vendor.as_str() {
            "GenuineIntel" => cpu::memory::bandwidth::supported(cpu.family, cpu.model),
            "AuthenticAMD" => {
                !sensors.is_some_and(|s| s.smu_state == Some(SmuState::UnsupportedTable))
                    && cpu::SmuTraffic::supported(
                        cpu.family,
                        cpu.model,
                        sensors.and_then(|s| s.smu_table_version),
                    )
            }
            _ => false,
        }
    }
}

impl SensorMonitor {
    pub(crate) fn bandwidth(&self) -> Option<MemoryBandwidth> {
        // AMD firmware already reports rates in the CPU reader's SMU table.
        // Never start a second mailbox reader or difference these rates.
        if let Some(traffic) = &self.smu_traffic {
            return Some(traffic.snapshot());
        }
        let reader = self.bandwidth.get_or_init(|| {
            Some(Reader::spawn(
                "argus-imc",
                Policy {
                    period: Duration::from_millis(400),
                    max_age: Duration::from_millis(400),
                    // The host may request just one sample every 30 s in the tray.
                    idle: super::COUNTER_GAP,
                },
                cpu::memory::bandwidth::Source::default,
            ))
        });
        reader.as_ref()?.snapshot().as_deref().copied()
    }
}

const MIN_INTERVAL: Duration = Duration::from_millis(450);

struct Worker {
    // Triggers only wake the worker. Zero cancels queued work, and a newer
    // request can replace an older one without queuing a second RPC.
    pending: Arc<AtomicU64>,
    poller: HostSnapshotPoller<(u64, MemoryBandwidth)>,
}

impl Worker {
    fn spawn(mut read: impl FnMut() -> MemoryBandwidth + Send + 'static) -> Self {
        let pending = Arc::new(AtomicU64::new(0));
        let requests = pending.clone();
        let mut last_start: Option<Instant> = None;
        let poller = HostSnapshotPoller::spawn_filtered("argus-imc-client", move || {
            if requests.load(Ordering::Acquire) == 0 {
                return None;
            }
            // A slow RPC can leave a trigger waiting in the channel. Space
            // actual starts, including across a rapid off/on transition.
            if let Some(start) = last_start
                && let Some(delay) = MIN_INTERVAL.checked_sub(start.elapsed())
            {
                std::thread::sleep(delay);
            }
            // Claim only demand still current after the wait. Once claimed,
            // an in-flight call may finish, but its reply keeps its generation.
            let generation = requests.swap(0, Ordering::AcqRel);
            if generation == 0 {
                return None;
            }
            last_start = Some(Instant::now());
            Some((generation, read()))
        });
        Self { pending, poller }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.pending.store(0, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Client {
    pub(super) enabled: bool,
    worker: Option<Worker>,
    generation: u64,
    last: Option<Instant>,
}

impl Client {
    pub(super) fn reset(&mut self) {
        if self.last.take().is_some()
            && let Some(worker) = &self.worker
        {
            worker.pending.store(0, Ordering::Release);
        }
    }

    pub(super) fn sample(
        &mut self,
        cadence: Duration,
        stale_after: Duration,
    ) -> Option<MemoryBandwidth> {
        let now = Instant::now();
        let worker = self.worker.get_or_insert_with(|| {
            Worker::spawn(|| {
                match crate::service().call(
                    crate::PIPE_NAME,
                    crate::protocol::MemoryBandwidthOp,
                    Duration::from_secs(2),
                ) {
                    Ok(Some(frame)) => frame.unwrap_or_default(),
                    _ => MemoryBandwidth {
                        state: SensorState::ServiceUnavailable,
                        ..Default::default()
                    },
                }
            })
        });
        // Requests follow the sampler, including pause and background throttling.
        if self.last.is_none() {
            self.generation = self.generation.wrapping_add(1).max(1);
        }
        if self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= MIN_INTERVAL)
        {
            worker.pending.store(self.generation, Ordering::Release);
            worker.poller.trigger();
            self.last = Some(now);
        }
        worker
            .poller
            .poll_latest()
            .filter(|s| {
                s.value.0 == self.generation && s.received.elapsed() <= stale_after.max(cadence) * 3
            })
            .map(|s| s.value.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{MemoryBandwidthOp, Operation, Reply, RpcOperation};
    use crate::sensors::{SensorClient, tests::empty_snapshot};
    use argus_core::hardware::CpuSensors;
    use std::sync::mpsc;

    const TIMEOUT: Duration = Duration::from_secs(3);

    fn controlled_client() -> (Client, mpsc::Receiver<Instant>, mpsc::Sender<()>) {
        let (started, calls) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut read = 0;
        let worker = Worker::spawn(move || {
            let _ = started.send(Instant::now());
            let _ = gate.recv_timeout(TIMEOUT);
            read += 1;
            MemoryBandwidth {
                state: SensorState::Ready,
                read,
                ..Default::default()
            }
        });
        (
            Client {
                worker: Some(worker),
                ..Default::default()
            },
            calls,
            release,
        )
    }

    #[test]
    fn reset_cancels_a_queued_trigger_while_an_rpc_is_in_flight() {
        let (mut client, calls, release) = controlled_client();
        assert!(client.sample(TIMEOUT, TIMEOUT).is_none());
        calls.recv_timeout(TIMEOUT).unwrap();
        // Simulate another sampler tick while the first call is blocked.
        client.last = Some(Instant::now() - MIN_INTERVAL);
        assert!(client.sample(TIMEOUT, TIMEOUT).is_none());
        let pending = client.worker.as_ref().unwrap().pending.clone();
        assert_ne!(pending.load(Ordering::Acquire), 0);
        client.reset();
        assert_eq!(pending.load(Ordering::Acquire), 0);
        release.send(()).unwrap();
        // Keep the worker alive beyond the next eligible dispatch.
        assert!(matches!(
            calls.recv_timeout(MIN_INTERVAL + Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
    }

    #[test]
    fn quick_reenable_spaces_calls_and_discards_the_previous_reply() {
        let (mut client, calls, release) = controlled_client();
        let before_first = Instant::now();
        assert!(client.sample(TIMEOUT, TIMEOUT).is_none());
        calls.recv_timeout(TIMEOUT).unwrap();
        client.reset();
        assert!(client.sample(TIMEOUT, TIMEOUT).is_none());
        release.send(()).unwrap();
        let second = calls.recv_timeout(TIMEOUT).unwrap();
        assert!(second.duration_since(before_first) >= MIN_INTERVAL);
        // The old reply arrived after re-enable and the new one is still blocked.
        let old = client
            .worker
            .as_mut()
            .unwrap()
            .poller
            .poll_latest()
            .unwrap();
        assert_eq!(old.value.1.read, 1);
        client.last = Some(Instant::now());
        assert!(client.sample(TIMEOUT, TIMEOUT).is_none());
        release.send(()).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(frame) = client.sample(TIMEOUT, TIMEOUT) {
                assert_eq!(frame.read, 2);
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    #[test]
    fn shutdown_closes_an_unused_bandwidth_slot_and_stops_an_existing_reader() {
        let mut cold = SensorMonitor::disabled();
        cold.bandwidth = Default::default();
        cold.shutdown();
        assert!(matches!(cold.bandwidth.get(), Some(None)));
        assert!(cold.bandwidth().is_none());

        let mut warm = SensorMonitor::disabled();
        warm.bandwidth = Some(Reader::spawn(
            "test-imc",
            crate::snapshot::tests::POLICY,
            || crate::snapshot::tests::Callback(MemoryBandwidth::default),
        ))
        .into();
        assert!(warm.bandwidth().is_some());
        warm.shutdown();
        assert!(warm.bandwidth().is_none());
    }

    fn machine(vendor: &str, family: u32, model: u32, sockets: u32) -> Hardware {
        let mut hw = Hardware::default();
        let cpu = std::sync::Arc::make_mut(&mut hw.cpu);
        cpu.vendor = vendor.into();
        cpu.family = family;
        cpu.model = model;
        cpu.sockets = sockets;
        hw
    }

    #[test]
    fn bandwidth_visibility_uses_the_reader_layouts_without_opening_a_device() {
        let supported = SensorClient::memory_bandwidth_supported;
        assert!(!supported(&Hardware::default()));
        assert!(!supported(&machine("Other", 6, 0xb7, 1)));
        assert!(!supported(&machine("GenuineIntel", 6, 0x55, 1)));
        assert!(!supported(&machine("GenuineIntel", 6, 0xb7, 2)));
        assert!(!supported(&machine("GenuineIntel", 15, 0x3c, 1)));
        assert!(!supported(&machine("AuthenticAMD", 0x19, 0x61, 1)));
        assert!(supported(&machine("GenuineIntel", 6, 0x3c, 1)));
        let mut intel = machine("GenuineIntel", 6, 0xb7, 1);
        for state in [
            SensorState::Pending,
            SensorState::DriverUnavailable,
            SensorState::NoData,
        ] {
            intel.cpu_sensors = Some(CpuSensors {
                state,
                ..Default::default()
            });
            assert!(supported(&intel));
        }
        intel.memory_bandwidth = Some(MemoryBandwidth {
            state: SensorState::Unsupported,
            ..Default::default()
        });
        assert!(!supported(&intel));
        let mut amd = machine("AuthenticAMD", 0x19, 0x21, 1);
        assert!(supported(&amd));
        amd.cpu_sensors = Some(CpuSensors {
            smu_table_version: Some(0x380905),
            ..Default::default()
        });
        assert!(supported(&amd));
        amd.cpu_sensors.as_mut().unwrap().smu_table_version = Some(0x400005);
        assert!(!supported(&amd));
        amd.cpu_sensors = Some(CpuSensors {
            smu_state: Some(SmuState::UnsupportedTable),
            ..Default::default()
        });
        assert!(!supported(&amd));
    }

    #[test]
    fn bandwidth_operation_takes_no_register_arguments() {
        assert!(
            serde_json::from_str::<Operation>(r#"{"op":"memoryBandwidthSnapshot","offset":0}"#)
                .is_err()
        );
        assert!(MemoryBandwidthOp.into_operation().validate().is_ok());
        assert!(SensorMonitor::disabled().bandwidth().is_none());
        let value = MemoryBandwidth {
            state: SensorState::Ready,
            read: 10,
            write: 20,
            total: 30,
        };
        let wire = serde_json::to_vec(&Reply::MemoryBandwidth(Some(value))).unwrap();
        assert_eq!(
            MemoryBandwidthOp::parse_reply(serde_json::from_slice(&wire).unwrap()).unwrap(),
            Some(value)
        );
    }

    #[test]
    fn bandwidth_requires_both_switches_and_a_capable_broker() {
        let mut client = SensorClient::with_reader(|| CpuSensors {
            state: SensorState::Ready,
            memory_bandwidth_available: true,
            ..Default::default()
        });
        let (send, calls) = mpsc::channel();
        client.bandwidth.worker = Some(Worker::spawn(move || {
            send.send(()).unwrap();
            MemoryBandwidth {
                state: SensorState::Ready,
                read: 64,
                ..Default::default()
            }
        }));
        let mut snapshot = empty_snapshot();
        snapshot.hardware = machine("GenuineIntel", 6, 0xb7, 1);
        let tick = Duration::from_secs(1);
        let mut sample = |client: &mut SensorClient, enabled| {
            client.enrich(&mut snapshot, enabled, tick, tick);
            snapshot.hardware.memory_bandwidth
        };
        assert!(sample(&mut client, true).is_none());
        client.set_memory_bandwidth(true);
        assert!(sample(&mut client, false).is_none());
        assert!(calls.try_recv().is_err());
        // The cadence worker can coalesce disable and re-enable. If the first
        // CPU frame was cleared, the next one is due a full tick later.
        let deadline = Instant::now() + TIMEOUT;
        while sample(&mut client, true).is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(calls.try_iter().count(), 1);
        client.set_memory_bandwidth(false);
        assert!(sample(&mut client, true).is_none());
        assert!(client.bandwidth.last.is_none());
        let mut old = SensorClient::with_reader(|| CpuSensors {
            state: SensorState::Ready,
            ..Default::default()
        });
        let legacy: CpuSensors =
            serde_json::from_str(r#"{"state":"ready","memorySnapshotAvailable":false}"#).unwrap();
        assert!(!legacy.memory_bandwidth_available);
        *old.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            value: std::sync::Arc::new(legacy),
            received: Instant::now(),
        });
        old.set_memory_bandwidth(true);
        assert!(sample(&mut old, true).is_none());
        assert!(old.bandwidth.worker.is_none());
    }

    #[test]
    fn bandwidth_saved_preference_does_not_poll_unsupported_cpus() {
        let mut client = SensorClient::with_reader(|| CpuSensors {
            state: SensorState::Ready,
            memory_bandwidth_available: true,
            ..Default::default()
        });
        let tick = Duration::from_secs(1);
        client.set_memory_bandwidth(true);
        let mut snapshot = empty_snapshot();
        snapshot.hardware = machine("GenuineIntel", 6, 0x55, 1);
        let deadline = Instant::now() + tick;
        loop {
            client.enrich(&mut snapshot, true, tick, tick);
            if snapshot
                .hardware
                .cpu_sensors
                .as_ref()
                .is_some_and(|s| s.memory_bandwidth_available)
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(client.bandwidth.worker.is_none());
        assert!(snapshot.hardware.memory_bandwidth.is_none());
    }
}
