use std::collections::{HashMap, VecDeque};

use argus_core::Snapshot;
use argus_core::hardware::Hardware;

use super::process_rows::split_scope;
use super::user_groups::UserGroups;
use super::{AppKeys, disk_rate, identity};

pub const CPU_TEMPERATURE_SERIES: &str = "derived.cpuTemperature";

/// Match the live figure for each sample, before the available source changes.
pub fn cpu_temperature(hw: &Hardware) -> Option<f64> {
    let sensors = hw.cpu_sensors.as_ref()?;
    sensors
        .package_celsius
        .map(f64::from)
        .filter(|v| v.is_finite())
        .or_else(|| {
            sensors
                .core_temperatures
                .iter()
                .map(|core| f64::from(core.celsius))
                .filter(|v| v.is_finite())
                .reduce(f64::max)
        })
}

/// Net battery power across all batteries in watts: negative while
/// discharging (whole-system DC draw on battery), positive while charging,
/// 0 when idle/full. A missing rate makes the net power unknown.
pub fn battery_power(batteries: &[argus_core::hardware::BatteryStats]) -> Option<f64> {
    batteries.first()?;
    let sum_mw = batteries
        .iter()
        .map(|battery| battery.rate.map(i64::from))
        .sum::<Option<i64>>()?;
    Some(sum_mw as f64 / 1000.0)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKey {
    SystemCpu,
    SystemCpuKernel,
    CoreCpu(usize),
    CoreKernel(usize),
    /// A NUMA node's mean processor usage, by node number.
    NumaNodeCpu(u16),
    /// The kernel portion of a NUMA node's mean processor usage.
    NumaNodeKernel(u16),
    SystemMemUsed,
    TotalsDisk,
    TotalsNetwork,
    TotalsGpu,
    TotalsNpu,
    TotalsBatteryPower,
    CpuTemperature,
    /// The hottest memory module's.
    MemoryTemperature,
    /// A motherboard fan, by its channel.
    BoardFan(u8),
    CpuMhz,
    PowerPackage,
    PowerCores,
    PowerGraphics,
    PowerMemory,
    DiskActive(u32),
    DiskRead(u32),
    DiskWrite(u32),
    DiskResponseMs(u32),
    DiskTemperature(u32),
    NicRx(String),
    NicTx(String),
    GpuUtil(String),
    GpuEngine(String, usize),
    GpuDedicatedUsed(String),
    GpuSharedUsed(String),
    GpuTemperature(String),
    GpuHotspot(String),
    GpuMemoryTemperature(String),
    GpuFanRpm(String),
    GpuPower(String),
    GpuBoardPower(String),
    GpuInstantPower(String),
    GpuAveragePower(String),
    GpuClockMhz(String),
    GpuMemoryClockMhz(String),
    NpuUtil(String),
    BatteryPercent(String),
    BatteryRate(String),
    BatteryCapacity(String),
    BatteryVoltage(String),
    BatteryTemperature(String),
    ProcessCpu(String),
    ProcessMem(String),
    GroupCpu(String),
    GroupMem(String),
}

impl SeriesKey {
    /// Resolves a legacy dotted path against `snapshot`, mapping array slots
    /// on disks/nics/gpus/npus/batteries to their stable device identities.
    pub fn from_path(snapshot: &Snapshot, path: &str) -> Option<Self> {
        if let Some(rest) = path.strip_prefix("hardware.") {
            let mut parts = rest.split('.');
            let collection = parts.next()?;
            if matches!(collection, "disks" | "nics" | "gpus" | "npus" | "batteries") {
                let slot = parts.next()?;
                let remainder: Vec<_> = parts.collect();
                let tail = remainder.join(".");
                if let Ok(index) = slot.parse::<usize>() {
                    return match collection {
                        "disks" => {
                            let disk = snapshot.hardware.disks.get(index)?;
                            Self::disk_field(disk.info.index, &tail)
                        }
                        "nics" => {
                            let nic = snapshot.hardware.nics.get(index)?;
                            Self::nic_field(&nic.info.id, &tail)
                        }
                        "gpus" => {
                            let gpu = snapshot.hardware.gpus.get(index)?;
                            Self::gpu_field(&gpu.info.id, &tail)
                        }
                        "npus" => {
                            let npu = snapshot.hardware.npus.get(index)?;
                            (tail == "util").then(|| Self::NpuUtil(npu.id.clone()))
                        }
                        "batteries" => {
                            let bat = snapshot.hardware.batteries.get(index)?;
                            Self::battery_field(&bat.info.id, &tail)
                        }
                        _ => None,
                    };
                }
            }
        }
        Self::parse(path)
    }

    /// Parses an already-stable key (such as `"system.cpu"`, `"process.<id>.cpu"`,
    /// or `"hardware.disks.<index>.active"`).
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "system.cpu" => Some(Self::SystemCpu),
            "system.cpuKernel" => Some(Self::SystemCpuKernel),
            "system.memUsed" => Some(Self::SystemMemUsed),
            "totals.disk" => Some(Self::TotalsDisk),
            "totals.network" => Some(Self::TotalsNetwork),
            "totals.gpu" => Some(Self::TotalsGpu),
            "totals.npu" => Some(Self::TotalsNpu),
            "totals.batteryPower" => Some(Self::TotalsBatteryPower),
            "derived.cpuTemperature" => Some(Self::CpuTemperature),
            "derived.memoryTemperature" => Some(Self::MemoryTemperature),
            "hardware.cpuMhz" => Some(Self::CpuMhz),
            "hardware.power.package" => Some(Self::PowerPackage),
            "hardware.power.cores" => Some(Self::PowerCores),
            "hardware.power.graphics" => Some(Self::PowerGraphics),
            "hardware.power.memory" => Some(Self::PowerMemory),
            _ => {
                if let Some(rest) = key.strip_prefix("system.cores.") {
                    return rest.parse::<usize>().ok().map(Self::CoreCpu);
                }
                if let Some(rest) = key.strip_prefix("system.coreKernel.") {
                    return rest.parse::<usize>().ok().map(Self::CoreKernel);
                }
                if let Some(rest) = key.strip_prefix("derived.boardFan.") {
                    return rest.parse::<u8>().ok().map(Self::BoardFan);
                }
                if let Some(rest) = key.strip_prefix("derived.numaNode.") {
                    let (node, metric) = rest.rsplit_once('.')?;
                    let node = node.parse::<u16>().ok()?;
                    return match metric {
                        "cpu" => Some(Self::NumaNodeCpu(node)),
                        "kernel" => Some(Self::NumaNodeKernel(node)),
                        _ => None,
                    };
                }
                if let Some(rest) = key.strip_prefix("process.") {
                    let (id, metric) = rest.rsplit_once('.')?;
                    return match metric {
                        "cpu" => Some(Self::ProcessCpu(id.to_owned())),
                        "mem" => Some(Self::ProcessMem(id.to_owned())),
                        _ => None,
                    };
                }
                if let Some(rest) = key.strip_prefix("group.") {
                    let (id, metric) = rest.rsplit_once('.')?;
                    return match metric {
                        "cpu" => Some(Self::GroupCpu(id.to_owned())),
                        "mem" => Some(Self::GroupMem(id.to_owned())),
                        _ => None,
                    };
                }
                if let Some(rest) = key.strip_prefix("hardware.disks.") {
                    let (id, field) = rest.split_once('.')?;
                    return Self::disk_field(id.parse::<u32>().ok()?, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.nics.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::nic_field(id, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.gpus.") {
                    if let Some((id, engine)) = rest.rsplit_once(".engines.") {
                        return Some(Self::GpuEngine(
                            id.to_owned(),
                            engine.parse::<usize>().ok()?,
                        ));
                    }
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::gpu_field(id, field);
                }
                if let Some(rest) = key.strip_prefix("hardware.npus.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return (field == "util").then(|| Self::NpuUtil(id.to_owned()));
                }
                if let Some(rest) = key.strip_prefix("hardware.batteries.") {
                    let (id, field) = rest.rsplit_once('.')?;
                    return Self::battery_field(id, field);
                }
                None
            }
        }
    }

    fn disk_field(index: u32, field: &str) -> Option<Self> {
        match field {
            "active" => Some(Self::DiskActive(index)),
            "read" => Some(Self::DiskRead(index)),
            "write" => Some(Self::DiskWrite(index)),
            "responseMs" => Some(Self::DiskResponseMs(index)),
            "temperature" => Some(Self::DiskTemperature(index)),
            _ => None,
        }
    }

    fn nic_field(id: &str, field: &str) -> Option<Self> {
        match field {
            "rx" => Some(Self::NicRx(id.to_owned())),
            "tx" => Some(Self::NicTx(id.to_owned())),
            _ => None,
        }
    }

    fn gpu_field(id: &str, field: &str) -> Option<Self> {
        if let Some(engine) = field.strip_prefix("engines.") {
            return Some(Self::GpuEngine(
                id.to_owned(),
                engine.parse::<usize>().ok()?,
            ));
        }
        match field {
            "util" => Some(Self::GpuUtil(id.to_owned())),
            "dedicatedUsed" => Some(Self::GpuDedicatedUsed(id.to_owned())),
            "sharedUsed" => Some(Self::GpuSharedUsed(id.to_owned())),
            "temperature" => Some(Self::GpuTemperature(id.to_owned())),
            "hotspot" => Some(Self::GpuHotspot(id.to_owned())),
            "memoryTemperature" => Some(Self::GpuMemoryTemperature(id.to_owned())),
            "fanRpm" => Some(Self::GpuFanRpm(id.to_owned())),
            "power" => Some(Self::GpuPower(id.to_owned())),
            "boardPower" => Some(Self::GpuBoardPower(id.to_owned())),
            "instantPower" => Some(Self::GpuInstantPower(id.to_owned())),
            "averagePower" => Some(Self::GpuAveragePower(id.to_owned())),
            "clockMhz" => Some(Self::GpuClockMhz(id.to_owned())),
            "memoryClockMhz" => Some(Self::GpuMemoryClockMhz(id.to_owned())),
            _ => None,
        }
    }

    fn battery_field(id: &str, field: &str) -> Option<Self> {
        match field {
            "percent" => Some(Self::BatteryPercent(id.to_owned())),
            "rate" => Some(Self::BatteryRate(id.to_owned())),
            "capacity" => Some(Self::BatteryCapacity(id.to_owned())),
            "voltage" => Some(Self::BatteryVoltage(id.to_owned())),
            "temperature" => Some(Self::BatteryTemperature(id.to_owned())),
            _ => None,
        }
    }
}

pub struct Timeline {
    pub samples: HashMap<SeriesKey, VecDeque<(f64, Option<f64>)>>,
    /// Sample times of the process and app histories, oldest first.
    times: VecDeque<f64>,
    /// CPU and private working set keyed by a stable process lifetime identity.
    processes: HashMap<String, Usage>,
    /// The same per app (group key): totals of whichever members ran at the time.
    groups: HashMap<String, Usage>,
    /// An app that runs for several users at once keeps a history for each of
    /// them too, by `UserGroup::id`, as long as it runs; an app of one user
    /// has its history in `groups`.
    pub(super) shared: HashMap<String, Vec<(String, Usage)>>,
    /// Counts pushes; usage not updated in the latest one belongs to an exited process.
    tick: u64,
}

/// Grouping inputs tracked per process; any change triggers an `AppKeys`
/// recomputation for the timeline.
#[derive(Default, PartialEq, Eq)]
struct ProcessOrigin {
    path_len: usize,
    has_web_view: bool,
    web_view_host: Option<(u32, argus_core::ProcessBirthMs)>,
    has_app_id: bool,
    has_package: bool,
    package_apps: Option<u16>,
    in_apps: bool,
    detaches_from_parent: bool,
    console_host_pid: Option<u32>,
    windows_core: bool,
    non_aggregatable: bool,
}

/// Rolling CPU and memory of one process or app, aligned with the end of `Timeline::times`.
#[derive(Default)]
pub(super) struct Usage {
    /// Newest last; NaN marks an unknown sample.
    cpu: VecDeque<f64>,
    mem: VecDeque<f64>,
    /// The app row a process belongs to (`AppKeys`), worked out again when
    /// processes start or exit or their path, WebView, package, manifest app
    /// count, window, fixed-isolation or core-system status changes (`origin`).
    app: Option<String>,
    origin: ProcessOrigin,
    tick: u64,
    /// A process's session, which it keeps for life.
    session: Option<u32>,
    /// An app's usage: the user group its members last all belonged to.
    owner: String,
}

// The window spans 64 intervals plus a margin and one predecessor. Add
// a size just above each power of two starting at 64, so steady streams
// need 72 slots (144 at twice the rate). A burst then grows to the next
// regular size, e.g. 72 -> 128, instead of doubling the extra space too.
fn sample_capacity(required: usize) -> usize {
    let full = required.max(8).next_power_of_two();
    let compact = full / 2 + full / 16;
    if full > 64 && required <= compact {
        compact
    } else {
        full
    }
}

fn append_sample<T>(values: &mut VecDeque<T>, value: T) {
    let len = values.len();
    if len == values.capacity() && len >= 64 {
        values.reserve_exact(sample_capacity(len + 1) - len);
    }
    values.push_back(value);
}

impl Usage {
    fn push(&mut self, cpu: f64, mem: f64, keep: usize, cap_limit: usize) {
        while self.cpu.len() >= keep.max(1) {
            self.cpu.pop_front();
            self.mem.pop_front();
        }
        append_sample(&mut self.cpu, cpu);
        append_sample(&mut self.mem, mem);
        if self.cpu.capacity() > cap_limit {
            self.cpu.shrink_to(cap_limit);
        }
        if self.mem.capacity() > cap_limit {
            self.mem.shrink_to(cap_limit);
        }
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    fn sample_sizes(&self) -> (usize, usize, usize, usize, usize) {
        let histories = self.processes.values().chain(self.groups.values()).chain(
            self.shared
                .values()
                .flat_map(|groups| groups.iter().map(|(_, usage)| usage)),
        );
        let (mut usage_values, mut usage_capacity) = (0, 0);
        for usage in histories {
            usage_values += usage.cpu.len() + usage.mem.len();
            usage_capacity += usage.cpu.capacity() + usage.mem.capacity();
        }
        let metric_points: usize = self.samples.values().map(VecDeque::len).sum();
        let metric_capacity: usize = self.samples.values().map(VecDeque::capacity).sum();
        let capacity_bytes = (usage_capacity + self.times.capacity()) * size_of::<f64>()
            + metric_capacity * size_of::<(f64, Option<f64>)>();
        (
            usage_values,
            usage_capacity,
            metric_points,
            metric_capacity,
            capacity_bytes,
        )
    }

    /// Stored values and capacity of the sample deques, excluding shared keys.
    pub fn sample_memory(&self) -> (usize, usize) {
        let (usage, _, metrics, _, bytes) = self.sample_sizes();
        (usage + metrics, bytes)
    }

    pub fn memory_snapshot(&self) -> serde_json::Value {
        let shared_groups: usize = self.shared.values().map(Vec::len).sum();
        let (usage_values, usage_capacity, metric_points, metric_capacity, capacity_bytes) =
            self.sample_sizes();
        serde_json::json!({
            "metricSeries":self.samples.len(), "metricPoints":metric_points, "metricCapacity":metric_capacity,
            "processHistories":self.processes.len(), "groupHistories":self.groups.len(), "sharedGroupHistories":shared_groups,
            "usageValues":usage_values, "usageCapacity":usage_capacity, "timestamps":self.times.len(),
            "timestampCapacity":self.times.capacity(), "sampleCapacityBytes":capacity_bytes
        })
    }

    pub fn new() -> Self {
        Self {
            samples: HashMap::new(),
            times: VecDeque::new(),
            processes: HashMap::new(),
            groups: HashMap::new(),
            shared: HashMap::new(),
            tick: 0,
        }
    }

    /// A series by key: device metrics, or `ProcessCpu`/`ProcessMem` and
    /// `GroupCpu`/`GroupMem`, which every live process and app keeps from
    /// its first sample, so a newly selected row's charts are already full.
    pub fn points(&self, key: &SeriesKey) -> Option<Vec<(f64, Option<f64>)>> {
        let points = |usage: &Usage, mem: bool| {
            let values = if mem { &usage.mem } else { &usage.cpu };
            let skip = self.times.len().saturating_sub(values.len());
            Some(
                self.times
                    .iter()
                    .skip(skip)
                    .zip(values)
                    .map(|(&at, &value)| (at, (!value.is_nan()).then_some(value)))
                    .collect(),
            )
        };
        match key {
            SeriesKey::ProcessCpu(id) => points(self.processes.get(id)?, false),
            SeriesKey::ProcessMem(id) => points(self.processes.get(id)?, true),
            SeriesKey::GroupCpu(id) | SeriesKey::GroupMem(id) => {
                let mem = matches!(key, SeriesKey::GroupMem(_));
                let (app, user) = split_scope(id);
                if let Some(user) = user
                    && let Some(users) = self.shared.get(app)
                {
                    return points(&users.iter().find(|(id, _)| id == user)?.1, mem);
                }
                // An app of one user: all of it is that user's.
                points(self.groups.get(app)?, mem)
            }
            _ => self
                .samples
                .get(key)
                .map(|list| list.iter().copied().collect()),
        }
    }

    /// Maximum finite reading in `key`'s current rolling window without
    /// allocating a points vector.
    pub fn max_value(&self, key: &SeriesKey) -> f64 {
        let max_usage = |usage: &Usage, mem: bool| {
            let values = if mem { &usage.mem } else { &usage.cpu };
            values
                .iter()
                .copied()
                .filter(|v| !v.is_nan())
                .fold(0., f64::max)
        };
        match key {
            SeriesKey::ProcessCpu(id) => self.processes.get(id).map_or(0., |u| max_usage(u, false)),
            SeriesKey::ProcessMem(id) => self.processes.get(id).map_or(0., |u| max_usage(u, true)),
            SeriesKey::GroupCpu(id) | SeriesKey::GroupMem(id) => {
                let mem = matches!(key, SeriesKey::GroupMem(_));
                let (app, user) = split_scope(id);
                if let Some(user) = user
                    && let Some(users) = self.shared.get(app)
                {
                    return users
                        .iter()
                        .find(|(uid, _)| uid == user)
                        .map_or(0., |(_, u)| max_usage(u, mem));
                }
                self.groups.get(app).map_or(0., |u| max_usage(u, mem))
            }
            _ => self.samples.get(key).map_or(0., |list| {
                list.iter().filter_map(|(_, v)| *v).fold(0., f64::max)
            }),
        }
    }

    pub fn push(&mut self, snapshot: &Snapshot, interval: f64) {
        let now = snapshot.timestamp as f64;
        if !now.is_finite() {
            return;
        }
        let last = self
            .samples
            .values()
            .find_map(|v| v.back().map(|p| p.0))
            .or_else(|| self.times.back().copied());
        if last == Some(now) {
            return;
        }
        if last.is_some_and(|previous| now < previous) {
            self.samples.clear();
            self.times.clear();
            self.processes.clear();
            self.groups.clear();
            self.shared.clear();
        }
        let oldest = now - interval * 64. - 250.;
        // Samples further apart than the interval (the slower cadence while the
        // window is minimized or in the tray, a pause, a missed sample) join up,
        // while only an unknown reading breaks a curve. Existing series that
        // report `None` on this sample receive `(now, None)` in `retain` below,
        // so `record_lazy` skips `String` cloning when `value` is `None`.
        let finite = |v: f32| {
            let v = f64::from(v);
            v.is_finite().then_some(v)
        };
        let finite_opt = |v: Option<f32>| v.and_then(finite);
        let samples = &mut self.samples;
        let mut push_some = |key: SeriesKey, value: f64| {
            let list = samples.entry(key).or_default();
            if list.back().map(|p| p.0) == Some(now) {
                if let Some(back) = list.back_mut() {
                    back.1 = Some(value);
                }
                return;
            }
            append_sample(list, (now, Some(value)));
            while list.len() > 2 && list[1].0 < oldest {
                list.pop_front();
            }
        };

        let sys = &snapshot.system;
        if let Some(v) = finite(sys.cpu) {
            push_some(SeriesKey::SystemCpu, v);
        }
        if let Some(v) = finite(sys.cpu_kernel) {
            push_some(SeriesKey::SystemCpuKernel, v);
        }
        for (i, &val) in sys.cores.iter().enumerate() {
            if let Some(v) = finite_opt(val) {
                push_some(SeriesKey::CoreCpu(i), v);
            }
        }
        for (i, &val) in sys.core_kernel.iter().enumerate() {
            if let Some(v) = finite_opt(val) {
                push_some(SeriesKey::CoreKernel(i), v);
            }
        }
        push_some(SeriesKey::SystemMemUsed, sys.mem_used as f64);

        let hw = &snapshot.hardware;
        // Each NUMA node's own mean, for the views that group the logical
        // processors by node: a node's curve is the mean of its processors,
        // never a share of the machine's total.
        for node in crate::numa::nodes(&hw.cpu) {
            if let Some(v) = crate::numa::utilization(&node, &sys.cores) {
                push_some(SeriesKey::NumaNodeCpu(node.node), f64::from(v));
            }
            if let Some(v) = crate::numa::kernel_share(&node, &sys.core_kernel) {
                push_some(SeriesKey::NumaNodeKernel(node.node), f64::from(v));
            }
        }
        if let Some(v) = hw.cpu_mhz.map(f64::from) {
            push_some(SeriesKey::CpuMhz, v);
        }
        if let Some(v) = finite_opt(hw.power.package) {
            push_some(SeriesKey::PowerPackage, v);
        }
        if let Some(v) = finite_opt(hw.power.cores) {
            push_some(SeriesKey::PowerCores, v);
        }
        if let Some(v) = finite_opt(hw.power.graphics) {
            push_some(SeriesKey::PowerGraphics, v);
        }
        if let Some(v) = finite_opt(hw.power.memory) {
            push_some(SeriesKey::PowerMemory, v);
        }

        for disk in &hw.disks {
            let idx = disk.info.index;
            if let Some(v) = finite_opt(disk.active) {
                push_some(SeriesKey::DiskActive(idx), v);
            }
            if let Some(v) = disk.read.map(|v| v as f64) {
                push_some(SeriesKey::DiskRead(idx), v);
            }
            if let Some(v) = disk.write.map(|v| v as f64) {
                push_some(SeriesKey::DiskWrite(idx), v);
            }
            if let Some(v) = finite_opt(disk.response_ms) {
                push_some(SeriesKey::DiskResponseMs(idx), v);
            }
            if let Some(v) = finite_opt(disk.temperature) {
                push_some(SeriesKey::DiskTemperature(idx), v);
            }
        }
        for nic in &hw.nics {
            let id = &nic.info.id;
            push_some(SeriesKey::NicRx(id.clone()), nic.rx as f64);
            push_some(SeriesKey::NicTx(id.clone()), nic.tx as f64);
        }
        for gpu in &hw.gpus {
            let id = &gpu.info.id;
            if let Some(v) = finite(gpu.util) {
                push_some(SeriesKey::GpuUtil(id.clone()), v);
            }
            push_some(
                SeriesKey::GpuDedicatedUsed(id.clone()),
                gpu.dedicated_used as f64,
            );
            push_some(SeriesKey::GpuSharedUsed(id.clone()), gpu.shared_used as f64);
            if let Some(v) = finite_opt(gpu.temperature) {
                push_some(SeriesKey::GpuTemperature(id.clone()), v);
            }
            if let Some(details) = gpu.details.as_deref() {
                if let Some(v) = finite_opt(details.hotspot_c) {
                    push_some(SeriesKey::GpuHotspot(id.clone()), v);
                }
                if let Some(v) = finite_opt(details.memory_c) {
                    push_some(SeriesKey::GpuMemoryTemperature(id.clone()), v);
                }
            }
            if let Some(v) = gpu.fan_rpm.map(f64::from) {
                push_some(SeriesKey::GpuFanRpm(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.power) {
                push_some(SeriesKey::GpuPower(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.board_power) {
                push_some(SeriesKey::GpuBoardPower(id.clone()), v);
            }
            if let Some(details) = gpu.details.as_deref().filter(|d| !d.power_held) {
                if let Some(v) = finite_opt(details.instant_watts) {
                    push_some(SeriesKey::GpuInstantPower(id.clone()), v);
                }
                if let Some(v) = finite_opt(details.average_watts) {
                    push_some(SeriesKey::GpuAveragePower(id.clone()), v);
                }
            }
            if let Some(v) = finite_opt(gpu.clock_mhz) {
                push_some(SeriesKey::GpuClockMhz(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.memory_clock_mhz) {
                push_some(SeriesKey::GpuMemoryClockMhz(id.clone()), v);
            }
            for (ei, &val) in gpu.engines.iter().enumerate() {
                if let Some(v) = finite_opt(val) {
                    push_some(SeriesKey::GpuEngine(id.clone(), ei), v);
                }
            }
        }
        if let Some(v) = hw
            .npus
            .iter()
            .filter_map(|n| finite_opt(n.util))
            .reduce(f64::max)
        {
            push_some(SeriesKey::TotalsNpu, v);
        }
        for npu in &hw.npus {
            if let Some(v) = finite_opt(npu.util) {
                push_some(SeriesKey::NpuUtil(npu.id.clone()), v);
            }
        }
        for bat in &hw.batteries {
            let id = &bat.info.id;
            if let Some(v) = finite(bat.percent) {
                push_some(SeriesKey::BatteryPercent(id.clone()), v);
            }
            if let Some(v) = bat.rate.map(f64::from) {
                push_some(SeriesKey::BatteryRate(id.clone()), v);
            }
            if let Some(v) = bat.capacity.map(f64::from) {
                push_some(SeriesKey::BatteryCapacity(id.clone()), v);
            }
            if let Some(v) = bat.voltage.map(f64::from) {
                push_some(SeriesKey::BatteryVoltage(id.clone()), v);
            }
            if let Some(v) = finite_opt(bat.temperature) {
                push_some(SeriesKey::BatteryTemperature(id.clone()), v);
            }
        }

        if let Some(v) = cpu_temperature(hw) {
            push_some(SeriesKey::CpuTemperature, v);
        }
        let memory = hw.memory_sensors.as_deref();
        if let Some(v) = memory.and_then(|memory| memory.hottest_celsius()) {
            push_some(SeriesKey::MemoryTemperature, f64::from(v));
        }
        for fan in hw.cpu_sensors.iter().flat_map(|s| &s.board_fans) {
            if let Some(v) = finite(fan.rpm) {
                push_some(SeriesKey::BoardFan(fan.channel), v);
            }
        }
        if let Some(v) = disk_rate(&hw.disks) {
            push_some(SeriesKey::TotalsDisk, v);
        }
        push_some(
            SeriesKey::TotalsNetwork,
            hw.nics.iter().map(|n| (n.rx + n.tx) as f64).sum(),
        );
        if let Some(v) = hw
            .gpus
            .iter()
            .filter_map(|g| finite(g.util))
            .reduce(f64::max)
        {
            push_some(SeriesKey::TotalsGpu, v);
        }
        if let Some(v) = battery_power(&hw.batteries) {
            push_some(SeriesKey::TotalsBatteryPower, v.abs());
        }

        self.push_usage(snapshot, now, oldest);
        let sample_cap_limit = sample_capacity(self.times.len() + 4);
        self.samples.retain(|_, list| {
            if list.back().map(|p| p.0) != Some(now) {
                append_sample(list, (now, None));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
            let alive = list.iter().any(|(_, v)| v.is_some());
            if alive && list.capacity() > sample_cap_limit {
                list.shrink_to(sample_cap_limit);
            }
            alive
        });
        let map_cap_limit = self.samples.len().saturating_mul(2).max(64);
        if self.samples.capacity() > map_cap_limit {
            self.samples.shrink_to(self.samples.len().max(32));
        }
    }

    /// Records every process and app, dropping exited ones.
    fn push_usage(&mut self, snapshot: &Snapshot, now: f64, oldest: f64) {
        // Sparse samples join up here too (see `push`).
        append_sample(&mut self.times, now);
        while self.times.len() > 2 && self.times[1] < oldest {
            self.times.pop_front();
        }
        let keep = self.times.len();
        // Reclaim the larger buffers after a cadence change. Leave room
        // for the next append and jitter so the queues do not oscillate.
        let cap_limit = sample_capacity(keep + 4);
        if self.times.capacity() > cap_limit {
            self.times.shrink_to(cap_limit);
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        // A process's app row can change as others start or exit (its
        // same-name parent ending) and as its own or a parent's package and
        // WebView2 details arrive (`origin`): then every row is worked out again.
        let mut regroup = false;
        for p in &snapshot.processes {
            let usage = if let Some(key) = p.instance_key.as_deref()
                && let Some(usage) = self.processes.get_mut(key)
            {
                usage
            } else {
                self.processes.entry(identity(p)).or_default()
            };
            if usage.tick == tick {
                continue;
            }
            usage.tick = tick;
            let fresh = usage.cpu.is_empty();
            if fresh {
                usage.session = Some(p.session_id);
            }
            let origin = ProcessOrigin {
                path_len: p.path.as_deref().map_or(0, str::len),
                has_web_view: p.web_view.is_some(),
                web_view_host: p
                    .web_view
                    .as_deref()
                    .and_then(|w| w.host_pid.zip(w.host_create_time)),
                has_app_id: p.app_id.is_some(),
                has_package: p.package.is_some(),
                package_apps: p.package_apps,
                in_apps: p.in_apps(),
                detaches_from_parent: p.detaches_from_parent(),
                console_host_pid: p.console_host_pid,
                windows_core: p.windows_core,
                non_aggregatable: p.is_non_aggregatable(),
            };
            if fresh || usage.origin != origin {
                usage.origin = origin;
                regroup = true;
            }
            let (cpu, mem) = if p.stale || p.sample_reused || p.counters_pending {
                (f64::NAN, f64::NAN)
            } else {
                let cpu = f64::from(p.cpu);
                (
                    if cpu.is_finite() { cpu } else { f64::NAN },
                    p.private_ws as f64,
                )
            };
            usage.push(cpu, mem, keep, cap_limit);
        }
        let before = self.processes.len();
        self.processes.retain(|_, usage| usage.tick == tick);
        regroup |= self.processes.len() != before;
        if regroup {
            let keys = AppKeys::of(&snapshot.processes);
            for (index, p) in snapshot.processes.iter().enumerate() {
                let usage = if let Some(id) = p.instance_key.as_deref() {
                    self.processes.get_mut(id)
                } else {
                    self.processes.get_mut(&identity(p))
                };
                let key = keys.get(index);
                if let Some(usage) = usage
                    && usage.app.as_deref() != Some(key)
                {
                    usage.app = Some(key.to_owned());
                }
            }
        }
        let proc_cap_limit = self.processes.len().saturating_mul(2).max(64);
        if self.processes.capacity() > proc_cap_limit {
            self.processes.shrink_to(self.processes.len().max(32));
        }
        // Missing process readings also leave a gap in their app's aggregate.
        let latest = |values: &VecDeque<f64>| values.back().copied().unwrap_or(f64::NAN);
        // Each app's totals, the user group of its first member and whether
        // another member belongs to another group.
        let users = UserGroups::new(&snapshot.sessions);
        let mut totals: HashMap<&str, (f64, f64, usize, bool)> =
            HashMap::with_capacity(self.groups.len());
        for usage in self.processes.values() {
            if let Some(app) = &usage.app {
                let group = users.group_of_session(usage.session);
                let sum = totals.entry(app).or_insert((0., 0., group, false));
                sum.0 += latest(&usage.cpu);
                sum.1 += latest(&usage.mem);
                sum.3 |= sum.2 != group;
            }
        }
        for (app, (cpu, mem, group, several)) in totals {
            let usage = match self.groups.get_mut(app) {
                Some(usage) => usage,
                None => self.groups.entry(app.to_owned()).or_default(),
            };
            if several {
                // Another user started the app: its history so far is
                // that of the user who ran it alone.
                if !self.shared.contains_key(app) {
                    let alone = (!usage.owner.is_empty()).then(|| {
                        (
                            usage.owner.clone(),
                            Usage {
                                cpu: usage.cpu.clone(),
                                mem: usage.mem.clone(),
                                ..Default::default()
                            },
                        )
                    });
                    self.shared
                        .insert(app.to_owned(), alone.into_iter().collect());
                }
            } else if usage.owner != users.groups[group].id {
                usage.owner.clone_from(&users.groups[group].id);
            }
            usage.tick = tick;
            usage.push(cpu, mem, keep, cap_limit);
        }
        self.groups.retain(|_, usage| usage.tick == tick);
        let group_cap_limit = self.groups.len().saturating_mul(2).max(64);
        if self.groups.capacity() > group_cap_limit {
            self.groups.shrink_to(self.groups.len().max(32));
        }
        if self.shared.is_empty() {
            if self.shared.capacity() > 16 {
                self.shared.shrink_to_fit();
            }
            return;
        }
        let mut sums: HashMap<(&str, usize), (f64, f64)> = HashMap::new();
        for usage in self.processes.values() {
            if let Some(app) = usage.app.as_deref()
                && self.shared.contains_key(app)
            {
                let sum = sums
                    .entry((app, users.group_of_session(usage.session)))
                    .or_default();
                sum.0 += latest(&usage.cpu);
                sum.1 += latest(&usage.mem);
            }
        }
        for ((app, group), (cpu, mem)) in sums {
            let Some(list) = self.shared.get_mut(app) else {
                continue;
            };
            let id = &users.groups[group].id;
            let index = list
                .iter()
                .position(|(user, _)| user == id)
                .unwrap_or_else(|| {
                    list.push((id.clone(), Usage::default()));
                    list.len() - 1
                });
            let usage = &mut list[index].1;
            usage.tick = tick;
            usage.push(cpu, mem, keep, cap_limit);
        }
        self.shared.retain(|_, list| {
            list.retain(|(_, usage)| usage.tick == tick);
            !list.is_empty()
        });
        let shared_cap_limit = self.shared.len().saturating_mul(2).max(16);
        if self.shared.capacity() > shared_cap_limit {
            self.shared.shrink_to(self.shared.len().max(8));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::{ProcessBirthMs, ProcessRow};
    use std::sync::Arc;

    #[test]
    fn numa_node_series_are_each_nodes_own_mean() {
        use argus_core::hardware::{CpuInfo, CpuThread};
        let mut t = Timeline::new();
        let mut s = Snapshot::default();
        let mut cpu = CpuInfo::default();
        // Two processors on node 0 and one on node 1.
        cpu.threads = [(0u16, 0u8, 0u16), (0, 1, 0), (0, 2, 1)]
            .map(|(group, processor, node)| CpuThread {
                group,
                processor,
                node: Some(node),
                ..Default::default()
            })
            .to_vec();
        s.hardware.cpu = Arc::new(cpu);
        for (i, (cores, kernel)) in [
            ([10f32, 30., 80.], [2f32, 6., 40.]),
            ([20., 40., 60.], [4., 8., 30.]),
        ]
        .into_iter()
        .enumerate()
        {
            s.timestamp = (i as i64 + 1) * 1000;
            s.system.cores = cores.map(Some).to_vec();
            s.system.core_kernel = kernel.map(Some).to_vec();
            t.push(&s, 1000.);
        }
        for (key, expected) in [
            (
                SeriesKey::NumaNodeCpu(0),
                [(1000., Some(20.)), (2000., Some(30.))],
            ),
            (
                SeriesKey::NumaNodeCpu(1),
                [(1000., Some(80.)), (2000., Some(60.))],
            ),
            (
                SeriesKey::NumaNodeKernel(0),
                [(1000., Some(4.)), (2000., Some(6.))],
            ),
            (
                SeriesKey::NumaNodeKernel(1),
                [(1000., Some(40.)), (2000., Some(30.))],
            ),
        ] {
            assert_eq!(t.points(&key).unwrap(), expected, "{key:?}");
        }
        // The keys the chart layer asks for.
        assert_eq!(
            SeriesKey::parse("derived.numaNode.0.cpu"),
            Some(SeriesKey::NumaNodeCpu(0))
        );
        assert_eq!(
            SeriesKey::parse("derived.numaNode.1.kernel"),
            Some(SeriesKey::NumaNodeKernel(1))
        );
        assert_eq!(SeriesKey::parse("derived.numaNode.0.memory"), None);
        // No node for a processor: no node series at all.
        let mut t = Timeline::new();
        let mut s = Snapshot::default();
        let mut cpu = CpuInfo::default();
        cpu.threads = vec![CpuThread::default()];
        s.hardware.cpu = Arc::new(cpu);
        s.timestamp = 1_000;
        s.system.cores = vec![Some(10.)];
        t.push(&s, 1000.);
        assert!(!t.samples.contains_key(&SeriesKey::NumaNodeCpu(0)));
        assert!(!t.samples.contains_key(&SeriesKey::NumaNodeKernel(0)));
    }

    #[test]
    fn gpu_detail_power_uses_adapter_id_and_preserves_idle_gaps() {
        use argus_core::hardware::{GpuDetails, GpuStats};
        let mut t = Timeline::new();
        let mut s = Snapshot::default();
        let mut gpu = GpuStats::default();
        Arc::make_mut(&mut gpu.info).id = "test".into();
        s.hardware.gpus.push(gpu);
        for (i, held) in [false, true, false].into_iter().enumerate() {
            s.timestamp = (i as i64 + 1) * 1000;
            s.hardware.gpus[0].details = Some(Arc::new(GpuDetails {
                instant_watts: Some(0.),
                average_watts: Some(18.),
                power_held: held,
                ..Default::default()
            }));
            t.push(&s, 1000.);
        }
        for (field, v) in [("averagePower", 18.), ("instantPower", 0.)] {
            let key = SeriesKey::from_path(&s, &format!("hardware.gpus.0.{field}")).unwrap();
            let values = t.points(&key).unwrap();
            assert_eq!(values, [(1000., Some(v)), (2000., None), (3000., Some(v))]);
        }
    }

    #[test]
    fn an_engine_without_a_reading_breaks_its_curve_only() {
        use argus_core::hardware::GpuStats;
        let mut t = Timeline::new();
        let mut s = Snapshot::default();
        let mut gpu = GpuStats::default();
        Arc::make_mut(&mut gpu.info).id = "test".into();
        s.hardware.gpus.push(gpu);
        for (i, core) in [Some(40.), None, Some(0.)].into_iter().enumerate() {
            s.timestamp = (i as i64 + 1) * 1000;
            s.hardware.gpus[0].engines = vec![Some(0.), core];
            t.push(&s, 1000.);
        }
        let curve = |engine| {
            t.points(&SeriesKey::GpuEngine("test".into(), engine))
                .unwrap()
        };
        assert_eq!(
            curve(0),
            [(1000., Some(0.)), (2000., Some(0.)), (3000., Some(0.))]
        );
        assert_eq!(
            curve(1),
            [(1000., Some(40.)), (2000., None), (3000., Some(0.))]
        );
    }

    #[test]
    fn rolling_series_keep_the_predecessor_and_grow_for_bursts() {
        let mut timeline = Timeline::new();
        let mut snap = Snapshot {
            processes: vec![ProcessRow {
                pid: 1,
                instance_key: Some(Arc::from("1:1000")),
                ..Default::default()
            }],
            ..Default::default()
        };
        let key = SeriesKey::ProcessCpu("1:1000".into());
        for step in 1..=180 {
            snap.timestamp = step * 1000;
            snap.processes[0].cpu = step as f32;
            snap.processes[0].stale = step == 155;
            timeline.push(&snap, 1000.);
        }
        let values = timeline.points(&key).unwrap();
        assert_eq!(values.len(), 66);
        assert_eq!(values[0], (115000., Some(115.)));
        assert_eq!(values[40], (155000., None));
        assert_eq!(values[65], (180000., Some(180.)));
        assert!(timeline.processes["1:1000"].cpu.capacity() <= 72);
        assert!(timeline.samples[&SeriesKey::SystemCpu].capacity() <= 72);
        assert!(
            timeline
                .groups
                .values()
                .all(|group| group.mem.capacity() <= 72)
        );
        for step in 1..=20 {
            snap.timestamp += 250;
            snap.processes[0].cpu = step as f32;
            timeline.push(&snap, 1000.);
        }
        let values = timeline.points(&key).unwrap();
        assert_eq!(values.len(), 81);
        assert_eq!(values[0], (120000., Some(120.)));
        assert_eq!(values[80], (185000., Some(20.)));
        assert_eq!(timeline.times.capacity(), 128);

        for _ in 0..160 {
            snap.timestamp += 500;
            timeline.push(&snap, 1000.);
        }
        assert_eq!(timeline.times.len(), 130);
        assert_eq!(timeline.times.capacity(), 144);
        assert_eq!(timeline.processes["1:1000"].cpu.len(), 130);
        for _ in 0..80 {
            snap.timestamp += 1000;
            timeline.push(&snap, 1000.);
        }
        assert_eq!(timeline.times.len(), 66);
        assert_eq!(timeline.times.capacity(), 72);
        assert_eq!(timeline.processes["1:1000"].cpu.capacity(), 72);
        assert_eq!(timeline.samples[&SeriesKey::SystemCpu].capacity(), 72);
    }

    #[test]
    fn burst_processes_and_slower_cadence_reclaim_excess_timeline_capacity() {
        let mut timeline = Timeline::new();
        let burst: Vec<ProcessRow> = (1..=300)
            .map(|pid| ProcessRow {
                pid,
                create_time: ProcessBirthMs(1_000),
                instance_key: Some(Arc::from(format!("{pid}:1000"))),
                name: Arc::from(format!("worker-{pid}.exe")),
                cpu: 1.5,
                private_ws: 4096,
                ..Default::default()
            })
            .collect();
        for step in 0..64 {
            let snap = Snapshot {
                timestamp: 100_000 + step * 1_000,
                processes: burst.clone(),
                ..Default::default()
            };
            timeline.push(&snap, 1_000.0);
        }
        assert!(timeline.processes.capacity() >= 300);
        assert!(timeline.times.capacity() >= 64);

        let steady = vec![burst[0].clone()];
        let snap = Snapshot {
            timestamp: 500_000,
            processes: steady,
            ..Default::default()
        };
        timeline.push(&snap, 1_000.0);
        assert!(timeline.processes.capacity() <= 64);
        assert!(timeline.groups.capacity() <= 64);
        assert!(timeline.times.capacity() <= 16);
        let survivor = &timeline.processes["1:1000"];
        assert!(survivor.cpu.capacity() <= 16);
        assert!(survivor.mem.capacity() <= 16);
    }

    #[test]
    fn battery_power_sums_rates_and_records_magnitude() {
        use argus_core::hardware::BatteryStats;

        let bat = |rate: Option<i32>| BatteryStats {
            rate,
            ..Default::default()
        };
        assert_eq!(battery_power(&[]), None);
        assert_eq!(battery_power(&[bat(None)]), None);
        assert_eq!(battery_power(&[bat(Some(-14500))]), Some(-14.5));
        assert_eq!(
            battery_power(&[bat(Some(-9200)), bat(Some(-5300))]),
            Some(-14.5)
        );
        assert_eq!(battery_power(&[bat(Some(45000)), bat(None)]), None);
        assert_eq!(
            battery_power(&[bat(Some(45000)), bat(Some(-5000))]),
            Some(40.0)
        );
        assert_eq!(battery_power(&[bat(Some(0))]), Some(0.0));

        let mut timeline = Timeline::new();
        for (at, rates) in [
            (1, vec![Some(-12500), Some(-2500)]),
            (2, vec![Some(40000)]),
            (3, vec![Some(0)]),
            (4, vec![None]),
        ] {
            timeline.push(
                &Snapshot {
                    timestamp: at,
                    hardware: Hardware {
                        batteries: rates.into_iter().map(bat).collect(),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                1000.,
            );
        }
        assert_eq!(
            timeline.points(&SeriesKey::TotalsBatteryPower).unwrap(),
            [
                (1., Some(15.0)),
                (2., Some(40.0)),
                (3., Some(0.0)),
                (4., None),
            ]
        );
    }

    #[test]
    fn opening_an_app_window_detaches_a_childs_timeline_from_its_launcher() {
        let mut timeline = Timeline::new();
        let launcher = ProcessRow {
            pid: 10,
            create_time: ProcessBirthMs(1_000),
            instance_key: Some(Arc::from("10:1000")),
            name: Arc::from("launcher.exe"),
            cpu: 2.0,
            private_ws: 1_000,
            ..Default::default()
        };
        let mut child = ProcessRow {
            pid: 20,
            ppid: 10,
            create_time: ProcessBirthMs(2_000),
            instance_key: Some(Arc::from("20:2000")),
            name: Arc::from("client.exe"),
            cpu: 5.0,
            private_ws: 4_000,
            ..Default::default()
        };
        timeline.push(
            &Snapshot {
                timestamp: 1_000,
                processes: vec![launcher.clone(), child.clone()],
                ..Default::default()
            },
            1_000.0,
        );
        assert_eq!(
            timeline.processes["20:2000"].app.as_deref(),
            Some("g:tree:10:1000")
        );

        child.app_window = true;
        timeline.push(
            &Snapshot {
                timestamp: 2_000,
                processes: vec![launcher, child],
                ..Default::default()
            },
            1_000.0,
        );
        assert_eq!(
            timeline.processes["20:2000"].app.as_deref(),
            Some("g:tree:20:2000")
        );
    }
}
