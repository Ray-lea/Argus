//! Leased sensor reader in the SYSTEM service, and a nonblocking GUI client.
//! IPC accepts only a snapshot request, never an address, module, or write.

#[cfg(any(target_arch = "x86_64", test))]
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
mod cpu;
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub(crate) mod guard;
mod memory;
#[cfg(any(target_arch = "aarch64", test))]
mod soc;

#[cfg(any(target_arch = "x86_64", test))]
pub(crate) use cpu::smu_sample::{sample as sample_smu_table, with_candidates};

#[cfg(not(any(target_arch = "x86_64", test)))]
pub(crate) fn sample_smu_table(
    _readings: impl Fn(Instant, Duration) -> Option<(Instant, CpuSensors)>,
) -> argus_core::hardware::SmuTableSample {
    argus_core::hardware::SmuTableSample {
        state: argus_core::hardware::SmuSampleState::NotNeeded,
        ..Default::default()
    }
}

#[cfg(not(any(target_arch = "x86_64", test)))]
pub(crate) fn with_candidates(
    sample: argus_core::hardware::SmuTableSample,
) -> argus_core::hardware::SmuTableSample {
    sample
}

use crate::poller::HostSnapshotPoller;
use argus_core::hardware::{CpuSensors, SensorState, UnsupportedCpu};
use std::sync::Arc;
#[cfg(test)]
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// An unavailable sensor frame in a shape every producer agrees on. On ARM64
/// the sensor backend is always the ACPI thermal-zone reader, so even an
/// unavailable frame keeps that source instead of falling back to MSR.
#[cfg(target_arch = "aarch64")]
fn unavailable_sensors(state: SensorState) -> CpuSensors {
    CpuSensors {
        package_source: Some(argus_core::hardware::CpuSensorSource::Acpi),
        ..CpuSensors::unavailable(state)
    }
}

#[cfg(not(target_arch = "aarch64"))]
fn unavailable_sensors(state: SensorState) -> CpuSensors {
    CpuSensors::unavailable(state)
}

/// Why the processor's readers could not open. Kept above the x64-only PawnIO
/// modules so ARM64 and other targets can report unsupported/error states
/// without compiling those modules or embedding their signed binaries.
#[cfg_attr(
    not(any(target_arch = "x86_64", target_arch = "aarch64")),
    allow(dead_code)
)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Closed {
    state: SensorState,
    unsupported: Option<UnsupportedCpu>,
}

impl Closed {
    pub fn frame(self) -> CpuSensors {
        CpuSensors {
            unsupported_cpu: self.unsupported,
            ..unavailable_sensors(self.state)
        }
    }
}

impl From<SensorState> for Closed {
    fn from(state: SensorState) -> Self {
        Self {
            state,
            unsupported: None,
        }
    }
}

impl From<UnsupportedCpu> for Closed {
    fn from(reason: UnsupportedCpu) -> Self {
        Self {
            state: SensorState::Unsupported,
            unsupported: Some(reason),
        }
    }
}

/// The longest the host goes between sensor requests: its slowest sampling
/// cadence, 30 s in the tray or minimized (`BACKGROUND_INTERVALS` in
/// argus-app, whose tests hold it to this limit).
pub const MAX_SENSOR_POLL: Duration = Duration::from_secs(30);

/// How long a counter baseline (energy, APERF/MPERF, GT activity) stays
/// usable: a missed request at the slowest host cadence, plus the jitter of
/// the request itself. Longer gaps rebuild the baseline, as after sleep.
pub(crate) const COUNTER_GAP: Duration = Duration::from_secs(MAX_SENSOR_POLL.as_secs() * 2 + 5);

/// The lease keeps the readers, and so their counter baselines, for as long
/// as a baseline is usable. A shorter lease closed them between two requests
/// at a 30 s background cadence: every frame was a first sample, without
/// package or core power, and so was the first frame back in the window.
const POLICY: crate::snapshot::Policy = crate::snapshot::Policy {
    period: Duration::from_millis(500),
    max_age: Duration::from_secs(3),
    idle: COUNTER_GAP,
};

/// How long `SensorMonitor::snapshot` waits for a freshly triggered per-core
/// reader alongside `package`. Exceeds `intel_threads`' parallel wait so slow
/// background cadences (> `POLICY.max_age`) deliver complete per-core frames,
/// while an already-stalled reader (`Trigger::Busy`) is skipped without waiting.
const DETAIL_WAIT: Duration = Duration::from_millis(250);

pub(crate) struct SensorMonitor {
    memory:
        Option<std::sync::OnceLock<crate::snapshot::Reader<argus_core::hardware::MemorySensors>>>,
    reader: crate::snapshot::Reader<CpuSensors>,
    package: Option<crate::snapshot::Reader<CpuSensors>>,
}

impl SensorMonitor {
    pub fn spawn() -> Self {
        Self {
            memory: Some(Default::default()),
            reader: crate::snapshot::Reader::spawn(
                "argus-service-sensors",
                POLICY,
                NativeSource::default,
            ),
            package: {
                #[cfg(target_arch = "x86_64")]
                {
                    cpu::CpuReader::supports_package_reader().then(|| {
                        crate::snapshot::Reader::spawn("argus-service-package", POLICY, || {
                            NativeSource {
                                package_only: true,
                                ..Default::default()
                            }
                        })
                    })
                }
                #[cfg(not(target_arch = "x86_64"))]
                {
                    None
                }
            },
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self {
            memory: None,
            reader: crate::snapshot::Reader::disabled(POLICY),
            package: None,
        }
    }

    pub fn snapshot(&self) -> CpuSensors {
        self.snapshot_with_wait(DETAIL_WAIT)
    }

    fn snapshot_with_wait(&self, detail_wait: Duration) -> CpuSensors {
        if let Some(package) = &self.package {
            let detail = match self.reader.trigger_or_cached() {
                crate::snapshot::Trigger::Cached(frame) => {
                    return combine_package(package.snapshot(), Some(frame));
                }
                crate::snapshot::Trigger::Triggered => {
                    let deadline = Instant::now() + detail_wait;
                    let pkg = package.snapshot();
                    let detail = self
                        .reader
                        .wait_for(deadline.saturating_duration_since(Instant::now()));
                    return combine_package(pkg, detail);
                }
                crate::snapshot::Trigger::Busy => None,
            };
            return combine_package(package.snapshot(), detail);
        }
        self.reader
            .snapshot()
            .map(|frame| (*frame).clone())
            .unwrap_or_else(|| unavailable_sensors(SensorState::Pending))
    }

    pub fn table_reference(
        &self,
        at: Instant,
        tolerance: Duration,
    ) -> Option<(Instant, CpuSensors)> {
        let (completed, frame) = self.reader.near(at, tolerance)?;
        Some((completed, (*frame).clone()))
    }

    pub fn shutdown(&self) {
        if let Some(worker) = self.memory.as_ref().and_then(|slot| slot.get()) {
            worker.stop();
        }
        self.reader.stop();
        if let Some(package) = &self.package {
            package.stop();
        }
    }

    #[cfg(test)]
    pub(crate) fn with_reader(read: impl FnMut() -> CpuSensors + Send + 'static) -> Self {
        Self {
            memory: None,
            reader: crate::snapshot::Reader::spawn(
                "sensor-test",
                crate::snapshot::tests::POLICY,
                move || crate::snapshot::tests::Callback(read),
            ),
            package: None,
        }
    }
}

/// The dedicated Intel reader owns these fields; delayed per-core data must not
/// replace current package readings or resurrect an unavailable package metric.
fn combine_package(
    package: Option<Arc<CpuSensors>>,
    detail: Option<Arc<CpuSensors>>,
) -> CpuSensors {
    use argus_core::hardware::CpuMetricKind as Kind;
    let Some(package) = package else {
        return detail
            .map(|frame| (*frame).clone())
            .unwrap_or_else(|| unavailable_sensors(SensorState::Pending));
    };
    if package.state != SensorState::Ready {
        return detail
            .filter(|frame| frame.state == SensorState::Ready)
            .map(|frame| (*frame).clone())
            .unwrap_or_else(|| (*package).clone());
    }
    let mut frame = detail
        .filter(|frame| frame.state == SensorState::Ready)
        .map(|frame| (*frame).clone())
        .unwrap_or_else(|| unavailable_sensors(SensorState::Pending));
    frame.state = SensorState::Ready;
    frame.package_celsius = package.package_celsius;
    frame.package_source = package.package_source;
    frame.socket_celsius.clone_from(&package.socket_celsius);
    frame.package_watts = package.package_watts;
    frame.core_vid = frame.core_vid.or(package.core_vid);
    frame.limits = package.limits.clone();
    if frame.core_temperatures.is_empty() {
        frame.core_temperatures = package.core_temperatures.clone();
    }
    frame.metrics.retain(|metric| {
        !matches!(
            metric.kind,
            Kind::BusMhz
                | Kind::ThermalLimitCelsius
                | Kind::CriticalTripCelsius
                | Kind::Pl1Watts
                | Kind::Pl2Watts
                | Kind::Pl1Seconds
                | Kind::Pl2Seconds
                | Kind::TdpWatts
                | Kind::RingMhz
                | Kind::RingMinMhz
                | Kind::RingMaxMhz
                | Kind::RingMultiplier
                | Kind::CoresWatts
                | Kind::GraphicsWatts
                | Kind::MemoryWatts
                | Kind::PlatformWatts
        )
    });
    frame.metrics.extend(package.metrics.iter().cloned());
    frame
}

#[derive(Default)]
struct NativeSource {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    attempt: Option<Instant>,
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    closed: Closed,
    #[cfg(target_arch = "x86_64")]
    reader: Option<cpu::CpuReader>,
    #[cfg(target_arch = "x86_64")]
    driver_version: Option<u32>,
    #[cfg(target_arch = "x86_64")]
    package_only: bool,
    #[cfg(target_arch = "x86_64")]
    affinity: Option<cpu::Affinity>,
    #[cfg(target_arch = "aarch64")]
    reader: Option<soc::QcomReader>,
    /// Runtime-low-PSV blacklist. Kept across `idle()` so destroying the
    /// reader after a 65-second lease never re-enables a dangerous zone.
    #[cfg(target_arch = "aarch64")]
    blocked: soc::BlockedZones,
}

#[cfg(target_arch = "x86_64")]
impl crate::snapshot::Source for NativeSource {
    type Value = CpuSensors;
    fn read(&mut self) -> CpuSensors {
        if self.package_only && self.affinity.is_none() {
            self.affinity = cpu::Affinity::set(0, 0);
            if self.affinity.is_none() {
                return unavailable_sensors(SensorState::NoData);
            }
        }
        let version = if self.reader.is_none() {
            crate::driver::device_version()
        } else {
            self.driver_version
        };
        if self.reader.is_none()
            && (version != self.driver_version
                || self
                    .attempt
                    .is_none_or(|at| at.elapsed() >= Duration::from_secs(30)))
        {
            self.driver_version = version;
            self.attempt = Some(Instant::now());
            let opened = if self.package_only {
                cpu::CpuReader::open_package()
            } else {
                cpu::CpuReader::open()
            };
            match opened {
                Ok(reader) => self.reader = Some(reader),
                Err(closed) => self.closed = closed,
            }
        }
        self.reader
            .as_mut()
            .map(|reader| {
                if self.package_only {
                    reader.sample_package()
                } else {
                    reader.sample()
                }
            })
            .unwrap_or_else(|| self.closed.frame())
    }
    fn idle(&mut self) {
        self.reader = None;
        self.attempt = None;
        self.driver_version = None;
        self.closed = Closed::default();
        self.affinity = None;
    }
}

/// ARM64 processors have no PawnIO module. The service reads the verified
/// Qualcomm ACPI thermal zones instead; missing per-core and voltage fields
/// stay absent rather than being filled with defaults.
#[cfg(target_arch = "aarch64")]
impl crate::snapshot::Source for NativeSource {
    type Value = CpuSensors;
    fn read(&mut self) -> CpuSensors {
        if self.reader.is_none()
            && self
                .attempt
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(30))
        {
            self.attempt = Some(Instant::now());
            match soc::QcomReader::open(self.blocked.clone()) {
                Ok(reader) => {
                    self.reader = Some(reader);
                    self.closed = Closed::default();
                }
                Err(closed) => self.closed = closed,
            }
        }
        self.reader
            .as_mut()
            .map(soc::QcomReader::sample)
            .unwrap_or_else(|| self.closed.frame())
    }
    fn idle(&mut self) {
        self.reader = None;
        self.attempt = None;
        self.closed = Closed::default();
        // `blocked` intentionally survives the lease.
    }
}

/// Any other Windows architecture has no kernel sensor backend yet. Avoid
/// borrowing x64 PawnIO or ARM64 QcomReader items that are not compiled there.
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
impl crate::snapshot::Source for NativeSource {
    type Value = CpuSensors;
    fn read(&mut self) -> CpuSensors {
        unavailable_sensors(SensorState::Unsupported)
    }
    fn idle(&mut self) {}
}

/// The sampled error alone ("device not found") cannot tell a stopped,
/// removed or disabled PawnIO apart, so each entry into a driver failure logs
/// one read-only snapshot of the driver service and its PnP device. Only a
/// ready frame re-arms it; pending or retried failures never repeat it.
#[derive(Default)]
struct DriverReport {
    logged: bool,
}

impl DriverReport {
    fn should_log(&mut self, state: SensorState) -> bool {
        match state {
            SensorState::DriverUnavailable | SensorState::ModuleRejected => {
                !std::mem::replace(&mut self.logged, true)
            }
            SensorState::Ready => {
                self.logged = false;
                false
            }
            _ => false,
        }
    }
}

pub struct SensorClient {
    memory: memory::Client,
    poller: HostSnapshotPoller<Arc<CpuSensors>>,
    support: argus_core::hardware::SupportLog,
    /// When the poll cadence was last sent, and which.
    last: Option<(Instant, Duration)>,
}

impl SensorClient {
    pub fn spawn() -> Self {
        let mut diagnostics = crate::pipe::Probe::default();
        let mut driver_report = DriverReport::default();
        Self::with_reader(move || {
            let reply = crate::util::stage(
                "sensor snapshot request",
                crate::service().call_with_pid(
                    crate::PIPE_NAME,
                    crate::protocol::SensorSnapshotOp,
                    Duration::from_secs(2),
                ),
            );
            match reply {
                Ok(Some((pid, frame))) => {
                    if !matches!(frame.state, SensorState::Ready | SensorState::Pending)
                        || frame.integrated_gpu.as_ref().is_some_and(|g| {
                            !matches!(g.state, SensorState::Ready | SensorState::Pending)
                                || (g.state == SensorState::Ready
                                    && (g.temperature_celsius.is_none()
                                        || g.clock_mhz.is_none()
                                        || g.vid_volts.is_none()
                                        || g.memory_clock_mhz.is_none()
                                        || g.limits.is_empty()))
                        })
                    {
                        argus_core::diagnostics::warn(
                            "kernel sensors unavailable",
                            format!(
                                "state={:?}; integrated_gpu={:?}",
                                frame.state,
                                frame.integrated_gpu.as_ref().map(|g| g.state)
                            ),
                        );
                        diagnostics.collect(pid);
                    }
                    if driver_report.should_log(frame.state) {
                        argus_core::diagnostics::warn(
                            "kernel sensor driver status",
                            crate::driver::diagnostic_status(),
                        );
                    }
                    *frame
                }
                Ok(None) => {
                    argus_core::diagnostics::warn(
                        "kernel sensors unavailable",
                        "no running, authorized service",
                    );
                    unavailable_sensors(SensorState::ServiceUnavailable)
                }
                Err(_) => unavailable_sensors(SensorState::ServiceUnavailable),
            }
        })
    }

    fn with_reader(mut read: impl FnMut() -> CpuSensors + Send + 'static) -> Self {
        Self {
            memory: Default::default(),
            poller: HostSnapshotPoller::spawn_cadence("argus-sensor-client", move || {
                Arc::new(read())
            }),
            support: Default::default(),
            last: None,
        }
    }

    pub fn disable(&mut self) {
        self.memory.reset();
        if self.last.take().is_some() {
            let _ = self.poller.set_cadence(None);
        }
        self.poller.clear_last();
    }

    /// `cadence` is how often the host samples now, which the poll follows;
    /// `stale_after` is how old the last frame may be by now, the slower
    /// background cadence on the first sample back in the window. Polling at
    /// the background cadence until the next sample left that one without a
    /// frame young enough to show.
    pub fn enrich(
        &mut self,
        snapshot: &mut argus_core::Snapshot,
        enabled: bool,
        cadence: Duration,
        stale_after: Duration,
    ) {
        snapshot.hardware.memory_sensors = None;
        if !enabled {
            self.disable();
            snapshot.hardware.cpu_sensors = None;
            return;
        }
        let cadence = cadence.max(Duration::from_millis(500));
        // A changed cadence goes out at once: the window coming back polls now.
        if self
            .last
            .is_none_or(|(at, sent)| sent != cadence || at.elapsed() >= Duration::from_millis(500))
            && self.poller.set_cadence(Some(cadence))
        {
            self.last = Some((Instant::now(), cadence));
        }
        snapshot.hardware.cpu_sensors = Some(
            self.poller
                .poll_latest()
                .filter(|c| c.received.elapsed() < stale_after.max(Duration::from_secs(1)) * 3)
                .map(|c| (*c.value).clone())
                .unwrap_or_else(|| unavailable_sensors(SensorState::Pending)),
        );
        if snapshot
            .hardware
            .cpu_sensors
            .as_ref()
            .is_some_and(|c| c.state == SensorState::Ready && c.memory_snapshot_available)
        {
            snapshot.hardware.memory_sensors = self.memory.sample(stale_after);
        } else {
            self.memory.reset();
        }
        // Here rather than in the service: its own log is fetched only when
        // the sensors fail, and these are ones that read.
        self.support.note(&snapshot.hardware);
        if snapshot.hardware.power.package.is_none() {
            snapshot.hardware.power.package = snapshot
                .hardware
                .cpu_sensors
                .as_ref()
                .and_then(|s| s.package_watts);
        }
        snapshot.hardware.supplement_cpu_clocks();
        if let Some(frame) = &mut snapshot.hardware.cpu_sensors {
            use argus_core::hardware::CpuMetricKind;
            for (target, kind) in [
                (
                    &mut snapshot.hardware.power.cores,
                    CpuMetricKind::CoresWatts,
                ),
                (
                    &mut snapshot.hardware.power.graphics,
                    CpuMetricKind::GraphicsWatts,
                ),
                (
                    &mut snapshot.hardware.power.memory,
                    CpuMetricKind::MemoryWatts,
                ),
            ] {
                if target.is_none() {
                    *target = frame.value(kind);
                }
            }
            for core in &mut frame.cores {
                let mut count = 0u32;
                let (mut c1_sum, mut c1_ok) = (0.0f32, true);
                let (mut c2_sum, mut c2_ok) = (0.0f32, true);
                let (mut c3_sum, mut c3_ok) = (0.0f32, true);
                for (index, thread) in snapshot.hardware.cpu.threads.iter().enumerate() {
                    if thread.core != core.core {
                        continue;
                    }
                    count += 1;
                    let sample = snapshot.hardware.cpu_idle.get(index);
                    match sample.and_then(|s| s.c1) {
                        Some(v) => c1_sum += v,
                        None => c1_ok = false,
                    }
                    match sample.and_then(|s| s.c2) {
                        Some(v) => c2_sum += v,
                        None => c2_ok = false,
                    }
                    match sample.and_then(|s| s.c3) {
                        Some(v) => c3_sum += v,
                        None => c3_ok = false,
                    }
                }
                let avg = |sum: f32, ok: bool| (count > 0 && ok).then_some(sum / count as f32);
                core.os_c1_percent = avg(c1_sum, c1_ok);
                core.os_c2_percent = avg(c2_sum, c2_ok);
                core.os_c3_percent = avg(c3_sum, c3_ok);
                if core.clock_mhz.is_none() {
                    core.clock_mhz = snapshot
                        .hardware
                        .cpu
                        .thread_index(core.group, core.processor)
                        .and_then(|i| snapshot.hardware.core_mhz.get(i))
                        .copied()
                        .filter(|mhz| *mhz > 0)
                        .map(|mhz| mhz as f32);
                    core.clock_from_windows = core.clock_mhz.is_some();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::snapshot::tests::{Callback, PATIENCE, POLICY};

    const SECOND: Duration = Duration::from_secs(1);

    #[cfg(target_arch = "aarch64")]
    #[test]
    fn native_source_idle_keeps_runtime_blocked_zones() {
        use crate::snapshot::Source as _;
        let mut source = NativeSource::default();
        assert!(source.blocked.insert(r"ACPI\QCOM0C5A\1_0"));
        source.idle();
        assert!(source.blocked.contains(r"ACPI\QCOM0C5A\1_0"));
        source.idle();
        assert!(source.blocked.contains(r"ACPI\QCOM0C5A\1_0"));
    }

    pub(super) fn empty_snapshot() -> argus_core::Snapshot {
        argus_core::Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![],
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        }
    }

    #[test]
    fn the_window_coming_back_shows_the_background_frame_and_polls_at_once() {
        let (read, reads) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let mut polls = 0;
        let mut client = SensorClient::with_reader(move || {
            polls += 1;
            let _ = read.send(());
            // The poll for the window coming back leaves the cache alone
            // until the test has read it.
            if polls == 2 {
                let _ = gate.recv_timeout(PATIENCE);
            }
            CpuSensors {
                state: SensorState::Ready,
                package_watts: Some(13.0),
                ..Default::default()
            }
        });
        client.enrich(
            &mut empty_snapshot(),
            true,
            MAX_SENSOR_POLL,
            MAX_SENSOR_POLL,
        );
        reads.recv_timeout(PATIENCE).unwrap();
        let deadline = Instant::now() + PATIENCE;
        while client.poller.cache().lock().unwrap().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        // The last background poll was 10 s before the window came back.
        client
            .poller
            .cache()
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .received = Instant::now() - 10 * SECOND;
        // The first sample back runs at the shown cadence, and its frames
        // may be as old as the background cadence allows.
        let mut snapshot = empty_snapshot();
        client.enrich(
            &mut snapshot,
            true,
            MAX_SENSOR_POLL - SECOND,
            MAX_SENSOR_POLL,
        );
        assert_eq!(snapshot.hardware.power.package, Some(13.0));
        // The poll comes at once, not after either cadence, so the next
        // sample has a fresh frame.
        reads.recv_timeout(MAX_SENSOR_POLL / 2).unwrap();
        release.send(()).unwrap();
    }

    #[test]
    fn slow_per_core_reads_do_not_delay_fresh_package_data() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut monitor = SensorMonitor::with_reader(move || {
            let _ = entered.send(());
            // Not released in time, the reader ends and the release below fails.
            gate.recv_timeout(PATIENCE).unwrap();
            CpuSensors::unavailable(SensorState::NoData)
        });
        let reads = Arc::new(AtomicU32::new(0));
        let count = reads.clone();
        monitor.package = Some(crate::snapshot::Reader::spawn(
            "package-test",
            POLICY,
            move || {
                Callback(move || CpuSensors {
                    state: SensorState::Ready,
                    package_celsius: Some(64. + count.fetch_add(1, Ordering::Relaxed) as f32),
                    package_watts: Some(30.),
                    ..Default::default()
                })
            },
        ));
        let first = monitor.snapshot();
        started.recv_timeout(PATIENCE).unwrap();
        // The per-core read is held until released below; package readings
        // keep coming meanwhile.
        let deadline = Instant::now() + PATIENCE;
        let mut last = first.package_celsius;
        while last <= first.package_celsius {
            assert!(Instant::now() < deadline);
            std::thread::sleep(POLICY.period);
            let frame = monitor.snapshot();
            assert_eq!(frame.state, SensorState::Ready);
            last = frame.package_celsius;
        }
        release.send(()).unwrap();
        monitor.reader.stop_and_join();
        monitor.package.as_mut().unwrap().stop_and_join();
        assert_eq!(first.package_watts, Some(30.));
        assert!(reads.load(Ordering::Relaxed) > 1);
    }

    #[test]
    fn slow_cadence_polls_deliver_complete_per_core_frames_with_package_data() {
        use argus_core::hardware::CpuCoreSensors;
        let mut detail_reads = 0u32;
        let mut monitor = SensorMonitor::with_reader(move || {
            detail_reads += 1;
            CpuSensors {
                state: SensorState::Ready,
                cores: vec![CpuCoreSensors {
                    core: 0,
                    clock_mhz: Some(4000. + detail_reads as f32),
                    ..Default::default()
                }],
                ..Default::default()
            }
        });
        let mut pkg_reads = 0u32;
        monitor.package = Some(crate::snapshot::Reader::spawn(
            "package-slow-cadence",
            POLICY,
            move || {
                Callback(move || {
                    pkg_reads += 1;
                    CpuSensors {
                        state: SensorState::Ready,
                        package_celsius: Some(50. + pkg_reads as f32),
                        package_watts: Some(25.),
                        ..Default::default()
                    }
                })
            },
        ));
        let first = monitor.snapshot_with_wait(PATIENCE);
        assert_eq!(first.state, SensorState::Ready);
        assert_eq!(first.package_celsius, Some(51.));
        assert_eq!(first.cores.len(), 1);
        assert_eq!(first.cores[0].clock_mhz, Some(4001.));

        // Simulate a 5s/30s background interval exceeding POLICY.max_age.
        let gap = POLICY.max_age + Duration::from_secs(2);
        monitor.reader.advance(gap);
        monitor.package.as_ref().unwrap().advance(gap);
        let second = monitor.snapshot_with_wait(PATIENCE);
        assert_eq!(second.state, SensorState::Ready);
        assert_eq!(second.package_celsius, Some(52.));
        assert_eq!(second.cores.len(), 1);
        assert_eq!(second.cores[0].clock_mhz, Some(4002.));

        monitor.reader.stop_and_join();
        monitor.package.as_mut().unwrap().stop_and_join();
    }

    #[test]
    fn package_merge_preserves_core_data_and_replaces_package_metrics() {
        use argus_core::hardware::{CpuCoreSensors, CpuMetricKind as Kind, CpuSensorSource};
        let mut detail = CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(40.),
            socket_celsius: vec![Some(40.), Some(33.)],
            cores: vec![CpuCoreSensors {
                celsius: Some(63.),
                ..Default::default()
            }],
            ..Default::default()
        };
        detail.metric(Kind::Pl1Watts, Some(100.), CpuSensorSource::Msr);
        detail.metric(Kind::AverageMhz, Some(3600.), CpuSensorSource::Msr);
        let mut package = CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(64.),
            package_source: Some(CpuSensorSource::Msr),
            socket_celsius: vec![None, Some(64.)],
            ..Default::default()
        };
        package.metric(Kind::Pl1Watts, Some(80.), CpuSensorSource::Msr);
        package.metric(Kind::CriticalTripCelsius, Some(100.), CpuSensorSource::Msr);
        let frame = combine_package(Some(Arc::new(package)), Some(Arc::new(detail)));
        assert_eq!(frame.package_celsius, Some(64.));
        assert_eq!(frame.package_source, Some(CpuSensorSource::Msr));
        assert_eq!(frame.value(Kind::CriticalTripCelsius), Some(100.));
        assert_eq!(frame.socket_celsius, [None, Some(64.)]);
        assert_eq!(frame.cores[0].celsius, Some(63.));
        assert_eq!(frame.value(Kind::Pl1Watts), Some(80.));
        assert_eq!(
            frame
                .metrics
                .iter()
                .filter(|m| m.kind == Kind::Pl1Watts)
                .count(),
            1
        );
        assert_eq!(frame.value(Kind::AverageMhz), Some(3600.));
        let failure = combine_package(
            Some(Arc::new(CpuSensors::unavailable(
                SensorState::DriverUnavailable,
            ))),
            None,
        );
        assert_eq!(failure.state, SensorState::DriverUnavailable);
        assert!(failure.package_celsius.is_none());
    }

    #[test]
    fn a_concurrent_cache_write_keeps_the_recent_sensor_frame_without_blocking() {
        let mut client = SensorClient::with_reader(CpuSensors::default);
        client.last = Some((Instant::now(), SECOND));
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            received: Instant::now(),
            value: Arc::new(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(68.),
                ..Default::default()
            }),
        });
        let mut snapshot = argus_core::Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![],
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        };
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        let shared = client.poller.cache().clone();
        // Returns while the cache stays locked, so it did not wait for it.
        let guard = shared.lock().unwrap();
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        assert_eq!(
            snapshot
                .hardware
                .cpu_sensors
                .as_ref()
                .unwrap()
                .package_celsius,
            Some(68.)
        );
        client.poller.last_mut().as_mut().unwrap().received =
            Instant::now() - Duration::from_secs(4);
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        assert!(
            snapshot
                .hardware
                .cpu_sensors
                .as_ref()
                .unwrap()
                .package_celsius
                .is_none()
        );
        drop(guard);
        *shared.lock().unwrap() = Some(crate::poller::CachedSnapshot {
            received: Instant::now(),
            value: Arc::new(CpuSensors::unavailable(SensorState::NoData)),
        });
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        assert_eq!(
            snapshot.hardware.cpu_sensors.as_ref().unwrap().state,
            SensorState::NoData
        );
        assert!(
            snapshot
                .hardware
                .cpu_sensors
                .unwrap()
                .package_celsius
                .is_none()
        );
    }

    #[test]
    fn refreshing_sensors_keeps_the_recent_frame_without_waiting_for_hardware() {
        let (release, gate) = mpsc::channel();
        let (entered, started) = mpsc::channel();
        let mut count = 0;
        let mut monitor = SensorMonitor::with_reader(move || {
            count += 1;
            if count == 2 {
                entered.send(()).unwrap();
                // Not released in time, the reader ends and the release below fails.
                gate.recv_timeout(PATIENCE).unwrap();
            }
            CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(62.0),
                ..Default::default()
            }
        });
        assert_eq!(monitor.snapshot().state, SensorState::Ready);
        std::thread::sleep(POLICY.period * 2);
        assert_eq!(monitor.snapshot().state, SensorState::Ready);
        started.recv_timeout(PATIENCE).unwrap();
        // The refresh is held until released below: this does not wait for it.
        let frame = monitor.snapshot();
        release.send(()).unwrap();
        monitor.reader.stop_and_join();
        assert_eq!(frame.state, SensorState::Ready);
    }

    #[test]
    fn backend_sensor_failure_is_reported_instead_of_retaining_a_ready_frame() {
        let mut monitor =
            SensorMonitor::with_reader(|| CpuSensors::unavailable(SensorState::NoData));
        assert_eq!(monitor.snapshot().state, SensorState::NoData);
        monitor.reader.stop_and_join();
    }

    #[test]
    fn unavailable_frames_keep_the_acpi_source_on_arm64() {
        use argus_core::hardware::CpuSensorSource;
        let expected = if cfg!(target_arch = "aarch64") {
            Some(CpuSensorSource::Acpi)
        } else {
            None
        };
        for state in [
            SensorState::Pending,
            SensorState::ServiceUnavailable,
            SensorState::DriverUnavailable,
            SensorState::ModuleRejected,
            SensorState::Unsupported,
            SensorState::NoData,
        ] {
            let frame = unavailable_sensors(state);
            assert_eq!(frame.state, state);
            assert_eq!(frame.package_source, expected, "{state:?}");
        }
        let closed = Closed::from(SensorState::ServiceUnavailable).frame();
        assert_eq!(closed.state, SensorState::ServiceUnavailable);
        assert_eq!(closed.package_source, expected);
        let unsupported = Closed::from(UnsupportedCpu::Family).frame();
        assert_eq!(unsupported.state, SensorState::Unsupported);
        assert_eq!(unsupported.unsupported_cpu, Some(UnsupportedCpu::Family));
        assert_eq!(unsupported.package_source, expected);

        // Cold monitor and client frames go through the same helper.
        let mut monitor = SensorMonitor::disabled();
        let frame = monitor.snapshot();
        assert_eq!(frame.state, SensorState::Pending);
        assert_eq!(frame.package_source, expected);
        let (release, gate) = mpsc::channel::<()>();
        let mut client = SensorClient::with_reader(move || {
            let _ = gate.recv_timeout(PATIENCE);
            unavailable_sensors(SensorState::ServiceUnavailable)
        });
        let mut snapshot = empty_snapshot();
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        let frame = snapshot.hardware.cpu_sensors.as_ref().unwrap();
        assert_eq!(frame.state, SensorState::Pending);
        assert_eq!(frame.package_source, expected);
        // A stale cached frame without a replacement also uses the helper.
        client.last = Some((Instant::now(), SECOND));
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            received: Instant::now() - Duration::from_secs(30),
            value: Arc::new(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(77.0),
                ..Default::default()
            }),
        });
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        let frame = snapshot.hardware.cpu_sensors.as_ref().unwrap();
        assert_eq!(frame.state, SensorState::Pending);
        assert_eq!(frame.package_source, expected);
        release.send(()).unwrap();
        monitor.reader.stop_and_join();
    }

    #[test]
    fn enrich_fills_missing_clocks_and_power_and_keeps_zero_sensor_readings() {
        use argus_core::hardware::{CpuCoreSensors, CpuMetricKind, CpuSensorSource, CpuThread};
        let mut client =
            SensorClient::with_reader(|| CpuSensors::unavailable(SensorState::ServiceUnavailable));
        let mut frame = CpuSensors {
            state: SensorState::Ready,
            package_watts: Some(101.0),
            cores: vec![
                CpuCoreSensors::default(),
                CpuCoreSensors {
                    core: 1,
                    processor: 1,
                    clock_mhz: Some(2500.),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        frame.metric(CpuMetricKind::CoresWatts, Some(0.0), CpuSensorSource::Msr);
        frame.metric(CpuMetricKind::MemoryWatts, Some(2.5), CpuSensorSource::Msr);
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            received: Instant::now(),
            value: Arc::new(frame),
        });
        client.last = Some((Instant::now(), SECOND));
        let mut snapshot = argus_core::Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![],
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        };
        snapshot.hardware.power.package = Some(99.0);
        snapshot.hardware.core_mhz = vec![4200, 0];
        let cpu = Arc::make_mut(&mut snapshot.hardware.cpu);
        cpu.cores = 2;
        cpu.logical = 2;
        cpu.threads = vec![
            CpuThread::default(),
            CpuThread {
                core: 1,
                processor: 1,
                ..Default::default()
            },
        ];
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        assert_eq!(snapshot.hardware.core_mhz, [4200, 2500]);
        assert_eq!(snapshot.hardware.cpu_mhz, Some(3350));
        assert_eq!(snapshot.hardware.power.package, Some(99.0));
        assert_eq!(snapshot.hardware.power.cores, Some(0.0));
        assert_eq!(snapshot.hardware.power.memory, Some(2.5));
        let sensors = snapshot.hardware.cpu_sensors.unwrap();
        assert_eq!(sensors.cores[0].clock_mhz, Some(4200.0));
        assert!(sensors.cores[0].clock_from_windows);
        assert!(!sensors.cores[1].clock_from_windows);
    }
    #[test]
    fn driver_status_is_logged_once_per_failure_until_sensors_recover() {
        let mut report = DriverReport::default();
        assert!(!report.should_log(SensorState::Pending));
        assert!(report.should_log(SensorState::DriverUnavailable));
        assert!(!report.should_log(SensorState::DriverUnavailable));
        // A lease that went idle and is retried is still the same failure.
        assert!(!report.should_log(SensorState::Pending));
        assert!(!report.should_log(SensorState::ModuleRejected));
        assert!(!report.should_log(SensorState::ServiceUnavailable));
        assert!(!report.should_log(SensorState::Ready));
        assert!(report.should_log(SensorState::ModuleRejected));
    }

    #[test]
    fn disconnected_reader_returns_without_driver_access() {
        // Far below what a cold request waits for a reader.
        let started = Instant::now();
        let frame = SensorMonitor::disabled().snapshot();
        assert_eq!(frame.state, SensorState::Pending);
        assert_eq!(
            frame.package_source,
            if cfg!(target_arch = "aarch64") {
                Some(argus_core::hardware::CpuSensorSource::Acpi)
            } else {
                None
            }
        );
        assert!(started.elapsed() < PATIENCE / 2);
    }

    #[test]
    fn package_combination_keeps_package_vid_until_per_core_detail_arrives() {
        let package = Arc::new(CpuSensors {
            state: SensorState::Ready,
            package_celsius: Some(58.0),
            core_vid: Some(1.12),
            ..Default::default()
        });
        let initial = combine_package(Some(package.clone()), None);
        assert_eq!(initial.core_vid, Some(1.12));

        let detail = Arc::new(CpuSensors {
            state: SensorState::Ready,
            core_vid: Some(1.28),
            ..Default::default()
        });
        let combined = combine_package(Some(package), Some(detail));
        assert_eq!(combined.core_vid, Some(1.28));
    }

    #[test]
    fn disabled_sensors_never_query_and_slow_service_does_not_block_sampling() {
        let (started, entered) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let mut client = SensorClient::with_reader(move || {
            let _ = started.send(());
            // Not released in time, the reader ends and the release below fails.
            gate.recv_timeout(PATIENCE).unwrap();
            CpuSensors::unavailable(SensorState::DriverUnavailable)
        });
        let mut snapshot = argus_core::Snapshot {
            seq: 0,
            timestamp: 0,
            system: Default::default(),
            hardware: Default::default(),
            processes: vec![],
            sessions: Vec::new(),
            leaks: Vec::new(),
            windows: Vec::new(),
            process_network: false,
            local_network: Default::default(),
        };
        client.enrich(&mut snapshot, false, SECOND, SECOND);
        assert!(snapshot.hardware.cpu_sensors.is_none());
        assert!(entered.try_recv().is_err());
        client.enrich(&mut snapshot, true, SECOND, SECOND);
        entered.recv_timeout(PATIENCE).unwrap();
        *client.poller.cache().lock().unwrap() = Some(crate::poller::CachedSnapshot {
            received: Instant::now() - Duration::from_secs(20),
            value: Arc::new(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(77.0),
                ..Default::default()
            }),
        });
        // The service answers only once released below: none of these waits.
        let began = Instant::now();
        for _ in 0..100 {
            client.enrich(&mut snapshot, true, SECOND, SECOND);
        }
        // A short wait in each would not reach the limit of the held read.
        assert!(began.elapsed() < PATIENCE / 4);
        assert!(
            snapshot
                .hardware
                .cpu_sensors
                .unwrap()
                .package_celsius
                .is_none()
        );
        release.send(()).unwrap();
    }
}
