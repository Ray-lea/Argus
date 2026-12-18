//! On-demand traffic samples. The ordinary DIMM polling path never opens this reader.
use super::{HostSnapshotPoller, SensorMonitor, cpu};
use crate::snapshot::{Policy, Reader};
use argus_core::hardware::{Hardware, MemoryBandwidth, SensorState, SmuState};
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
        let reader = self.bandwidth.as_ref()?.get_or_init(|| {
            Reader::spawn(
                "argus-imc",
                Policy {
                    period: Duration::from_millis(400),
                    max_age: Duration::from_millis(400),
                    // The host may request just one sample every 30 s in the tray.
                    idle: super::COUNTER_GAP,
                },
                cpu::memory::bandwidth::Source::default,
            )
        });
        reader.snapshot().as_deref().copied()
    }
}

#[derive(Default)]
pub(super) struct Client {
    pub(super) enabled: bool,
    worker: Option<HostSnapshotPoller<MemoryBandwidth>>,
    since: Option<Instant>,
    last: Option<Instant>,
}

impl Client {
    pub(super) fn reset(&mut self) {
        self.since = None;
        self.last = None;
    }

    pub(super) fn sample(
        &mut self,
        cadence: Duration,
        stale_after: Duration,
    ) -> Option<MemoryBandwidth> {
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        let worker = self.worker.get_or_insert_with(|| {
            HostSnapshotPoller::spawn_triggered("argus-imc-client", || {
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
        if self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_millis(450))
        {
            worker.trigger();
            self.last = Some(now);
        }
        worker
            .poll_latest()
            .filter(|s| s.received >= since && s.received.elapsed() <= stale_after.max(cadence) * 3)
            .map(|s| s.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{MemoryBandwidthOp, Operation, Reply, RpcOperation};
    use crate::sensors::{SensorClient, tests::empty_snapshot};
    use argus_core::hardware::CpuSensors;
    use std::sync::mpsc;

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
        client.bandwidth.worker =
            Some(HostSnapshotPoller::spawn_triggered("test-imc", move || {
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
        let deadline = Instant::now() + tick;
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
