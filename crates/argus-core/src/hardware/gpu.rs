//! GPUs via the D3DKMT kernel-mode thunks (the same source Task Manager uses):
//! per-engine utilization from node running time, memory from segment
//! residency, temperature/fan/power/memory clock from the WDDM 2.4+ adapter
//! perf data, and core clock/voltage from the 3D engine's node perf data.
//! NVIDIA cards leave power out of that perf data; their board power comes
//! from NVML (`nvml.rs`), matched to the adapter by PCI address. The perf data
//! and the vendor libraries are answered by the adapter's driver, which wakes
//! an adapter that has powered down: `power.rs` decides when to ask.

#[cfg(windows)]
use std::collections::HashSet;
use std::sync::Arc;
#[cfg(any(windows, test))]
use std::time::Instant;
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERADDRESS,
    D3DKMT_ADAPTERINFO, D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_ADAPTERTYPE, D3DKMT_CLOSEADAPTER,
    D3DKMT_ENUMADAPTERS2, D3DKMT_NODE_PERFDATA, D3DKMT_NODEMETADATA, D3DKMT_QUERY_DEVICE_IDS,
    D3DKMT_QUERYADAPTERINFO, D3DKMT_QUERYSTATISTICS, D3DKMT_QUERYSTATISTICS_ADAPTER,
    D3DKMT_QUERYSTATISTICS_NODE, D3DKMT_QUERYSTATISTICS_SEGMENT, D3DKMT_SEGMENTGROUPSIZEINFO,
    D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo,
    D3DKMTQueryStatistics, DXGK_ENGINE_TYPE, DXGK_ENGINE_TYPE_3D, DXGK_ENGINE_TYPE_COPY,
    DXGK_ENGINE_TYPE_CRYPTO, DXGK_ENGINE_TYPE_OVERLAY, DXGK_ENGINE_TYPE_SCENE_ASSEMBLY,
    DXGK_ENGINE_TYPE_VIDEO_DECODE, DXGK_ENGINE_TYPE_VIDEO_ENCODE,
    DXGK_ENGINE_TYPE_VIDEO_PROCESSING, KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA,
    KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_ADAPTERREGISTRYINFO, KMTQAITYPE_ADAPTERTYPE,
    KMTQAITYPE_GETSEGMENTGROUPSIZE, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_NODEMETADATA,
    KMTQAITYPE_NODEPERFDATA, KMTQAITYPE_PHYSICALADAPTERDEVICEIDS, KMTQUERYADAPTERINFOTYPE,
};
#[cfg(windows)]
use windows::Win32::Foundation::LUID;

#[cfg(windows)]
use super::nvml::Nvml;
#[cfg(windows)]
use super::query::Retry;
use super::vendor_gpu::GpuPowerSource;
#[cfg(all(test, not(windows)))]
use super::vendor_gpu::Pci;
#[cfg(windows)]
use super::vendor_gpu::{Ask, Pci, VendorGpu, VendorSlot};
#[cfg(windows)]
use crate::diagnostics::{startup_native, startup_phase};
#[cfg(windows)]
use crate::gpu_process::{GpuAdapters, GpuMemoryLayout, pretty_engine};
#[cfg(windows)]
use crate::util::from_wide;
mod metadata;
#[cfg(any(windows, test))]
mod name;
#[cfg(windows)]
pub(super) mod power;
pub use metadata::DirectXInfo;
#[cfg(windows)]
pub(super) use metadata::compute_drivers;
#[cfg(windows)]
use power::Access;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuInfo {
    /// Adapter LUID as a string.
    pub id: String,
    #[serde(skip)]
    pub(crate) history_id: Option<String>,
    pub name: String,
    /// Original adapter string for saved device keys when PnP supplied the model.
    #[serde(skip)]
    pub reported_name: Option<String>,
    pub dedicated_total: u64,
    pub shared_total: u64,
    /// Distinct engine names, e.g. `3D`, `Copy`, `Video Decode`.
    pub engines: Vec<String>,
    pub temperature_max: Option<f32>,
    /// Intel's processor graphics at PCI 0:2:0, verified by vendor ID.
    pub intel_integrated: bool,
    /// SoC or integrated graphics adapter (Intel processor graphics, unified-memory,
    /// hybrid-integrated, or ACPI-enumerated non-discrete adapter).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub integrated: bool,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub direct_x: Option<DirectXInfo>,
}

/// The last engine of an NVIDIA adapter: the driver's own core utilization,
/// which also covers the CUDA work Windows counts under no engine. Like the
/// names Windows gives its engines, this one is not translated.
pub const NVIDIA_CORE: &str = "NVIDIA core";
/// Stands for `NVIDIA_CORE` where engines go by their Windows node.
pub(crate) const NVIDIA_CORE_NODE: u32 = u32::MAX;

/// A process that only computes, and its share of `NVIDIA_CORE`, percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ComputeUse {
    pub luid: u64,
    pub pid: u32,
    pub util: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuUtilSource {
    #[default]
    Windows,
    Process,
    Nvml,
}

impl GpuUtilSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::Process => "process",
            Self::Nvml => "nvml",
        }
    }
}

/// Each node owns its baseline: zero is valid and a failed query breaks the pair.
#[cfg(any(windows, test))]
#[derive(Default)]
pub(super) struct NodeCounter(Option<(i64, Instant)>);
#[cfg(any(windows, test))]
impl NodeCounter {
    pub(super) fn sample(&mut self, running: Option<i64>, now: Instant) -> Option<f32> {
        const MAX_INTERVAL_SECS: f64 = 35.0;
        let Some(running) = running.filter(|v| *v >= 0) else {
            self.0 = None;
            return None;
        };
        let previous = self.0.replace((running, now));
        let (before, at) = previous?;
        let secs = now.checked_duration_since(at)?.as_secs_f64();
        if secs <= 0.0 || secs > MAX_INTERVAL_SECS {
            return None;
        }
        let ticks = secs * 1e7;
        let delta = running.checked_sub(before).filter(|v| *v >= 0)?;
        Some((delta as f64 / ticks * 100.0).min(100.0) as f32)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuStats {
    pub info: Arc<GpuInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Arc<super::GpuDetails>>,
    /// Busiest engine, supplemented by process and GPU-core telemetry, 0–100.
    pub util: f32,
    pub util_source: GpuUtilSource,
    /// Per engine name, aligned with `info.engines`. None: no reading, which
    /// only `NVIDIA_CORE` can lack.
    pub engines: Vec<Option<f32>>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub dedicated_used: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub shared_used: u64,
    /// °C.
    pub temperature: Option<f32>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u32")]
    pub fan_rpm: Option<u32>,
    /// Percent of the board's power budget.
    pub power: Option<f32>,
    /// Measured power and enforced limit, W; source specifies the scope.
    pub board_power: Option<f32>,
    pub board_power_limit: Option<f32>,
    pub power_source: Option<GpuPowerSource>,
    /// 3D engine clock and its maximum, MHz.
    pub clock_mhz: Option<f32>,
    pub clock_max_mhz: Option<f32>,
    /// 3D engine voltage, mV.
    pub voltage_mv: Option<u32>,
    pub memory_clock_mhz: Option<f32>,
    pub core_vid_mv: Option<u32>,
    pub kernel_sensor_state: Option<super::SensorState>,
    pub kernel_sensor_supported: bool,
    pub integrated_sensors: Option<super::IntegratedGpuSensors>,
    /// The adapter has powered down (the idle discrete GPU of a hybrid
    /// laptop). Its driver is not asked meanwhile, so the readings that come
    /// from the driver are absent; the engine's highest clock, as last
    /// reported, stays.
    pub low_power: bool,
}

/// What only the adapter's driver or its vendor library reports, as of the
/// moment it was asked. The engine's highest clock describes the adapter
/// instead and is kept apart (`hold`).
#[cfg(windows)]
#[derive(Clone, Default)]
struct DriverReadings {
    details: Option<Arc<super::GpuDetails>>,
    temperature: Option<f32>,
    fan_rpm: Option<u32>,
    power: Option<f32>,
    board_power: Option<f32>,
    board_power_limit: Option<f32>,
    power_source: Option<GpuPowerSource>,
    clock_mhz: Option<f32>,
    voltage_mv: Option<u32>,
    memory_clock_mhz: Option<f32>,
    /// The reading of `NVIDIA_CORE`.
    core: Option<f32>,
}

#[cfg(windows)]
impl DriverReadings {
    fn of(stats: &GpuStats) -> Self {
        Self {
            details: stats.details.clone(),
            temperature: stats.temperature,
            fan_rpm: stats.fan_rpm,
            power: stats.power,
            board_power: stats.board_power,
            board_power_limit: stats.board_power_limit,
            power_source: stats.power_source,
            clock_mhz: stats.clock_mhz,
            voltage_mv: stats.voltage_mv,
            memory_clock_mhz: stats.memory_clock_mhz,
            core: stats
                .lists_core()
                .then(|| stats.engines.last().copied().flatten())
                .flatten(),
        }
    }

    fn apply(&self, stats: &mut GpuStats) {
        stats.details = self.details.clone();
        stats.temperature = self.temperature;
        stats.fan_rpm = self.fan_rpm;
        stats.power = self.power;
        stats.board_power = self.board_power;
        stats.board_power_limit = self.board_power_limit;
        stats.power_source = self.power_source;
        stats.clock_mhz = self.clock_mhz;
        stats.voltage_mv = self.voltage_mv;
        stats.memory_clock_mhz = self.memory_clock_mhz;
        stats.set_core(self.core);
    }
}

impl GpuStats {
    pub(crate) fn include_usage(&mut self, usage: f32, source: GpuUtilSource) {
        if usage.is_finite() && (0.0..=100.0).contains(&usage) && usage > self.util {
            self.util = usage;
            self.util_source = source;
        }
    }
    pub(crate) fn include_process_engine(&mut self, engine: Option<usize>, usage: f32) {
        if !usage.is_finite() || !(0.0..=100.0).contains(&usage) {
            return;
        }
        self.include_usage(usage, GpuUtilSource::Process);
        if let Some(value) = engine.and_then(|i| self.engines.get_mut(i)) {
            raise(value, usage);
        }
    }
    /// Whether the engines end with the driver's own reading.
    #[cfg(any(windows, test))]
    fn lists_core(&self) -> bool {
        self.info.engines.last().is_some_and(|e| e == NVIDIA_CORE)
    }
    #[cfg(any(windows, test))]
    fn set_core(&mut self, usage: Option<f32>) {
        if self.lists_core()
            && let Some(core) = self.engines.last_mut()
        {
            *core = usage;
        }
    }
}

fn raise(value: &mut Option<f32>, usage: f32) {
    *value = Some(value.map_or(usage, |v| v.max(usage)));
}

/// What a sample starts from: the engine counters count up from zero, while
/// the driver's reading is missing until it is there.
#[cfg(any(windows, test))]
fn unread(engines: &[String]) -> Vec<Option<f32>> {
    engines
        .iter()
        .map(|e| (e != NVIDIA_CORE).then_some(0.0))
        .collect()
}

#[cfg(windows)]
#[derive(Clone, Copy)]
pub(super) enum DirectXTiming {
    OnEnumeration,
    AfterFirstSnapshot,
}

#[cfg(windows)]
impl DirectXTiming {
    fn initialize(
        self,
        query: impl FnOnce() -> Option<DirectXInfo>,
    ) -> (Option<DirectXInfo>, DirectXProbe) {
        match self {
            Self::OnEnumeration => (query(), DirectXProbe::Done),
            Self::AfterFirstSnapshot => (None, DirectXProbe::Prime),
        }
    }
}

#[cfg(windows)]
#[derive(Clone, Copy)]
enum DirectXProbe {
    Prime,
    FirstSnapshot,
    Pending,
    Done,
}

#[cfg(windows)]
impl DirectXProbe {
    fn due(&mut self, access: Access) -> bool {
        *self = match self {
            Self::Prime => Self::FirstSnapshot,
            Self::FirstSnapshot => Self::Pending,
            Self::Pending if access == Access::Read => {
                *self = Self::Done;
                return true;
            }
            _ => return false,
        };
        false
    }
}

#[cfg(windows)]
struct Adapter {
    handle: u32,
    luid: LUID,
    info: Arc<GpuInfo>,
    direct_x: DirectXProbe,
    memory: GpuMemoryLayout,
    /// Engine index (into `info.engines`) for every node.
    node_engine: Vec<usize>,
    prev_running: Vec<NodeCounter>,
    segments: u32,
    perf_query: Retry,
    node_perf_query: Retry,
    /// Node identity survives transient failures of its optional perf query.
    node_3d: Option<u32>,
    /// PCI bus and device number.
    pci: Option<Pci>,
    nvidia: bool,
    /// The adapter's device, for its power state; None when PnP names none.
    device: Option<power::Device>,
    gate: power::Gate,
    throughput: super::nvml::Throughput,
    /// The driver readings of the last sample, shown while the driver is left
    /// alone.
    kept: DriverReadings,
    vendor: VendorSlot,
    /// Consecutive reads in which neither WDDM nor NVML gave a temperature.
    no_temperature: u8,
    /// The 3D engine's highest clock as last reported, MHz.
    clock_max_mhz: Option<f32>,
    /// The driver reported work that the engine counters do not show.
    driver_busy: bool,
    /// Consecutive ticks where all D3DKMT statistics queries failed (e.g. eGPU
    /// removed or adapter reset).
    failed_samples: u8,
    /// Whether the adapter has a fan whose speed its driver reports: true once
    /// it has turned, else what NVML answered. None while neither is known.
    has_fan: Option<bool>,
    fan_count_query: Retry,
}

/// The engine's highest clock is what the adapter can reach ("the max
/// frequency the engine can normally reach while not overclocked"), not a
/// reading of the moment: the last one its driver reported stands while the
/// driver is not asked, powered down or idle between reads, and while the
/// query fails. Unknown until the driver first reports it; an adapter that
/// starts powered down shows it once woken.
#[cfg(any(windows, test))]
fn hold(kept: &mut Option<f32>, read: Option<f32>) -> Option<f32> {
    if read.is_some() {
        *kept = read;
    }
    *kept
}

#[cfg(windows)]
pub(crate) struct GpuTracker {
    adapters: Vec<Adapter>,
    /// LUIDs of the adapters left out: software, display-only and compute-only
    /// adapters, and LUIDs another source named that no enumeration returned.
    ignored: HashSet<u64>,
    last: Option<Instant>,
    nvml: Option<Nvml>,
    /// Once an incompatible driver is seen, a later partial device listing
    /// cannot make the DLL safe to call in this tracker.
    nvml_blocked: bool,
    /// NVML is loaded with the first NVIDIA adapter that may be asked:
    /// initializing it wakes every NVIDIA adapter.
    nvml_due: bool,
    /// Deferred NVML re-enumeration so refreshing adapters never wakes a D3-asleep NVIDIA GPU.
    nvml_refresh_due: bool,
    vendor: VendorGpu,
    vendor_telemetry: bool,
    needs_refresh: bool,
    empty_check_at: Instant,
    /// Of the last sample.
    compute: Vec<ComputeUse>,
}

// Adapter handles are process-wide kernel handles.
#[cfg(windows)]
unsafe impl Send for GpuTracker {}

#[cfg(windows)]
fn nvml_allowed(adapters: &[Adapter]) -> bool {
    // The System32 DLL can be a forwarder to a different driver-store DLL.
    // Check even adapters missing a PCI address: NVML initializes every
    // NVIDIA device, including those we cannot match to a sampler slot.
    super::nvml::drivers_supported(
        adapters
            .iter()
            .filter_map(|a| a.info.driver_version.as_deref()),
    )
}

/// Whether one of the NVIDIA adapters just listed was not there before: an
/// external GPU connected, or a driver started anew, while Argus runs. NVML
/// can then fault in its own code, seconds later and whether or not it was
/// loaded before (#1165). No return code announces that, so NVML stays
/// unused until Argus restarts.
#[cfg(windows)]
fn nvidia_arrived(previous: &[u64], mut nvidia: impl Iterator<Item = u64>) -> bool {
    let arrived = nvidia.any(|luid| !previous.contains(&luid));
    if arrived {
        crate::diagnostics::warn(
            "gpu.nvml",
            "NVIDIA adapter connected while running; Windows GPU readings only until restart",
        );
    }
    arrived
}

#[cfg(windows)]
impl GpuTracker {
    pub(crate) fn node_engine(&self, luid: u64, node: u32) -> Option<usize> {
        self.adapters
            .iter()
            .find(|a| (((a.luid.HighPart as u32 as u64) << 32) | a.luid.LowPart as u64) == luid)?
            .node_engine
            .get(node as usize)
            .copied()
    }
    pub(crate) fn compute_use(&self) -> &[ComputeUse] {
        &self.compute
    }
    /// The listed adapters, with how their memory is grouped, and the ignored ones.
    pub(crate) fn adapters(&self) -> GpuAdapters {
        GpuAdapters {
            listed: self
                .adapters
                .iter()
                .map(|a| (luid_key(a.luid), a.memory))
                .collect(),
            ignored: self.ignored.clone(),
            npus: HashSet::new(),
        }
    }
    pub fn new(excluded: &HashSet<u64>) -> Self {
        Self::new_with_vendor(true, DirectXTiming::AfterFirstSnapshot, excluded)
    }

    pub(super) fn new_with_vendor(
        vendor_telemetry: bool,
        direct_x: DirectXTiming,
        excluded: &HashSet<u64>,
    ) -> Self {
        let (adapters, ignored) = startup_phase("gpu.enumerate", || enumerate(excluded, direct_x))
            .unwrap_or_else(|| (Vec::new(), excluded.clone()));
        let nvml_due = vendor_telemetry && nvml_allowed(&adapters);
        Self {
            adapters,
            ignored,
            last: None,
            nvml: None,
            nvml_blocked: !nvml_due,
            nvml_due,
            nvml_refresh_due: false,
            vendor: if vendor_telemetry {
                VendorGpu::spawn()
            } else {
                VendorGpu::inactive()
            },
            vendor_telemetry,
            needs_refresh: false,
            empty_check_at: Instant::now(),
            compute: Vec::new(),
        }
    }

    pub(crate) fn needs_refresh(&self) -> bool {
        const EMPTY_RECHECK: std::time::Duration = std::time::Duration::from_secs(15);
        self.needs_refresh
            || (self.adapters.is_empty() && self.empty_check_at.elapsed() >= EMPTY_RECHECK)
    }

    /// Enumerates the adapters again after another source named `unknown`
    /// LUIDs, an adapter stopped answering (e.g. eGPU removal or TDR), or a
    /// zero-GPU periodic hot-plug check elapsed. Adapters still present keep
    /// their handles and counter baselines; LUIDs of `unknown` that this
    /// enumeration does not return either are ignored from now on.
    pub(crate) fn refresh(&mut self, unknown: &HashSet<u64>, excluded: &HashSet<u64>) {
        let had_refresh_trigger = self.needs_refresh;
        self.needs_refresh = false;
        self.empty_check_at = Instant::now();
        let Some((found, mut ignored)) = enumerate(excluded, DirectXTiming::OnEnumeration) else {
            crate::diagnostics::warn("gpu.enumerate", "adapters could not be enumerated again");
            return;
        };
        let previous = std::mem::take(&mut self.adapters);
        let prev_luids: Vec<u64> = previous.iter().map(|a| luid_key(a.luid)).collect();
        let nvidia = found.iter().filter(|a| a.nvidia).map(|a| luid_key(a.luid));
        let block_nvml =
            !self.nvml_blocked && (!nvml_allowed(&found) || nvidia_arrived(&prev_luids, nvidia));
        // Drop adapters whose kernel handle stopped answering (e.g. same-LUID TDR)
        // before reconcile so fresh handles from `found` replace them cleanly.
        let mut live_previous = Vec::with_capacity(previous.len());
        let mut had_dead = false;
        for adapter in previous {
            if adapter.failed_samples >= 2 {
                had_dead = true;
                close(adapter.handle, adapter.luid);
            } else {
                live_previous.push(adapter);
            }
        }
        let (adapters, closed) = reconcile(live_previous, found, |a| luid_key(a.luid));
        for adapter in closed {
            close(adapter.handle, adapter.luid);
        }
        self.adapters = adapters;
        let next_luids: Vec<u64> = self.adapters.iter().map(|a| luid_key(a.luid)).collect();
        let changed = prev_luids != next_luids;
        let listed: HashSet<u64> = next_luids.into_iter().collect();
        ignored.extend(unknown.iter().filter(|luid| !listed.contains(luid)));
        self.ignored = ignored;
        // Defer NVML re-enumeration to the next `Access::Read` on an NVIDIA
        // adapter so refreshing never wakes a D3-asleep dGPU.
        if block_nvml {
            self.nvml_blocked = true;
            self.nvml = None;
            self.nvml_due = false;
            self.nvml_refresh_due = false;
            for a in &mut self.adapters {
                if a.nvidia {
                    a.kept = DriverReadings::default();
                    a.throughput = Default::default();
                    a.driver_busy = false;
                }
            }
        }
        if changed || had_dead || had_refresh_trigger {
            if self.nvml.is_some() {
                self.nvml_refresh_due = true;
            } else {
                self.nvml_due = !self.nvml_blocked;
            }
            if self.vendor_telemetry {
                for a in &mut self.adapters {
                    a.vendor.clear(self.empty_check_at);
                    a.throughput = Default::default();
                    a.kept.details = None;
                }
                self.vendor.refresh();
            }
        }
        if changed || had_dead || !unknown.is_empty() {
            log::info!(
                target: "argus_diagnostics",
                "gpu adapters enumerated again; listed={}; ignored={}",
                self.adapters.len(),
                self.ignored.len()
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn forget(&mut self) {
        for adapter in std::mem::take(&mut self.adapters) {
            close(adapter.handle, adapter.luid);
        }
    }

    pub(crate) fn sample(&mut self, busy_luids: super::BusyGpuSet<'_>) -> Vec<GpuStats> {
        let now = Instant::now();
        let interval = self
            .last
            .map(|at| now.saturating_duration_since(at))
            .unwrap_or_default();
        self.last = Some(now);
        self.compute.clear();
        let mut any_dead = false;

        // The graphics kernel's own statistics first: they show whether an
        // adapter is in use, which decides whether its driver is asked.
        let mut samples: Vec<(GpuStats, Access)> = self
            .adapters
            .iter_mut()
            .map(|a| {
                let mut stats = GpuStats {
                    info: a.info.clone(),
                    details: None,
                    util: 0.0,
                    util_source: GpuUtilSource::Windows,
                    engines: unread(&a.info.engines),
                    dedicated_used: 0,
                    shared_used: 0,
                    temperature: None,
                    fan_rpm: None,
                    power: None,
                    board_power: None,
                    board_power_limit: None,
                    power_source: None,
                    clock_mhz: None,
                    clock_max_mhz: None,
                    voltage_mv: None,
                    memory_clock_mhz: None,
                    core_vid_mv: None,
                    kernel_sensor_state: None,
                    kernel_sensor_supported: false,
                    integrated_sensors: None,
                    low_power: false,
                };
                let mut any_ok = false;
                for (node, prev) in a.prev_running.iter_mut().enumerate() {
                    let running = node_running_time("gpu.node-statistics", a.luid, node as u32);
                    any_ok |= running.is_some();
                    if let Some(pct) = prev.sample(running, Instant::now()) {
                        let e = a.node_engine[node];
                        raise(&mut stats.engines[e], pct);
                    }
                }
                stats.util = stats.engines.iter().flatten().copied().fold(0.0, f32::max);

                for seg in 0..a.segments {
                    let mut q = statistics_query(D3DKMT_QUERYSTATISTICS_SEGMENT, a.luid);
                    q.Anonymous.QuerySegment.SegmentId = seg;
                    if startup_native(
                        "gpu.segment-statistics",
                        luid_key(a.luid),
                        seg,
                        || unsafe { D3DKMTQueryStatistics(&raw mut q) }.0,
                    ) < 0
                    {
                        continue;
                    }
                    any_ok = true;
                    let info = unsafe { &q.QueryResult.SegmentInformation };
                    if info.Aperture != 0 {
                        stats.shared_used += info.BytesResident;
                    } else {
                        stats.dedicated_used += info.BytesResident;
                    }
                }
                if !any_ok && (!a.prev_running.is_empty() || a.segments > 0) {
                    a.failed_samples = a.failed_samples.saturating_add(1);
                    if a.failed_samples >= 2 {
                        any_dead = true;
                    }
                } else {
                    a.failed_samples = 0;
                }

                let busy = a.driver_busy || busy_luids.contains(luid_key(a.luid));
                let access = a
                    .gate
                    .sample(a.device.as_ref(), stats.util > 0.0, busy, now);
                (stats, access)
            })
            .collect();

        let asked = self
            .adapters
            .iter()
            .zip(&samples)
            .filter(|(_, (_, access))| *access == Access::Read)
            .filter_map(|(a, _)| {
                // One failed query is no reason to load another library, and
                // whatever makes NVML unsafe to call may hold for NVAPI too.
                let nvapi = a.nvidia && a.no_temperature >= 2 && !self.nvml_blocked;
                a.pci.map(|pci| Ask { pci, nvapi })
            })
            .collect();
        let timeout = interval.clamp(
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(30),
        ) * 3;
        let vendor = self.vendor.sample(now, timeout, asked);

        let mut capabilities = None;
        for (a, (stats, access)) in self.adapters.iter_mut().zip(&mut samples) {
            // Retire the previous transfer before deciding if the next one is due.
            a.throughput.poll();
            // Only the fixed DirectX version row needs this capability query.
            // Keep the first snapshot immutable, including its engine labels.
            if a.direct_x.due(*access)
                && let Some(dx) = capabilities
                    .get_or_insert_with(metadata::Capabilities::new)
                    .direct_x(a.luid)
            {
                Arc::make_mut(&mut a.info).direct_x = Some(dx);
                stats.info = a.info.clone();
            }
            match access {
                Access::Asleep => {
                    a.throughput = Default::default();
                    a.kept = DriverReadings::default();
                    a.vendor.clear(now);
                    a.driver_busy = false;
                    // Off, the cores do no work: no reading is needed for that.
                    stats.set_core(Some(0.0));
                    stats.low_power = true;
                    stats.clock_max_mhz = hold(&mut a.clock_max_mhz, None);
                    continue;
                }
                Access::Keep => {
                    a.kept.apply(stats);
                    if let Some(values) = &mut stats.details
                        && !values.power_held
                        && (values.instant_watts.is_some() || values.average_watts.is_some())
                    {
                        // A held clock or link state is useful between idle
                        // reads, but it must not create new power observations.
                        Arc::make_mut(values).power_held = true;
                    }
                }
                Access::Read => {
                    let mut rpm = None;
                    if let Some(perf) = a.perf_query.query(now, || {
                        let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
                        query_info(a.handle, KMTQAITYPE_ADAPTERPERFDATA, &mut perf).then_some(perf)
                    }) {
                        stats.temperature = adapter_temperature(perf.Temperature);
                        rpm = Some(perf.FanRPM);
                        stats.power = (perf.Power > 0).then_some(perf.Power as f32 / 10.0);
                        stats.memory_clock_mhz = mhz(perf.MemoryFrequency);
                    }
                    a.driver_busy = false;
                    if a.nvidia {
                        if std::mem::take(&mut self.nvml_due) {
                            self.nvml = Nvml::load();
                            self.nvml_refresh_due = false;
                        } else if std::mem::take(&mut self.nvml_refresh_due)
                            && let Some(nvml) = &mut self.nvml
                        {
                            nvml.refresh();
                        }
                    }
                    if let (Some(nvml), Some((bus, device, function))) = (&self.nvml, a.pci) {
                        (stats.board_power, stats.board_power_limit) =
                            nvml.power(bus, device, function);
                        stats.power_source = stats.board_power.map(|_| GpuPowerSource::Nvml);
                        stats.temperature = stats
                            .temperature
                            .or_else(|| nvml.temperature(bus, device, function));
                        if a.nvidia {
                            stats.details = nvml
                                .details(
                                    (bus, device, function),
                                    &mut a.throughput,
                                    a.device.as_ref(),
                                    now,
                                )
                                .map(Arc::new);
                        }
                        if let Some(util) = nvml.utilization(bus, device, function) {
                            let counted = stats.util > 0.0 || busy_luids.contains(luid_key(a.luid));
                            a.gate.answered(util, counted, now);
                            stats.include_usage(util, GpuUtilSource::Nvml);
                            if !stats.lists_core() {
                                Arc::make_mut(&mut a.info)
                                    .engines
                                    .push(NVIDIA_CORE.to_owned());
                                stats.info = a.info.clone();
                                stats.engines.push(None);
                            }
                            stats.set_core(Some(util));
                            if util > 0.0 {
                                let now_us = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .map_or(0, |t| t.as_micros() as u64);
                                let luid = luid_key(a.luid);
                                self.compute.extend(
                                    nvml.compute_use((bus, device, function), now_us)
                                        .into_iter()
                                        .map(|(pid, util)| ComputeUse { luid, pid, util }),
                                );
                            }
                            // Compute work can be missing from the engine
                            // counters; it is no reason to stop asking.
                            a.driver_busy = util > 0.0;
                        }
                        if rpm == Some(0) && a.has_fan.is_none() {
                            a.has_fan = a
                                .fan_count_query
                                .query(now, || nvml.has_fan(bus, device, function));
                        }
                    }
                    a.no_temperature = match stats.temperature {
                        Some(_) => 0,
                        None => a.no_temperature.saturating_add(1),
                    };
                    if let Some(rpm) = rpm {
                        stats.fan_rpm = fan_rpm(rpm, &mut a.has_fan);
                    }
                    if let Some(node) = a.node_3d
                        && let Some(perf) = a.node_perf_query.query(now, || {
                            let mut perf = D3DKMT_NODE_PERFDATA {
                                NodeOrdinal: node,
                                ..Default::default()
                            };
                            query_info(a.handle, KMTQAITYPE_NODEPERFDATA, &mut perf).then_some(perf)
                        })
                    {
                        stats.clock_mhz = mhz(perf.Frequency);
                        stats.clock_max_mhz = mhz(perf.MaxFrequency);
                        stats.voltage_mv = (perf.Voltage > 0).then_some(perf.Voltage);
                    }
                }
            }
            if let Some(details) = stats.details.as_mut() {
                a.throughput.collect(now, details);
            }
            // Keep the synchronous and asynchronous sources independently: a
            // pending vendor read must neither erase watts nor keep them forever.
            a.kept = DriverReadings::of(stats);
            let reply = vendor
                .iter()
                .find(|(pci, _, _)| Some(*pci) == a.pci)
                .map(|(_, at, r)| (*at, r));
            if let Some(reading) = a
                .vendor
                .sample(now, timeout, *access == Access::Read, reply)
            {
                if stats.details.is_none() {
                    stats.details = Some(Arc::new(reading.details.clone()));
                }
                if reading.watts.is_some() {
                    stats.board_power = reading.watts;
                    stats.board_power_limit = reading.limit;
                    stats.power_source = reading.source;
                }
                stats.temperature = stats.temperature.or(reading.temperature);
                stats.fan_rpm = with_vendor_fan(stats.fan_rpm, reading.fan_rpm, &mut a.has_fan);
                stats.clock_mhz = stats.clock_mhz.or(reading.clock.map(|v| v as f32));
                stats.memory_clock_mhz = stats
                    .memory_clock_mhz
                    .or(reading.memory_clock.map(|v| v as f32));
                stats.voltage_mv = stats.voltage_mv.or(reading.voltage);
            }
            stats.clock_max_mhz = hold(&mut a.clock_max_mhz, stats.clock_max_mhz);
        }
        if any_dead || self.nvml.as_ref().is_some_and(Nvml::take_gpu_lost) {
            self.needs_refresh = true;
        }
        samples.into_iter().map(|(stats, _)| stats).collect()
    }
}

#[cfg(windows)]
impl Drop for GpuTracker {
    fn drop(&mut self) {
        for a in &self.adapters {
            close(a.handle, a.luid);
        }
    }
}

#[cfg(windows)]
fn close(handle: u32, luid: LUID) {
    let close = D3DKMT_CLOSEADAPTER { hAdapter: handle };
    startup_native(
        "gpu.close-adapter",
        luid_key(luid),
        0,
        || unsafe { D3DKMTCloseAdapter(&close) }.0,
    );
}

/// The adapters of a new enumeration in its order, each one taken from
/// `previous` when it is there (its handle and counter baselines stay), and
/// the adapters to close: the new duplicates and those that are gone.
#[cfg(any(windows, test))]
pub(super) fn reconcile<T>(
    mut previous: Vec<T>,
    found: Vec<T>,
    key: impl Fn(&T) -> u64,
) -> (Vec<T>, Vec<T>) {
    let mut adapters = Vec::with_capacity(found.len());
    let mut closed = Vec::new();
    for adapter in found {
        match previous.iter().position(|kept| key(kept) == key(&adapter)) {
            Some(index) => {
                adapters.push(previous.swap_remove(index));
                closed.push(adapter);
            }
            None => adapters.push(adapter),
        }
    }
    closed.extend(previous);
    (adapters, closed)
}

#[cfg(windows)]
pub(super) fn luid_key(luid: LUID) -> u64 {
    (u64::from(luid.HighPart as u32) << 32) | u64::from(luid.LowPart)
}

#[cfg(windows)]
pub(super) fn statistics_query(
    kind: windows::Wdk::Graphics::Direct3D::D3DKMT_QUERYSTATISTICS_TYPE,
    luid: LUID,
) -> D3DKMT_QUERYSTATISTICS {
    // SAFETY: a plain-old-data struct for which all-zero is a valid value.
    let mut q: D3DKMT_QUERYSTATISTICS = unsafe { std::mem::zeroed() };
    q.Type = kind;
    q.AdapterLuid = luid;
    q
}

#[cfg(windows)]
pub(super) fn adapter_statistics(phase: &'static str, luid: LUID) -> Option<(u32, u32)> {
    let mut stats = statistics_query(D3DKMT_QUERYSTATISTICS_ADAPTER, luid);
    if startup_native(phase, luid_key(luid), 0, || {
        unsafe { D3DKMTQueryStatistics(&raw mut stats) }.0
    }) >= 0
    {
        let i = unsafe { &stats.QueryResult.AdapterInformation };
        Some((i.NodeCount, i.NbSegments))
    } else {
        None
    }
}

#[cfg(windows)]
pub(super) fn node_running_time(phase: &'static str, luid: LUID, node: u32) -> Option<i64> {
    let mut q = statistics_query(D3DKMT_QUERYSTATISTICS_NODE, luid);
    q.Anonymous.QueryNode.NodeId = node;
    if startup_native(phase, luid_key(luid), node, || {
        unsafe { D3DKMTQueryStatistics(&raw mut q) }.0
    }) >= 0
    {
        Some(unsafe { q.QueryResult.NodeInformation.GlobalInformation.RunningTime })
    } else {
        None
    }
}

#[cfg(windows)]
fn query_info<T>(handle: u32, kind: KMTQUERYADAPTERINFOTYPE, data: &mut T) -> bool {
    let mut q = D3DKMT_QUERYADAPTERINFO {
        hAdapter: handle,
        Type: kind,
        pPrivateDriverData: (data as *mut T).cast(),
        PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
    };
    startup_native(
        "gpu.adapter-info",
        u64::from(handle),
        kind.0 as u32,
        || unsafe { D3DKMTQueryAdapterInfo(&mut q) }.0,
    ) >= 0
}

/// Open handles to every adapter; None when they could not be listed.
#[cfg(windows)]
fn adapter_list() -> Option<Vec<D3DKMT_ADAPTERINFO>> {
    // The count can change between the two calls while an adapter starts or
    // stops, as during a driver update; the second call then fails.
    for _ in 0..3 {
        let mut e = D3DKMT_ENUMADAPTERS2 {
            NumAdapters: 0,
            pAdapters: std::ptr::null_mut(),
        };
        if startup_native(
            "gpu.enumerate-count",
            0,
            0,
            || unsafe { D3DKMTEnumAdapters2(&mut e) }.0,
        ) < 0
        {
            return None;
        }
        if e.NumAdapters == 0 {
            return Some(Vec::new());
        }
        let mut list = vec![D3DKMT_ADAPTERINFO::default(); e.NumAdapters as usize];
        e.pAdapters = list.as_mut_ptr();
        if startup_native(
            "gpu.enumerate-adapters",
            0,
            0,
            || unsafe { D3DKMTEnumAdapters2(&mut e) }.0,
        ) >= 0
        {
            list.truncate(e.NumAdapters as usize);
            return Some(list);
        }
    }
    None
}

/// The adapters to list and the LUIDs of the others; None when the adapters
/// could not be enumerated. `excluded` carries adapters owned by another class
/// (such as NPUs) so neither hybrid WDDM drivers nor PDH engine counters fold
/// them into the GPU list.
#[cfg(windows)]
fn enumerate(
    excluded: &HashSet<u64>,
    direct_x: DirectXTiming,
) -> Option<(Vec<Adapter>, HashSet<u64>)> {
    let list = adapter_list()?;
    let mut out = Vec::new();
    let mut ignored = excluded.clone();
    if list.is_empty() {
        return Some((Vec::new(), ignored));
    }
    let mut metadata = startup_phase("gpu.metadata", metadata::Metadata::new);
    for a in list {
        let key = luid_key(a.AdapterLuid);
        let adapter = (!excluded.contains(&key))
            .then(|| describe(&a, &mut metadata, direct_x))
            .flatten();
        match adapter {
            Some(adapter) => out.push(adapter),
            None => {
                ignored.insert(key);
                close(a.hAdapter, a.AdapterLuid);
            }
        }
    }
    let adapters = task_manager_order(out, |(_, has_location)| *has_location)
        .into_iter()
        .map(|(adapter, _)| adapter)
        .collect();
    Some((adapters, ignored))
}

/// Orders enumerated adapters like Windows Task Manager: `D3DKMTEnumAdapters2`
/// returns adapters in reverse arrival (LIFO) order, and Task Manager prepends
/// hardware adapters that carry `DEVPKEY_Device_LocationInfo` while appending
/// unlocated adapters.
#[cfg(any(windows, test))]
fn task_manager_order<T>(items: Vec<T>, has_location: impl Fn(&T) -> bool) -> Vec<T> {
    let mut located = Vec::with_capacity(items.len());
    let mut unlocated = Vec::new();
    for item in items {
        if has_location(&item) {
            located.push(item);
        } else {
            unlocated.push(item);
        }
    }
    located.reverse();
    located.extend(unlocated);
    located
}

#[cfg(windows)]
fn describe(
    a: &D3DKMT_ADAPTERINFO,
    metadata: &mut metadata::Metadata,
    direct_x: DirectXTiming,
) -> Option<(Adapter, bool)> {
    // Skip software renderers and display-only adapters (no engines to watch).
    let mut kind = D3DKMT_ADAPTERTYPE::default();
    let mut adapter_type = 0;
    if query_info(a.hAdapter, KMTQAITYPE_ADAPTERTYPE, &mut kind) {
        let bits = unsafe { kind.Anonymous.Value };
        log::info!(target: "argus_startup", "phase=gpu.adapter-type; instance={}; handle={}; bits=0x{bits:08X}", luid_key(a.AdapterLuid), a.hAdapter);
        let render = bits & 0x1 != 0;
        let software = bits & 0x4 != 0;
        if !render || software {
            return None;
        }
        adapter_type = bits;
    }

    let (nodes, segments) = adapter_statistics("gpu.adapter-statistics", a.AdapterLuid)?;

    let mut registry: Box<D3DKMT_ADAPTERREGISTRYINFO> = Box::new(unsafe { std::mem::zeroed() });
    let name = if query_info(
        a.hAdapter,
        KMTQAITYPE_ADAPTERREGISTRYINFO,
        registry.as_mut(),
    ) {
        from_wide(&registry.AdapterString)
    } else {
        String::new()
    };

    let mut sizes = D3DKMT_SEGMENTSIZEINFO::default();
    query_info(a.hAdapter, KMTQAITYPE_GETSEGMENTSIZE, &mut sizes);
    let mut groups = D3DKMT_SEGMENTGROUPSIZEINFO::default();
    let memory = memory_layout(
        query_info(a.hAdapter, KMTQAITYPE_GETSEGMENTGROUPSIZE, &mut groups).then_some(&groups),
    );
    log::info!(target: "argus_startup", "phase=gpu.memory-groups; instance={}; local_mb={}; non_local_mb={}; layout={memory:?}", luid_key(a.AdapterLuid), groups.LocalMemory >> 20, groups.NonLocalMemory >> 20);

    let mut engines: Vec<String> = Vec::new();
    let mut node_engine = Vec::with_capacity(nodes as usize);
    for node in 0..nodes {
        let mut meta: D3DKMT_NODEMETADATA = unsafe { std::mem::zeroed() };
        meta.NodeOrdinalAndAdapterIndex = node; // physical adapter 0
        let label = if query_info(a.hAdapter, KMTQAITYPE_NODEMETADATA, &mut meta) {
            // Copy out of the packed struct before borrowing.
            let (name, kind) = (meta.NodeData.FriendlyName, meta.NodeData.EngineType);
            let name = from_wide(&name);
            if name.is_empty() {
                engine_type_name(kind).to_owned()
            } else {
                pretty_engine(&name)
            }
        } else {
            format!("Engine {node}")
        };
        let idx = engines.iter().position(|e| *e == label).unwrap_or_else(|| {
            engines.push(label);
            engines.len() - 1
        });
        node_engine.push(idx);
    }

    let mut caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
    let has_caps = query_info(a.hAdapter, KMTQAITYPE_ADAPTERPERFDATA_CAPS, &mut caps);

    let mut address = D3DKMT_ADAPTERADDRESS::default();
    let pci = query_info(a.hAdapter, KMTQAITYPE_ADAPTERADDRESS, &mut address).then_some((
        address.BusNumber,
        address.DeviceNumber,
        address.FunctionNumber,
    ));

    let node_3d = node_engine
        .iter()
        .position(|&e| engines[e] == "3D")
        .map(|n| n as u32);
    let luid = a.AdapterLuid;
    let mut ids = D3DKMT_QUERY_DEVICE_IDS::default();
    let vendor = query_info(a.hAdapter, KMTQAITYPE_PHYSICALADAPTERDEVICEIDS, &mut ids)
        .then_some(ids.DeviceIds.VendorID);
    let driver = metadata.driver(luid);
    let (name, reported_name) = name::resolve(name, vendor, || driver.names(luid));
    let has_location = driver.location.is_some();
    let powers_down = power::powers_down(adapter_type);
    // Answers "why are there no sensor readings" for a GPU that was asleep.
    log::info!(target: "argus::gpu", "gpu adapter: vendor=0x{:04X}; type=0x{adapter_type:08X}; powers down when idle: {}; power state: {}", vendor.unwrap_or(0), if powers_down { "yes" } else { "not reported" }, match driver.device.as_ref().map(power::Device::working) {
        Some(Some(true)) => "D0",
        Some(Some(false)) => "low power",
        Some(None) => "unknown",
        None => "no device",
    });
    let (direct_x, probe) = direct_x.initialize(|| metadata.direct_x(luid));
    let intel_integrated = processor_graphics(vendor, pci);
    let instance_id = driver.device.as_ref().map(power::Device::instance_id);
    let integrated = intel_integrated
        || is_integrated_adapter(
            adapter_type,
            memory == GpuMemoryLayout::Unified,
            instance_id.as_deref(),
        );
    Some((
        Adapter {
            handle: a.hAdapter,
            luid,
            info: Arc::new(GpuInfo {
                history_id: instance_id
                    .or_else(|| pci.map(|(bus, dev, func)| format!("pci-{bus}-{dev}-{func}"))),
                id: (((luid.HighPart as u32 as u64) << 32) | luid.LowPart as u64).to_string(),
                name: if name.is_empty() { "GPU".into() } else { name },
                reported_name,
                dedicated_total: sizes.DedicatedVideoMemorySize,
                shared_total: sizes.SharedSystemMemorySize,
                engines,
                temperature_max: max_temperature(has_caps, caps.TemperatureMax),
                intel_integrated,
                integrated,
                driver_version: driver.version,
                driver_date: driver.date,
                direct_x,
            }),
            direct_x: probe,
            memory,
            node_engine,
            node_3d,
            prev_running: (0..nodes).map(|_| NodeCounter::default()).collect(),
            segments,
            perf_query: Retry::default(),
            node_perf_query: Retry::default(),
            pci,
            // Without an ID, as before: any adapter with a PCI address may be one.
            nvidia: pci.is_some() && vendor.is_none_or(|id| id == 0x10de),
            device: driver.device,
            gate: power::Gate::new(powers_down),
            throughput: Default::default(),
            kept: DriverReadings::default(),
            vendor: VendorSlot::default(),
            no_temperature: 0,
            clock_max_mhz: None,
            driver_busy: false,
            failed_samples: 0,
            has_fan: None,
            fan_count_query: Retry::default(),
        },
        has_location,
    ))
}

#[cfg(any(windows, test))]
fn processor_graphics(vendor: Option<u32>, pci: Option<Pci>) -> bool {
    vendor == Some(0x8086) && pci == Some((0, 2, 0))
}

/// Integrated or SoC graphics adapter: never a `HybridDiscrete` card; matches
/// `HybridIntegrated`, unified-memory adapters, or ACPI-enumerated SoC GPUs
/// (such as Qualcomm Adreno on ARM64).
#[cfg(any(windows, test))]
fn is_integrated_adapter(
    adapter_type: u32,
    unified_memory: bool,
    instance_id: Option<&str>,
) -> bool {
    const HYBRID_DISCRETE: u32 = 0x10;
    const HYBRID_INTEGRATED: u32 = 0x20;
    if adapter_type & HYBRID_DISCRETE != 0 {
        return false;
    }
    if adapter_type & HYBRID_INTEGRATED != 0 || unified_memory {
        return true;
    }
    instance_id.is_some_and(|id| {
        id.get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ACPI\\"))
    })
}

/// A unified-memory (integrated) adapter puts all of its memory, the system
/// memory it shares included, in the local budget group and has no non-local
/// memory. Without the WDDM 2.0 query, the counters keep their discrete meaning.
#[cfg(windows)]
fn memory_layout(groups: Option<&D3DKMT_SEGMENTGROUPSIZEINFO>) -> GpuMemoryLayout {
    match groups {
        Some(groups) if groups.LocalMemory > 0 && groups.NonLocalMemory == 0 => {
            GpuMemoryLayout::Unified
        }
        _ => GpuMemoryLayout::Discrete,
    }
}

/// Live adapter temperature in °C from WDDM deci-Celsius (`0.1 °C`), rejecting
/// zero ("not supported") and unpopulated all-ones sentinels (`0xFFFF`).
#[cfg(any(windows, test))]
fn adapter_temperature(deci_celsius: u32) -> Option<f32> {
    (1..=2_000)
        .contains(&deci_celsius)
        .then_some(deci_celsius as f32 / 10.0)
}

/// Tachometer speed in RPM. Mobile GPUs whose fans belong to the laptop EC can
/// expose `0xFFFF` (`65_535`) or `u32::MAX` in `D3DKMT_ADAPTER_PERFDATA.FanRPM`.
/// Zero is a stopped fan on an adapter known to have one; on any other it may
/// as well be a driver that does not report the speed. A fan that turns is
/// known from then on.
#[cfg(any(windows, test))]
fn fan_rpm(rpm: u32, has_fan: &mut Option<bool>) -> Option<u32> {
    match rpm {
        0 => (*has_fan == Some(true)).then_some(0),
        1..=20_000 => {
            *has_fan = Some(true);
            Some(rpm)
        }
        _ => None,
    }
}

/// Some Intel drivers return zero to D3DKMT even while IGCL sees rotation.
/// Only the synchronous reading belongs in the driver cache above.
#[cfg(any(windows, test))]
fn with_vendor_fan(
    native: Option<u32>,
    vendor: Option<u32>,
    has_fan: &mut Option<bool>,
) -> Option<u32> {
    match (native, vendor) {
        (None | Some(0), Some(rpm)) => fan_rpm(rpm, has_fan).or(native),
        _ => native,
    }
}

#[cfg(test)]
#[test]
fn vendor_tachometer_fills_missing_and_stuck_zero_readings() {
    let mut known = None;
    assert_eq!(with_vendor_fan(None, Some(0), &mut known), None);
    assert_eq!(with_vendor_fan(None, Some(1450), &mut known), Some(1450));
    assert_eq!(with_vendor_fan(Some(0), Some(1500), &mut known), Some(1500));
    assert_eq!(
        with_vendor_fan(Some(1100), Some(1500), &mut known),
        Some(1100)
    );
    assert_eq!(with_vendor_fan(None, Some(0), &mut known), Some(0));
    assert_eq!(with_vendor_fan(None, None, &mut known), None);
}

/// Thermal limit in °C from `D3DKMT_ADAPTER_PERFDATACAPS.TemperatureMax`. WDK
/// defines deci-Celsius (`400..=1_500`, e.g. `1050` for `105 °C`), while some
/// AMD drivers report whole °C directly (`40..=150`, e.g. `100` for `100 °C`).
#[cfg(any(windows, test))]
fn max_temperature(has_caps: bool, raw: u32) -> Option<f32> {
    if !has_caps {
        return None;
    }
    match raw {
        40..=150 => Some(raw as f32),
        400..=1_500 => Some(raw as f32 / 10.0),
        _ => None,
    }
}

/// Hz to MHz; drivers report 0 for "not supported".
#[cfg(any(windows, test))]
fn mhz(hz: u64) -> Option<f32> {
    (1_000_000..=100_000_000_000)
        .contains(&hz)
        .then_some(hz as f32 / 1_000_000.0)
}

/// Drivers only fill FriendlyName for non-standard engines.
#[cfg(windows)]
fn engine_type_name(kind: DXGK_ENGINE_TYPE) -> &'static str {
    match kind {
        DXGK_ENGINE_TYPE_3D => "3D",
        DXGK_ENGINE_TYPE_VIDEO_DECODE => "Video Decode",
        DXGK_ENGINE_TYPE_VIDEO_ENCODE => "Video Encode",
        DXGK_ENGINE_TYPE_VIDEO_PROCESSING => "Video Processing",
        DXGK_ENGINE_TYPE_SCENE_ASSEMBLY => "Scene Assembly",
        DXGK_ENGINE_TYPE_COPY => "Copy",
        DXGK_ENGINE_TYPE_OVERLAY => "Overlay",
        DXGK_ENGINE_TYPE_CRYPTO => "Crypto",
        _ => "Other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[cfg(windows)]
    #[test]
    fn direct_x_waits_for_a_driver_read_after_the_first_snapshot() {
        let (info, mut probe) =
            DirectXTiming::OnEnumeration.initialize(|| Some(DirectXInfo::default()));
        assert!(info.is_some());
        assert!(!probe.due(Access::Read));
        for asleep in [false, true] {
            let (info, mut probe) =
                DirectXTiming::AfterFirstSnapshot.initialize(|| panic!("too early"));
            assert!(info.is_none());
            assert!(!probe.due(Access::Read));
            assert!(!probe.due(Access::Read));
            if asleep {
                assert!(!probe.due(Access::Asleep));
                assert!(!probe.due(Access::Keep));
            }
            assert!(probe.due(Access::Read));
            assert!(!probe.due(Access::Read));
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_an_nvidia_adapter_not_listed_before_has_arrived() {
        let arrived =
            |previous: &[u64], now: &[u64]| super::nvidia_arrived(previous, now.iter().copied());
        // Connected again under another LUID, and for the first time.
        assert!(arrived(&[1, 2], &[3]));
        assert!(arrived(&[1], &[2]));
        // Still listed, or gone.
        assert!(!arrived(&[1, 2], &[2]));
        assert!(!arrived(&[1, 2], &[]));
    }

    #[test]
    fn gpu_frequency_preserves_fractional_mhz_and_rejects_unavailable_values() {
        assert_eq!(mhz(1_194_400_000), Some(1194.4));
        assert_eq!(mhz(0), None);
        assert_eq!(mhz(u64::MAX), None);
    }

    #[test]
    fn task_manager_order_reverses_located_lifo_adapters_and_appends_unlocated_ones() {
        let enumerated = vec![
            ("dGPU", true),
            ("virtual-a", false),
            ("iGPU", true),
            ("virtual-b", false),
        ];
        let ordered: Vec<&str> = task_manager_order(enumerated, |(_, located)| *located)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(ordered, ["iGPU", "dGPU", "virtual-a", "virtual-b"]);
    }

    #[test]
    fn a_stopped_fan_reads_zero_only_on_an_adapter_known_to_have_one() {
        assert_eq!(fan_rpm(0, &mut Some(true)), Some(0));
        for mut has_fan in [None, Some(false)] {
            let before = has_fan;
            assert_eq!(fan_rpm(0, &mut has_fan), None);
            assert_eq!(fan_rpm(u16::MAX as u32, &mut has_fan), None);
            assert_eq!(has_fan, before);
            // Once it has turned, it reads zero at rest.
            assert_eq!(fan_rpm(1_200, &mut has_fan), Some(1_200));
            assert_eq!(fan_rpm(0, &mut has_fan), Some(0));
            // An invalid speed does not make it unknown again.
            assert_eq!(fan_rpm(u32::MAX, &mut has_fan), None);
            assert_eq!(fan_rpm(0, &mut has_fan), Some(0));
        }
    }

    #[test]
    fn perfdata_bounds_handle_amd_whole_celsius_caps_and_reject_sentinel_rpm() {
        assert_eq!(max_temperature(false, 1000), None);
        assert_eq!(max_temperature(true, 0), None);
        assert_eq!(max_temperature(true, 100), Some(100.0));
        assert_eq!(max_temperature(true, 110), Some(110.0));
        assert_eq!(max_temperature(true, 1050), Some(105.0));
        assert_eq!(max_temperature(true, 10), None);
        assert_eq!(max_temperature(true, 399), None);
        assert_eq!(max_temperature(true, u16::MAX as u32), None);

        for mut has_fan in [None, Some(false), Some(true)] {
            assert_eq!(fan_rpm(2_566, &mut has_fan), Some(2_566));
            assert_eq!(fan_rpm(u16::MAX as u32, &mut has_fan), None);
            assert_eq!(fan_rpm(u32::MAX, &mut has_fan), None);
        }

        assert_eq!(adapter_temperature(0), None);
        assert_eq!(adapter_temperature(550), Some(55.0));
        assert_eq!(adapter_temperature(u16::MAX as u32), None);
    }

    #[test]
    fn the_highest_clock_outlasts_samples_that_do_not_ask_the_driver() {
        let mut kept = None;
        // Powered down since startup: never reported, so unknown.
        assert_eq!(hold(&mut kept, None), None);
        assert_eq!(hold(&mut kept, Some(1575.0)), Some(1575.0));
        // Powered down, idle between reads, or a failed query.
        assert_eq!(hold(&mut kept, None), Some(1575.0));
        assert_eq!(hold(&mut kept, None), Some(1575.0));
        // A new report replaces it.
        assert_eq!(hold(&mut kept, Some(1620.0)), Some(1620.0));
    }

    #[test]
    fn enumerating_again_keeps_adapters_still_present_in_the_new_order() {
        // (LUID, enumeration): kept adapters retain their handles and baselines.
        let previous = vec![(1, "old"), (2, "old"), (3, "old")];
        let found = vec![(3, "new"), (4, "new"), (1, "new")];
        let (adapters, closed) = reconcile(previous, found, |a| a.0);
        assert_eq!(adapters, [(3, "old"), (4, "new"), (1, "old")]);
        assert_eq!(closed, [(3, "new"), (1, "new"), (2, "old")]);
        let (adapters, closed) = reconcile(vec![(1, "old")], Vec::new(), |a| a.0);
        assert!(adapters.is_empty());
        assert_eq!(closed, [(1, "old")]);
    }

    #[cfg(windows)]
    #[test]
    fn adapters_without_non_local_memory_have_unified_memory() {
        let groups = |local: u64, non_local: u64| D3DKMT_SEGMENTGROUPSIZEINFO {
            LocalMemory: local << 20,
            NonLocalMemory: non_local << 20,
            ..Default::default()
        };
        // Measured: an RTX 4060 Laptop GPU and the Microsoft Basic Render Driver.
        assert_eq!(
            memory_layout(Some(&groups(7956, 78419))),
            GpuMemoryLayout::Discrete
        );
        assert_eq!(
            memory_layout(Some(&groups(78419, 0))),
            GpuMemoryLayout::Unified
        );
        assert_eq!(
            memory_layout(Some(&groups(0, 0))),
            GpuMemoryLayout::Discrete
        );
        assert_eq!(memory_layout(None), GpuMemoryLayout::Discrete);
    }

    #[test]
    fn processor_graphics_requires_the_intel_vendor_and_processor_pci_function() {
        assert!(processor_graphics(Some(0x8086), Some((0, 2, 0))));
        for (vendor, pci) in [
            (None, Some((0, 2, 0))),
            (Some(0x10de), Some((0, 2, 0))),
            (Some(0x8086), Some((1, 0, 0))),
            (Some(0x8086), None),
        ] {
            assert!(!processor_graphics(vendor, pci));
        }
    }

    fn integrated_fixture() -> super::super::Hardware {
        use super::super::{
            CpuInfo, CpuPower, CpuSensors, Hardware, IntegratedGpuSensors, SensorState,
        };
        let mut gpu = stats();
        Arc::get_mut(&mut gpu.info).unwrap().intel_integrated = true;
        Hardware {
            cpu: Arc::new(CpuInfo {
                vendor: "GenuineIntel".into(),
                family: 6,
                model: 0xa5,
                sockets: 1,
                ..Default::default()
            }),
            power: CpuPower {
                package: Some(60.0),
                graphics: Some(0.014),
                ..Default::default()
            },
            cpu_sensors: Some(CpuSensors {
                state: SensorState::Ready,
                package_celsius: Some(75.0),
                integrated_gpu: Some(IntegratedGpuSensors {
                    state: SensorState::Ready,
                    temperature_celsius: Some(35.0),
                    clock_mhz: Some(350.0),
                    vid_volts: Some(0.8),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            gpus: vec![stats(), gpu, stats()],
            ..Default::default()
        }
    }

    #[test]
    fn kernel_readings_and_pp1_only_reach_the_identified_integrated_gpu() {
        let mut hw = integrated_fixture();
        hw.supplement_integrated_gpu();
        let gpu = &hw.gpus[1];
        assert_eq!(
            (gpu.temperature, gpu.clock_mhz, gpu.core_vid_mv),
            (Some(35.0), Some(350.0), Some(800))
        );
        assert_eq!(gpu.voltage_mv, None);
        assert_eq!(gpu.board_power, Some(0.014));
        assert!(matches!(gpu.power_source, Some(GpuPowerSource::Rapl)));
        assert!(hw.gpus[0].temperature.is_none() && hw.gpus[2].board_power.is_none());
        let mut hw = integrated_fixture();
        hw.power.graphics = Some(0.0);
        hw.cpu_sensors
            .as_mut()
            .unwrap()
            .integrated_gpu
            .as_mut()
            .unwrap()
            .vid_volts = Some(0.0);
        hw.supplement_integrated_gpu();
        assert_eq!(
            (hw.gpus[1].board_power, hw.gpus[1].core_vid_mv),
            (Some(0.0), Some(0))
        );
    }

    #[test]
    fn native_readings_win_and_missing_gpu_data_never_uses_cpu_temperature_or_power() {
        let mut hw = integrated_fixture();
        hw.gpus[1].temperature = Some(36.0);
        hw.gpus[1].clock_mhz = Some(400.0);
        hw.gpus[1].board_power = Some(1.0);
        hw.gpus[1].power_source = Some(GpuPowerSource::Igcl);
        hw.supplement_integrated_gpu();
        assert_eq!(
            (
                hw.gpus[1].temperature,
                hw.gpus[1].clock_mhz,
                hw.gpus[1].board_power
            ),
            (Some(36.0), Some(400.0), Some(1.0))
        );
        assert!(matches!(
            hw.gpus[1].power_source,
            Some(GpuPowerSource::Igcl)
        ));
        let mut hw = integrated_fixture();
        hw.power.graphics = None;
        hw.cpu_sensors.as_mut().unwrap().integrated_gpu = None;
        hw.supplement_integrated_gpu();
        assert_eq!(
            (hw.gpus[1].temperature, hw.gpus[1].board_power),
            (None, None)
        );
        assert_eq!(
            hw.gpus[1].kernel_sensor_state,
            Some(super::super::SensorState::NoData)
        );
    }

    #[test]
    fn direct_pp1_energy_is_not_masked_by_a_zero_windows_power_meter() {
        use super::super::{CpuMetricKind, CpuSensorSource};
        let mut hw = integrated_fixture();
        hw.power.graphics = Some(0.0);
        hw.cpu_sensors = None;
        hw.supplement_integrated_gpu();
        assert_eq!(hw.gpus[1].board_power, Some(0.0));
        let mut frame = integrated_fixture().cpu_sensors.unwrap();
        frame.metric(
            CpuMetricKind::GraphicsWatts,
            Some(0.060),
            CpuSensorSource::Msr,
        );
        hw.cpu_sensors = Some(frame);
        hw.supplement_integrated_gpu();
        assert_eq!(hw.gpus[1].board_power, Some(0.060));
        assert!(matches!(
            hw.gpus[1].power_source,
            Some(GpuPowerSource::RaplMsr)
        ));
        hw.cpu_sensors.as_mut().unwrap().metric(
            CpuMetricKind::GraphicsWatts,
            Some(0.0),
            CpuSensorSource::Msr,
        );
        hw.supplement_integrated_gpu();
        assert_eq!(hw.gpus[1].board_power, Some(0.0));
        assert!(matches!(
            hw.gpus[1].power_source,
            Some(GpuPowerSource::RaplMsr)
        ));
        hw.cpu_sensors = None;
        hw.supplement_integrated_gpu();
        assert!(matches!(
            hw.gpus[1].power_source,
            Some(GpuPowerSource::Rapl)
        ));
    }

    #[test]
    fn integrated_adapter_detection_handles_acpi_unified_and_hybrid_flags() {
        assert!(is_integrated_adapter(
            0,
            false,
            Some(r"ACPI\VEN_QCOM&DEV_0C36\0")
        ));
        assert!(is_integrated_adapter(
            0,
            false,
            Some(r"acpi\ven_qcom&dev_0c36\0")
        ));
        assert!(is_integrated_adapter(
            0,
            true,
            Some(r"PCI\VEN_1002&DEV_1500")
        ));
        assert!(is_integrated_adapter(0x20, false, None));
        assert!(!is_integrated_adapter(
            0x10,
            true,
            Some(r"ACPI\VEN_QCOM&DEV_0C36\0")
        ));
        assert!(!is_integrated_adapter(
            0,
            false,
            Some(r"PCI\VEN_10DE&DEV_28E0")
        ));
    }

    #[test]
    fn arm64_emi_gpu_and_npu_rails_attribute_safely_and_keep_zero_baseline() {
        use super::super::{
            CpuInfo, CpuPower, Hardware, MeterPowerOrigin, NpuPowerSource, NpuStats,
        };

        let mut adreno = stats();
        Arc::get_mut(&mut adreno.info).unwrap().name = "Adreno 741".into();
        Arc::get_mut(&mut adreno.info).unwrap().integrated = true;
        let mut discrete = stats();
        Arc::get_mut(&mut discrete.info).unwrap().name = "Discrete GPU".into();
        discrete.board_power = Some(45.0);
        discrete.power_source = Some(GpuPowerSource::Nvml);

        let mut hw = Hardware {
            cpu: Arc::new(CpuInfo {
                vendor: "Qualcomm Technologies Inc".into(),
                sockets: 1,
                ..Default::default()
            }),
            power: CpuPower {
                cores: Some(10.5),
                graphics: Some(0.0),
                npu: Some(0.0),
                system: Some(26.0),
                ..Default::default()
            },
            meter_power_origin: MeterPowerOrigin {
                graphics: true,
                graphics_emi: true,
                npu: true,
                ..Default::default()
            },
            gpus: vec![adreno.clone(), discrete.clone()],
            npus: vec![NpuStats {
                id: "72145".into(),
                name: "Hexagon NPU".into(),
                util: Some(0.0),
                ..Default::default()
            }],
            ..Default::default()
        };
        hw.supplement_integrated_gpu();
        // Zero-watt baselines stay visible and attributed only to the integrated GPU and single NPU.
        assert_eq!(hw.gpus[0].board_power, Some(0.0));
        assert_eq!(hw.gpus[0].power_source, Some(GpuPowerSource::EnergyMeter));
        assert_eq!(hw.gpus[0].temperature, None);
        assert_eq!(hw.gpus[0].voltage_mv, None);
        assert_eq!(hw.gpus[1].board_power, Some(45.0));
        assert_eq!(hw.gpus[1].power_source, Some(GpuPowerSource::Nvml));
        assert_eq!(hw.npus[0].power_watts, Some(0.0));
        assert_eq!(hw.npus[0].power_source, Some(NpuPowerSource::EnergyMeter));

        // Disappearing EMI rails clear previous EnergyMeter readings cleanly.
        hw.power.graphics = None;
        hw.power.npu = None;
        hw.supplement_integrated_gpu();
        assert_eq!(
            (hw.gpus[0].board_power, hw.gpus[0].power_source),
            (None, None)
        );
        assert_eq!(
            (hw.npus[0].power_watts, hw.npus[0].power_source),
            (None, None)
        );

        // Native driver readings on the integrated GPU take precedence over Energy Meter.
        hw.power.graphics = Some(1.5);
        hw.gpus[0].board_power = Some(2.0);
        hw.gpus[0].power_source = Some(GpuPowerSource::AdlGfx);
        hw.supplement_integrated_gpu();
        assert_eq!(hw.gpus[0].board_power, Some(2.0));
        assert_eq!(hw.gpus[0].power_source, Some(GpuPowerSource::AdlGfx));

        // Ambiguous GPUs or NPUs (two integrated GPUs, or two NPUs) do not receive EMI rails.
        let mut ambiguous = Hardware {
            cpu: hw.cpu.clone(),
            power: CpuPower {
                graphics: Some(1.2),
                npu: Some(0.8),
                ..Default::default()
            },
            meter_power_origin: hw.meter_power_origin,
            gpus: vec![adreno.clone(), adreno],
            npus: vec![
                NpuStats {
                    id: "1".into(),
                    name: "NPU 0".into(),
                    ..Default::default()
                },
                NpuStats {
                    id: "2".into(),
                    name: "NPU 1".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        ambiguous.supplement_integrated_gpu();
        assert!(ambiguous.gpus.iter().all(|g| g.board_power.is_none()));
        assert!(ambiguous.npus.iter().all(|n| n.power_watts.is_none()));
    }

    #[test]
    fn arm64_emi_gpu_rail_never_attributes_to_a_single_discrete_gpu() {
        use super::super::{CpuInfo, CpuPower, Hardware, MeterPowerOrigin};
        let mut discrete = stats();
        Arc::get_mut(&mut discrete.info).unwrap().name = "Discrete GPU".into();
        Arc::get_mut(&mut discrete.info).unwrap().integrated = false;
        let mut hw = Hardware {
            cpu: Arc::new(CpuInfo {
                vendor: "Qualcomm Technologies Inc".into(),
                sockets: 1,
                ..Default::default()
            }),
            power: CpuPower {
                graphics: Some(0.05),
                ..Default::default()
            },
            meter_power_origin: MeterPowerOrigin {
                graphics: true,
                graphics_emi: true,
                ..Default::default()
            },
            gpus: vec![discrete],
            ..Default::default()
        };
        hw.supplement_integrated_gpu();
        assert_eq!(hw.gpus[0].board_power, None);
        assert_eq!(hw.gpus[0].power_source, None);
    }

    #[test]
    fn arm64_emi_npu_power_requires_meter_origin() {
        use super::super::{
            CpuInfo, CpuPower, Hardware, MeterPowerOrigin, NpuPowerSource, NpuStats,
        };
        let mut hw = Hardware {
            cpu: Arc::new(CpuInfo {
                vendor: "Qualcomm Technologies Inc".into(),
                sockets: 1,
                ..Default::default()
            }),
            power: CpuPower {
                npu: Some(0.4),
                ..Default::default()
            },
            npus: vec![NpuStats {
                id: "72145".into(),
                name: "Hexagon NPU".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        hw.supplement_integrated_gpu();
        assert_eq!(
            (hw.npus[0].power_watts, hw.npus[0].power_source),
            (None, None)
        );
        hw.meter_power_origin = MeterPowerOrigin {
            npu: true,
            ..Default::default()
        };
        hw.supplement_integrated_gpu();
        assert_eq!(hw.npus[0].power_watts, Some(0.4));
        assert_eq!(hw.npus[0].power_source, Some(NpuPowerSource::EnergyMeter));
    }

    #[test]
    fn ambiguous_or_multi_socket_graphics_do_not_receive_package_sensor_values() {
        let mut hw = integrated_fixture();
        hw.gpus.push(hw.gpus[1].clone());
        hw.supplement_integrated_gpu();
        assert!(
            hw.gpus
                .iter()
                .all(|g| g.board_power.is_none() && g.core_vid_mv.is_none())
        );
        let mut hw = integrated_fixture();
        Arc::get_mut(&mut hw.cpu).unwrap().sockets = 2;
        hw.supplement_integrated_gpu();
        assert!(hw.gpus[1].temperature.is_none());
    }
    #[test]
    fn an_idle_zero_counter_includes_the_first_busy_interval() {
        let now = Instant::now();
        let mut counter = NodeCounter::default();
        assert_eq!(counter.sample(Some(0), now), None);
        assert_eq!(
            counter.sample(Some(9_800_000), now + Duration::from_secs(1)),
            Some(98.0)
        );
    }
    #[test]
    fn failed_queries_do_not_turn_three_intervals_of_work_into_a_75_percent_spike() {
        let now = Instant::now();
        let mut counter = NodeCounter::default();
        counter.sample(Some(0), now);
        assert_eq!(
            counter.sample(Some(2_500_000), now + Duration::from_secs(1)),
            Some(25.0)
        );
        assert_eq!(counter.sample(None, now + Duration::from_secs(2)), None);
        assert_eq!(counter.sample(None, now + Duration::from_secs(3)), None);
        assert_eq!(
            counter.sample(Some(10_000_000), now + Duration::from_secs(4)),
            None
        );
        assert_eq!(
            counter.sample(Some(12_500_000), now + Duration::from_secs(5)),
            Some(25.0)
        );
    }
    #[test]
    fn reset_and_invalid_counters_reprime_without_underflow() {
        let now = Instant::now();
        let mut counter = NodeCounter::default();
        counter.sample(Some(i64::MAX), now);
        assert_eq!(counter.sample(Some(0), now + Duration::from_secs(1)), None);
        assert_eq!(
            counter.sample(Some(5_000_000), now + Duration::from_secs(2)),
            Some(50.0)
        );
        assert_eq!(counter.sample(Some(-1), now + Duration::from_secs(3)), None);
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires live Windows graphics adapters"]
    fn live_driver_access() {
        let npus = crate::hardware::npu::NpuTracker::new();
        let mut tracker = GpuTracker::new(&npus.luids());
        for round in 0..30 {
            if round > 0 {
                std::thread::sleep(Duration::from_secs(1));
            }
            let started = Instant::now();
            let stats = tracker.sample(crate::hardware::BusyGpuSet(&[]));
            let micros = started.elapsed().as_micros();
            for (adapter, stats) in tracker.adapters.iter().zip(&stats) {
                println!(
                    "{}",
                    serde_json::json!({"round": round, "sampleMicros": micros,
                        "name": stats.info.name, "powersDown": adapter.gate.powers_down(),
                        "access": format!("{:?}", adapter.gate.last), "lowPower": stats.low_power,
                        "util": stats.util, "temperature": stats.temperature,
                        "boardPower": stats.board_power, "source": stats.power_source, "tdpPercent": stats.power, "clockMhz": stats.clock_mhz,
                        "clockMaxMhz": stats.clock_max_mhz})
                );
            }
        }
    }
    fn stats() -> GpuStats {
        GpuStats {
            details: None,
            info: Arc::new(GpuInfo {
                id: "1".into(),
                history_id: None,
                name: "test".into(),
                reported_name: None,
                dedicated_total: 0,
                shared_total: 0,
                engines: vec!["3D".into()],
                temperature_max: None,
                intel_integrated: false,
                integrated: false,
                driver_version: None,
                driver_date: None,
                direct_x: None,
            }),
            util: 1.0,
            util_source: GpuUtilSource::Windows,
            engines: vec![Some(1.0)],
            dedicated_used: 0,
            shared_used: 0,
            temperature: None,
            fan_rpm: None,
            power: None,
            board_power: None,
            board_power_limit: None,
            power_source: None,
            clock_mhz: None,
            clock_max_mhz: None,
            voltage_mv: None,
            memory_clock_mhz: None,
            core_vid_mv: None,
            kernel_sensor_state: None,
            kernel_sensor_supported: false,
            integrated_sensors: None,
            low_power: false,
        }
    }
    #[test]
    fn process_and_driver_activity_cover_missing_compute_load_without_faking_engine_data() {
        let mut g = stats();
        g.include_process_engine(Some(0), 98.0);
        assert_eq!(
            (g.util, g.engines[0], g.util_source),
            (98.0, Some(98.0), GpuUtilSource::Process)
        );
        g.include_usage(100.0, GpuUtilSource::Nvml);
        assert_eq!(
            (g.util, g.engines[0], g.util_source),
            (100.0, Some(98.0), GpuUtilSource::Nvml)
        );
        g.include_usage(f32::NAN, GpuUtilSource::Nvml);
        g.include_usage(101.0, GpuUtilSource::Nvml);
        g.include_process_engine(Some(0), f32::INFINITY);
        assert_eq!((g.util, g.engines[0]), (100.0, Some(98.0)));
    }
    #[test]
    fn a_driver_reading_that_is_missing_is_not_zero() {
        let mut g = stats();
        // Without the driver's engine there is nothing to set.
        g.set_core(Some(40.0));
        assert_eq!(g.engines, [Some(1.0)]);
        Arc::make_mut(&mut g.info).engines.push(NVIDIA_CORE.into());
        g.engines = unread(&g.info.engines);
        assert_eq!(g.engines, [Some(0.0), None]);
        g.set_core(Some(0.0));
        assert_eq!(g.engines, [Some(0.0), Some(0.0)]);
        // Written out and read back, both stay what they are.
        for core in [None, Some(0.0)] {
            g.set_core(core);
            let json = serde_json::to_string(&g).unwrap();
            let read: GpuStats = serde_json::from_str(&json).unwrap();
            assert_eq!(read.engines, [Some(0.0), core]);
        }
    }
    #[cfg(windows)]
    #[test]
    fn an_adapter_left_alone_keeps_its_last_driver_reading() {
        for core in [None, Some(0.0)] {
            let mut g = stats();
            Arc::make_mut(&mut g.info).engines.push(NVIDIA_CORE.into());
            g.engines = vec![Some(1.0), core];
            let kept = DriverReadings::of(&g);
            g.engines = unread(&g.info.engines);
            kept.apply(&mut g);
            assert_eq!(g.engines, [Some(0.0), core]);
        }
    }
}
