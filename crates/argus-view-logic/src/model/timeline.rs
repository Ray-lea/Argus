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

/// Whole-machine power in watts, as far as the readings reach: the CPU
/// package (or its cores) plus each discrete GPU's board power, and the
/// battery's net power while plugged in; on battery alone, the battery's
/// discharge power. The processor graphics are left out: the CPU package
/// already counts them, and their readings come from the same rails. A card
/// that only reports its chip is left out too, as that is less than the card.
/// A part that cannot be read counts as nothing, but at least one has to be
/// read; on battery alone the battery's own reading is the total, so an
/// unknown rate leaves it unknown rather than falling back to the CPU and the
/// cards.
pub fn total_power(hw: &Hardware) -> Option<f64> {
    use argus_core::hardware::GpuPowerSource;
    let usable = |v: f64| v.is_finite() && v >= 0.;
    let cpu = hw
        .power
        .package
        .map(f64::from)
        .filter(|v| usable(*v))
        .or_else(|| hw.power.cores.map(f64::from).filter(|v| usable(*v)));
    // A board power covers the whole card, memory included, so it is added
    // as it is; the CPU's memory rail is not counted again. Readings of the
    // processor graphics (`Rapl`, `RaplMsr`, `AdlGfx`) and of an Intel
    // integrated adapter are part of the CPU package's domain, not a card's.
    // `AdlChip` and `IgclChip` cover only the GPU chip, not the card, so they
    // would understate it; the card counts as nothing instead.
    let gpus = hw
        .gpus
        .iter()
        .filter(|gpu| !gpu.info.intel_integrated)
        .filter(|gpu| {
            !matches!(
                gpu.power_source,
                Some(
                    GpuPowerSource::Rapl
                        | GpuPowerSource::RaplMsr
                        | GpuPowerSource::AdlGfx
                        | GpuPowerSource::AdlChip
                        | GpuPowerSource::IgclChip
                )
            )
        })
        .filter_map(|gpu| gpu.board_power.map(f64::from))
        .filter(|v| usable(*v))
        .collect::<Vec<_>>();
    let battery = battery_power(&hw.batteries).filter(|v| v.is_finite());
    // On battery alone the battery's output is the whole machine's draw; the
    // CPU and the cards would only repeat part of it.
    if !hw.batteries.is_empty() && hw.batteries.iter().all(|battery| !battery.plugged_in) {
        return battery.map(f64::abs);
    }
    if cpu.is_none() && gpus.is_empty() && battery.is_none() {
        return None;
    }
    // The battery's rate is signed: while plugged in, a negative one means the
    // battery is helping the adapter, so the adapter's share is the net sum.
    let total = cpu.unwrap_or(0.) + gpus.iter().sum::<f64>() + battery.unwrap_or(0.);
    total.is_finite().then_some(total)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SeriesKey {
    SystemCpu,
    SystemCpuKernel,
    CoreCpu(usize),
    CoreKernel(usize),
    SystemMemUsed,
    TotalsDisk,
    TotalsNetwork,
    TotalsGpu,
    TotalsBatteryPower,
    TotalsTotalPower,
    CpuTemperature,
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
    GpuFanRpm(String),
    GpuPower(String),
    GpuBoardPower(String),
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
            "totals.batteryPower" => Some(Self::TotalsBatteryPower),
            "totals.totalPower" => Some(Self::TotalsTotalPower),
            "derived.cpuTemperature" => Some(Self::CpuTemperature),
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
            "fanRpm" => Some(Self::GpuFanRpm(id.to_owned())),
            "power" => Some(Self::GpuPower(id.to_owned())),
            "boardPower" => Some(Self::GpuBoardPower(id.to_owned())),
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

/// Rolling CPU and memory of one process or app, aligned with the end of `Timeline::times`.
#[derive(Default)]
pub(super) struct Usage {
    /// Newest last; NaN marks an unknown sample.
    cpu: VecDeque<f64>,
    mem: VecDeque<f64>,
    /// The app row a process belongs to (`AppKeys`), worked out again when
    /// processes start or exit or their path, WebView or package details
    /// arrive or change (`origin`).
    app: Option<String>,
    origin: (usize, bool, bool, bool),
    tick: u64,
    /// A process's session, which it keeps for life.
    session: Option<u32>,
    /// An app's usage: the user group its members last all belonged to.
    owner: String,
}

impl Usage {
    fn push(&mut self, cpu: f64, mem: f64, keep: usize) {
        self.cpu.push_back(cpu);
        self.mem.push_back(mem);
        while self.cpu.len() > keep {
            self.cpu.pop_front();
            self.mem.pop_front();
        }
        let cap_limit = keep.saturating_mul(2).max(16);
        if self.cpu.capacity() > cap_limit {
            self.cpu.shrink_to(keep.max(8));
        }
        if self.mem.capacity() > cap_limit {
            self.mem.shrink_to(keep.max(8));
        }
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
    /// Capacity of the sample deques, independent of hash-table buckets and strings.
    pub fn memory_snapshot(&self) -> serde_json::Value {
        let shared_groups: usize = self.shared.values().map(Vec::len).sum();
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
            list.push_back((now, Some(value)));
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
            if let Some(v) = gpu.fan_rpm.map(f64::from) {
                push_some(SeriesKey::GpuFanRpm(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.power) {
                push_some(SeriesKey::GpuPower(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.board_power) {
                push_some(SeriesKey::GpuBoardPower(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.clock_mhz) {
                push_some(SeriesKey::GpuClockMhz(id.clone()), v);
            }
            if let Some(v) = finite_opt(gpu.memory_clock_mhz) {
                push_some(SeriesKey::GpuMemoryClockMhz(id.clone()), v);
            }
            for (ei, &val) in gpu.engines.iter().enumerate() {
                if let Some(v) = finite(val) {
                    push_some(SeriesKey::GpuEngine(id.clone(), ei), v);
                }
            }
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
        if let Some(v) = total_power(hw) {
            push_some(SeriesKey::TotalsTotalPower, v);
        }

        self.push_usage(snapshot, now, oldest);
        let keep = self.times.len();
        let sample_cap_limit = keep.saturating_mul(2).max(16);
        self.samples.retain(|_, list| {
            if list.back().map(|p| p.0) != Some(now) {
                list.push_back((now, None));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
            let alive = list.iter().any(|(_, v)| v.is_some());
            if alive && list.capacity() > sample_cap_limit {
                list.shrink_to(list.len().max(8));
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
        self.times.push_back(now);
        while self.times.len() > 2 && self.times[1] < oldest {
            self.times.pop_front();
        }
        let keep = self.times.len();
        let time_cap_limit = keep.saturating_mul(2).max(16);
        if self.times.capacity() > time_cap_limit {
            self.times.shrink_to(keep.max(8));
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        // A process's app row can change as others start or exit (its
        // same-name parent ending) and as its own or a parent's package and
        // WebView2 details arrive (`origin`): then every row is worked out again.
        let mut regroup = false;
        for p in &snapshot.processes {
            let usage = if let Some(key) = p.instance_key.as_deref()
                && self.processes.contains_key(key)
            {
                self.processes.get_mut(key).expect("checked process key")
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
            let origin = (
                p.path.as_deref().map_or(0, str::len),
                p.web_view.is_none(),
                p.app_id.is_none(),
                p.package.is_none(),
            );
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
            usage.push(cpu, mem, keep);
        }
        let before = self.processes.len();
        self.processes.retain(|_, usage| usage.tick == tick);
        regroup |= self.processes.len() != before;
        if regroup {
            let keys = AppKeys::of(&snapshot.processes);
            for (index, p) in snapshot.processes.iter().enumerate() {
                let usage = if let Some(id) = p.instance_key.as_deref()
                    && self.processes.contains_key(id)
                {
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
        let mut totals: HashMap<&str, (f64, f64, usize, bool)> = HashMap::new();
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
            if !self.groups.contains_key(app) {
                self.groups.insert(app.to_owned(), Usage::default());
            }
            if let Some(usage) = self.groups.get_mut(app) {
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
                usage.push(cpu, mem, keep);
            }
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
            usage.push(cpu, mem, keep);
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
    fn total_power_adds_cpu_discrete_gpus_and_the_battery() {
        use argus_core::hardware::{BatteryStats, CpuPower, GpuInfo, GpuStats};
        let gpu = |integrated: bool, watts: Option<f32>| {
            let mut info = GpuInfo::default();
            info.intel_integrated = integrated;
            GpuStats {
                info: Arc::new(info),
                board_power: watts,
                ..Default::default()
            }
        };
        // A card whose reading is of its graphics domain, not the whole card.
        let graphics =
            |source: argus_core::hardware::GpuPowerSource, watts: Option<f32>| GpuStats {
                board_power: watts,
                power_source: Some(source),
                ..Default::default()
            };
        let battery = |rate: i32, plugged_in: bool| BatteryStats {
            rate: Some(rate),
            plugged_in,
            ..Default::default()
        };
        let hardware = |package: Option<f32>,
                        cores: Option<f32>,
                        gpus: Vec<GpuStats>,
                        batteries: Vec<BatteryStats>| Hardware {
            power: CpuPower {
                package,
                cores,
                ..Default::default()
            },
            gpus,
            batteries,
            ..Default::default()
        };

        // Plugged in: the CPU, the discrete card, and what the battery takes;
        // the processor graphics are left out, as the CPU package counts them.
        let plugged = hardware(
            Some(25.0),
            None,
            vec![gpu(false, Some(120.0)), gpu(true, Some(4.0))],
            vec![battery(15_000, true)],
        );
        assert_eq!(total_power(&plugged), Some(160.0));
        // Plugged in and discharging: the battery helps the adapter, so its
        // signed rate reduces the sum instead of adding to it.
        let helping = hardware(
            Some(25.0),
            None,
            vec![gpu(false, Some(120.0))],
            vec![battery(-15_000, true)],
        );
        assert_eq!(total_power(&helping), Some(130.0));
        // Full: no current into the battery, so the CPU and the card alone.
        let full = hardware(
            Some(25.0),
            None,
            vec![gpu(false, Some(120.0))],
            vec![battery(0, true)],
        );
        assert_eq!(total_power(&full), Some(145.0));
        // On battery alone the discharge power is the whole machine's.
        let alone = hardware(
            Some(25.0),
            None,
            vec![gpu(false, Some(120.0))],
            vec![battery(-18_000, false)],
        );
        assert_eq!(total_power(&alone), Some(18.0));
        // No battery: the CPU and the card.
        let desktop = hardware(Some(30.0), None, vec![gpu(false, Some(200.0))], vec![]);
        assert_eq!(total_power(&desktop), Some(230.0));
        // Cores stand in for a package; a card without a reading is left out.
        let cores = hardware(
            None,
            Some(12.5),
            vec![gpu(false, Some(60.0)), gpu(false, None)],
            vec![],
        );
        assert_eq!(total_power(&cores), Some(72.5));
        // The processor graphics' rails belong to the CPU package: counted
        // once, through the package, and not again as a card.
        let rails = hardware(
            Some(20.0),
            None,
            vec![
                graphics(argus_core::hardware::GpuPowerSource::Rapl, Some(3.0)),
                graphics(argus_core::hardware::GpuPowerSource::RaplMsr, Some(4.0)),
                graphics(argus_core::hardware::GpuPowerSource::AdlGfx, Some(5.0)),
                graphics(argus_core::hardware::GpuPowerSource::Nvml, Some(90.0)),
            ],
            vec![],
        );
        assert_eq!(total_power(&rails), Some(110.0));
        // A chip-only reading is less than the card, so it is left out rather
        // than understating the machine; the card counts as nothing.
        let chips = hardware(
            Some(20.0),
            None,
            vec![
                graphics(argus_core::hardware::GpuPowerSource::AdlChip, Some(40.0)),
                graphics(argus_core::hardware::GpuPowerSource::IgclChip, Some(30.0)),
                graphics(argus_core::hardware::GpuPowerSource::AdlBoard, Some(50.0)),
            ],
            vec![],
        );
        assert_eq!(total_power(&chips), Some(70.0));
        let chip_only = hardware(
            None,
            None,
            vec![graphics(
                argus_core::hardware::GpuPowerSource::AdlChip,
                Some(40.0),
            )],
            vec![],
        );
        assert_eq!(total_power(&chip_only), None);
        // Nothing usable: unknown, not zero.
        assert_eq!(total_power(&Hardware::default()), None);
        // A battery whose rate is unknown leaves the rest as it is.
        let unknown_battery = hardware(
            Some(20.0),
            None,
            vec![],
            vec![BatteryStats {
                rate: None,
                plugged_in: true,
                ..Default::default()
            }],
        );
        assert_eq!(total_power(&unknown_battery), Some(20.0));
        // On battery alone an unknown rate is unknown: the CPU and the card
        // are only part of the draw and must not stand in for it.
        let unknown_alone = hardware(
            Some(20.0),
            None,
            vec![gpu(false, Some(60.0))],
            vec![BatteryStats {
                rate: None,
                plugged_in: false,
                ..Default::default()
            }],
        );
        assert_eq!(total_power(&unknown_alone), None);
        // A part that cannot be read counts as nothing while another can.
        let no_cpu = hardware(None, None, vec![gpu(false, Some(60.0))], vec![]);
        assert_eq!(total_power(&no_cpu), Some(60.0));
        let no_cpu_plugged = hardware(
            None,
            None,
            vec![],
            vec![BatteryStats {
                rate: Some(9_000),
                plugged_in: true,
                ..Default::default()
            }],
        );
        assert_eq!(total_power(&no_cpu_plugged), Some(9.0));

        let mut timeline = Timeline::new();
        timeline.push(
            &Snapshot {
                timestamp: 1,
                hardware: plugged,
                ..Default::default()
            },
            1000.,
        );
        assert_eq!(
            timeline.points(&SeriesKey::TotalsTotalPower).unwrap(),
            [(1., Some(160.0))]
        );
    }
}
