//! Device-level telemetry for the performance view: CPU identity, clocks,
//! temperature and power, memory modules, physical disks, network adapters,
//! GPUs and batteries.

mod battery;
#[cfg(windows)]
mod clock;
mod cpu;
mod disk;
pub mod disk_details;
mod gpu;
mod gpu_details;
mod kernel_sensors;
mod memory;
mod net;
mod npu;
#[cfg(windows)]
mod nvml;
#[cfg(windows)]
mod query;
#[cfg(windows)]
pub(crate) mod registry;
mod sensors;
#[cfg(windows)]
mod smooth_motion;
#[cfg(windows)]
pub mod startup_probe;
mod vendor_gpu;

#[cfg(windows)]
use std::collections::HashSet;
use std::sync::Arc;

#[cfg(windows)]
use crate::gpu_process::GpuAdapters;
use serde::{Deserialize, Serialize};

pub use battery::{BatteryInfo, BatteryStats};
#[cfg(windows)]
pub use cpu::cpu_info;
pub use cpu::{CpuInfo, CpuThread};
pub use disk::{DiskInfo, DiskStats};
pub use gpu::{DirectXInfo, GpuInfo, GpuStats, GpuUtilSource};
pub use gpu_details::{GpuDetails, GpuPolicy, GpuSlowdown};
pub use kernel_sensors::{
    BoardMetric, BoardMetricKind, CcdTemperature, CoreTemperature, CpuCoreSensors, CpuFanReading,
    CpuLimitReason, CpuLimitStatus, CpuMetric, CpuMetricKind, CpuPackageSensors, CpuSensorSource,
    CpuSensors, IntegratedGpuLimit, IntegratedGpuLimitReason, IntegratedGpuSensors, SensorState,
    SmuState,
};
#[cfg(windows)]
pub use memory::memory_info;
pub use memory::{MemoryInfo, MemorySensors, MemorySlot, MemoryTemperature, MemoryTiming};
pub use net::{NicInfo, NicStats};
pub use npu::NpuStats;
pub use sensors::{CpuIdle, CpuPower, MeterPowerOrigin};
#[cfg(windows)]
pub use smooth_motion::smooth_motion_enabled;
pub use vendor_gpu::GpuPowerSource;

/// The adapters the performance page lists and those it leaves out, as
/// `GpuProcessTracker::new` takes them. For diagnostics; the collector reuses
/// its own adapter list.
#[cfg(windows)]
pub fn gpu_adapters() -> GpuAdapters {
    let npus = npu::NpuTracker::new();
    gpu::GpuTracker::new_with_vendor(false, gpu::DirectXTiming::OnEnumeration, &npus.luids())
        .adapters()
}

/// The machine's firmware identity (manufacturer, product and board names),
/// read once for choosing the hardware center's device model. Fields are
/// empty when the firmware keys are unavailable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SystemIdentity {
    pub manufacturer: String,
    pub product: String,
    pub family: String,
    pub board_manufacturer: String,
    pub board_product: String,
}

/// Reads the machine's firmware identity from the ordinary BIOS registry
/// keys. No privileged access is needed.
#[cfg(windows)]
pub fn system_identity() -> SystemIdentity {
    use windows::core::{PCWSTR, w};
    const BIOS_KEY: PCWSTR = w!(r"HARDWARE\DESCRIPTION\System\BIOS");
    let read = |name: PCWSTR| registry::reg_string(BIOS_KEY, name).unwrap_or_default();
    SystemIdentity {
        manufacturer: read(w!("SystemManufacturer")),
        product: read(w!("SystemProductName")),
        family: read(w!("SystemFamily")),
        board_manufacturer: read(w!("BaseBoardManufacturer")),
        board_product: read(w!("BaseBoardProduct")),
    }
}

/// No firmware identity is available off Windows.
#[cfg(not(windows))]
pub fn system_identity() -> SystemIdentity {
    SystemIdentity::default()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Hardware {
    pub cpu: Arc<CpuInfo>,
    /// Overall active clock in MHz, with a complete hybrid sensor frame preferred.
    pub cpu_mhz: Option<u32>,
    /// In CPU thread order, MHz; zero marks an unavailable logical processor.
    pub core_mhz: Vec<u32>,
    /// Logical-thread idle-state residency reported by Windows, not hardware C6/C10.
    pub cpu_idle: Vec<CpuIdle>,
    pub power: CpuPower,
    /// Source and request time for the meter values consumed by history.
    #[serde(skip)]
    pub meter_power_origin: MeterPowerOrigin,
    pub cpu_sensors: Option<CpuSensors>,
    pub memory: Arc<MemoryInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_sensors: Option<Arc<MemorySensors>>,
    pub disks: Vec<DiskStats>,
    pub nics: Vec<NicStats>,
    /// Port-level accounting and totals. Empty until the first interface
    /// table is read; never substitutes a virtual port for the physical total.
    pub topology: crate::network_topology::TopologySnapshot,
    pub gpus: Vec<GpuStats>,
    pub npus: Vec<NpuStats>,
    pub batteries: Vec<BatteryStats>,
}

/// Comet Lake S/H: the Gen9 GT register layout, not the newer Xe layout.
pub fn intel_mchbar_supported(cpu: &CpuInfo) -> bool {
    cpu.vendor == "GenuineIntel" && cpu.family == 6 && cpu.model == 0xa5 && cpu.sockets == 1
}

impl Hardware {
    /// PP1 belongs to the processor graphics, never to a discrete Intel card.
    /// Require a single socket and an unambiguous hardware identity.
    pub fn supplement_integrated_gpu(&mut self) {
        if self.cpu.vendor != "GenuineIntel" || self.cpu.sockets != 1 {
            return;
        }
        let mut matches = self.gpus.iter_mut().filter(|g| g.info.intel_integrated);
        let Some(gpu) = matches.next() else { return };
        if matches.next().is_some() {
            return;
        }
        if gpu.board_power.is_none()
            || matches!(
                gpu.power_source,
                Some(GpuPowerSource::Rapl | GpuPowerSource::RaplMsr)
            )
        {
            let valid = |v: &f32| v.is_finite() && (0.0..=1000.0).contains(v);
            let direct = self
                .cpu_sensors
                .as_ref()
                .filter(|s| s.state == SensorState::Ready)
                .and_then(|s| {
                    s.metrics.iter().find(|m| {
                        m.kind == CpuMetricKind::GraphicsWatts
                            && matches!(m.source, CpuSensorSource::Msr)
                    })
                })
                .map(|m| m.value)
                .filter(valid);
            gpu.board_power = direct.or(self.power.graphics.filter(valid));
            gpu.power_source = gpu.board_power.map(|_| {
                if direct.is_some() {
                    GpuPowerSource::RaplMsr
                } else {
                    GpuPowerSource::Rapl
                }
            });
        }
        if !intel_mchbar_supported(&self.cpu) {
            return;
        }
        gpu.kernel_sensor_supported = true;
        let sensors = self.cpu_sensors.as_ref();
        let data = sensors.and_then(|s| s.integrated_gpu.as_ref());
        gpu.kernel_sensor_state = data.map(|d| d.state).or_else(|| {
            sensors.map(|s| {
                if s.state == SensorState::Ready {
                    SensorState::NoData
                } else {
                    s.state
                }
            })
        });
        if let Some(data) = data.filter(|d| d.state == SensorState::Ready) {
            gpu.integrated_sensors = Some(data.clone());
            gpu.temperature = gpu.temperature.or(data
                .temperature_celsius
                .filter(|v| v.is_finite() && (1.0..=150.0).contains(v)));
            gpu.clock_mhz = gpu.clock_mhz.or(data
                .clock_mhz
                .filter(|v| v.is_finite() && (0.0..=3000.0).contains(v)));
            gpu.memory_clock_mhz = gpu.memory_clock_mhz.or(data
                .memory_clock_mhz
                .filter(|v| v.is_finite() && (1.0..=10000.0).contains(v)));
            gpu.clock_max_mhz = gpu.clock_max_mhz.or(data
                .maximum_clock_mhz
                .filter(|v| v.is_finite() && (1.0..=3000.0).contains(v)));
            gpu.core_vid_mv = data
                .vid_volts
                .filter(|v| v.is_finite() && (0.0..=1.52).contains(v))
                .map(|v| (v * 1000.0).round() as u32);
        }
    }
}

/// LUIDs of GPUs currently showing positive per-process engine activity.
#[cfg(windows)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct BusyGpuSet<'a>(pub(crate) &'a [u64]);

#[cfg(windows)]
impl BusyGpuSet<'_> {
    pub(crate) fn contains(self, luid: u64) -> bool {
        self.0.contains(&luid)
    }
}

#[cfg(windows)]
#[doc(hidden)]
pub struct HardwareTracker {
    cpu: Arc<CpuInfo>,
    sensors: sensors::Sensors,
    memory: Arc<MemoryInfo>,
    disks: disk::DiskTracker,
    nics: net::NicTracker,
    topology: crate::network_topology::TopologyCollector,
    last_topology: crate::network_topology::TopologySnapshot,
    firewall: crate::network_topology::FirewallTracker,
    assoc_sources: crate::network_topology::host_sources::HostAssociationSource,
    gpus: gpu::GpuTracker,
    npus: npu::NpuTracker,
    batteries: battery::BatteryTracker,
}

#[cfg(windows)]
impl HardwareTracker {
    pub(crate) fn gpu_node_engine(&self, luid: u64, node: u32) -> Option<usize> {
        self.gpus.node_engine(luid, node)
    }
    pub(crate) fn gpu_adapters(&self) -> GpuAdapters {
        self.gpus.adapters()
    }
    pub(crate) fn gpu_needs_refresh(&self) -> bool {
        self.gpus.needs_refresh()
    }
    /// Enumerates the GPUs again; see `GpuTracker::refresh`.
    pub(crate) fn refresh_gpus(&mut self, unknown: &HashSet<u64>) {
        self.npus.refresh();
        let npu_luids = self.npus.luids();
        self.gpus.refresh(unknown, &npu_luids);
    }
    /// Drops the listed GPUs, as if their LUIDs had changed.
    #[cfg(test)]
    pub(crate) fn forget_gpus(&mut self) {
        self.gpus.forget();
    }
    pub fn new() -> Self {
        Self::with_counter_start(false)
    }

    pub(crate) fn with_counter_start(defer_cpu_counters: bool) -> Self {
        use crate::diagnostics::startup_phase;
        let cpu = Arc::new(startup_phase("hardware.cpu-info", cpu::cpu_info));
        let npus = startup_phase("hardware.npus", npu::NpuTracker::new);
        let npu_luids = npus.luids();
        let mut t = Self {
            sensors: startup_phase("hardware.cpu-sensors", || {
                sensors::Sensors::new(cpu.clone())
            }),
            cpu,
            memory: Arc::new(startup_phase("hardware.memory-info", memory::memory_info)),
            disks: startup_phase("hardware.disks", disk::DiskTracker::new),
            nics: net::NicTracker::new(),
            topology: crate::network_topology::TopologyCollector::new(),
            last_topology: crate::network_topology::TopologySnapshot::default(),
            firewall: crate::network_topology::FirewallTracker::new(),
            assoc_sources: crate::network_topology::host_sources::HostAssociationSource::new(),
            gpus: startup_phase("hardware.gpus", || gpu::GpuTracker::new(&npu_luids)),
            npus,
            batteries: startup_phase("hardware.batteries", battery::BatteryTracker::new),
        };
        if defer_cpu_counters {
            t.sensors.defer_counter_init();
        }
        startup_phase("hardware.prime", || t.sample(BusyGpuSet(&[]))); // establish baselines for rates
        t
    }

    pub(crate) fn sample(&mut self, busy_gpus: BusyGpuSet<'_>) -> Hardware {
        use crate::diagnostics::startup_phase;
        use crate::standby;
        use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
        // A previous device may have blocked across the display turning off.
        fn device<T: Default>(
            phase: &'static str,
            startup: &'static str,
            read: impl FnOnce() -> T,
        ) -> T {
            standby::read(|| {
                crate::diagnostics::sample_phase(phase, || {
                    crate::diagnostics::startup_phase(startup, read)
                })
            })
            .unwrap_or_default()
        }
        if standby::active().is_none() {
            return Hardware::default();
        }
        if unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } != self.cpu.logical {
            self.cpu = Arc::new(cpu::cpu_info());
            self.sensors = sensors::Sensors::new(self.cpu.clone());
        }
        let sensed = crate::diagnostics::sample_phase("cpu-counters", || self.sensors.sample());
        let nics = crate::diagnostics::sample_phase("network", || {
            startup_phase("hardware.network-sample", || self.nics.sample())
        });
        if let Some(counters) = nics.counters {
            let observed_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_millis() as i64)
                .unwrap_or_default();
            let mut ports: Vec<_> = nics
                .stats
                .iter()
                .map(|nic| {
                    let (rx_octets, tx_octets) = counters.get(&nic.info.id).copied().unzip();
                    nic.topology_port_with_counters(observed_at, rx_octets, tx_octets)
                })
                .collect();
            // Authoritative host rows (HCN networks/endpoints, routes and
            // neighbors) add synthetic switch nodes and evidenced edges only.
            // The source is cached and degrades to empty rows on access denial.
            let assoc_input = self.assoc_sources.sample(observed_at);
            let associations = crate::network_topology::build_associations(&assoc_input, &ports);
            ports.extend(associations.extra_ports);
            let firewall = self.firewall.sample();
            // ETW flow tracking joins in a later step; the snapshot contract
            // already carries an empty, non-truncated flow list.
            self.last_topology = self.topology.observe_with_topology(
                ports,
                associations.edges,
                Vec::new(),
                false,
                observed_at,
                nics.elapsed_ms,
                firewall,
            );
        } else {
            self.last_topology.stale = true;
        }
        Hardware {
            cpu: self.cpu.clone(),
            cpu_mhz: sensed.cpu_mhz,
            core_mhz: sensed.core_mhz,
            cpu_idle: sensed.idle,
            power: sensed.power,
            meter_power_origin: sensed.meter_power_origin,
            cpu_sensors: None,
            memory: self.memory.clone(),
            memory_sensors: None,
            disks: device("disks", "hardware.disk-sample", || self.disks.sample()),
            nics: nics.stats,
            topology: self.last_topology.clone(),
            gpus: device("gpu", "hardware.gpu-sample", || self.gpus.sample(busy_gpus)),
            npus: device("npu", "hardware.npu-sample", || self.npus.sample()),
            batteries: device("battery", "hardware.battery-sample", || {
                self.batteries.sample()
            }),
        }
    }
}

#[cfg(windows)]
impl Default for HardwareTracker {
    fn default() -> Self {
        Self::new()
    }
}
