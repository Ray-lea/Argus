use std::collections::{HashMap, VecDeque};

use argus_core::Snapshot;
use argus_core::hardware::Hardware;

use super::process_rows::split_scope;
use super::user_groups::UserGroups;
use super::{application_key, disk_rate, identity};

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
    /// The app a process belongs to, when it can share an app row with others.
    /// A process without one is checked again in case its path or WebView
    /// details arrive later.
    app: Option<String>,
    origin: (usize, bool),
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
    }
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new()
    }
}

impl Timeline {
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
        // while only an unknown reading breaks a curve.
        let finite = |v: f32| {
            let v = f64::from(v);
            v.is_finite().then_some(v)
        };
        let finite_opt = |v: Option<f32>| v.and_then(finite);
        let samples = &mut self.samples;
        let mut record = |key: SeriesKey, value: Option<f64>| {
            if value.is_some() || samples.contains_key(&key) {
                let list = samples.entry(key).or_default();
                list.push_back((now, value));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
        };

        let sys = &snapshot.system;
        record(SeriesKey::SystemCpu, finite(sys.cpu));
        record(SeriesKey::SystemCpuKernel, finite(sys.cpu_kernel));
        for (i, &val) in sys.cores.iter().enumerate() {
            record(SeriesKey::CoreCpu(i), finite_opt(val));
        }
        for (i, &val) in sys.core_kernel.iter().enumerate() {
            record(SeriesKey::CoreKernel(i), finite_opt(val));
        }
        record(SeriesKey::SystemMemUsed, Some(sys.mem_used as f64));

        let hw = &snapshot.hardware;
        record(SeriesKey::CpuMhz, hw.cpu_mhz.map(f64::from));
        record(SeriesKey::PowerPackage, finite_opt(hw.power.package));
        record(SeriesKey::PowerCores, finite_opt(hw.power.cores));
        record(SeriesKey::PowerGraphics, finite_opt(hw.power.graphics));
        record(SeriesKey::PowerMemory, finite_opt(hw.power.memory));

        for disk in &hw.disks {
            let idx = disk.info.index;
            record(SeriesKey::DiskActive(idx), finite_opt(disk.active));
            record(SeriesKey::DiskRead(idx), disk.read.map(|v| v as f64));
            record(SeriesKey::DiskWrite(idx), disk.write.map(|v| v as f64));
            record(SeriesKey::DiskResponseMs(idx), finite_opt(disk.response_ms));
            record(
                SeriesKey::DiskTemperature(idx),
                finite_opt(disk.temperature),
            );
        }
        for nic in &hw.nics {
            let id = &nic.info.id;
            record(SeriesKey::NicRx(id.clone()), Some(nic.rx as f64));
            record(SeriesKey::NicTx(id.clone()), Some(nic.tx as f64));
        }
        for gpu in &hw.gpus {
            let id = &gpu.info.id;
            record(SeriesKey::GpuUtil(id.clone()), finite(gpu.util));
            record(
                SeriesKey::GpuDedicatedUsed(id.clone()),
                Some(gpu.dedicated_used as f64),
            );
            record(
                SeriesKey::GpuSharedUsed(id.clone()),
                Some(gpu.shared_used as f64),
            );
            record(
                SeriesKey::GpuTemperature(id.clone()),
                finite_opt(gpu.temperature),
            );
            record(SeriesKey::GpuFanRpm(id.clone()), gpu.fan_rpm.map(f64::from));
            record(SeriesKey::GpuPower(id.clone()), finite_opt(gpu.power));
            record(
                SeriesKey::GpuBoardPower(id.clone()),
                finite_opt(gpu.board_power),
            );
            record(
                SeriesKey::GpuClockMhz(id.clone()),
                finite_opt(gpu.clock_mhz),
            );
            record(
                SeriesKey::GpuMemoryClockMhz(id.clone()),
                finite_opt(gpu.memory_clock_mhz),
            );
            for (ei, &val) in gpu.engines.iter().enumerate() {
                record(SeriesKey::GpuEngine(id.clone(), ei), finite(val));
            }
        }
        for npu in &hw.npus {
            record(SeriesKey::NpuUtil(npu.id.clone()), finite_opt(npu.util));
        }
        for bat in &hw.batteries {
            let id = &bat.info.id;
            record(SeriesKey::BatteryPercent(id.clone()), finite(bat.percent));
            record(SeriesKey::BatteryRate(id.clone()), bat.rate.map(f64::from));
            record(
                SeriesKey::BatteryCapacity(id.clone()),
                bat.capacity.map(f64::from),
            );
            record(
                SeriesKey::BatteryVoltage(id.clone()),
                bat.voltage.map(f64::from),
            );
            record(
                SeriesKey::BatteryTemperature(id.clone()),
                finite_opt(bat.temperature),
            );
        }

        record(SeriesKey::CpuTemperature, cpu_temperature(hw));
        record(SeriesKey::TotalsDisk, disk_rate(&hw.disks));
        record(
            SeriesKey::TotalsNetwork,
            Some(hw.nics.iter().map(|n| (n.rx + n.tx) as f64).sum()),
        );
        record(
            SeriesKey::TotalsGpu,
            hw.gpus
                .iter()
                .filter_map(|g| finite(g.util))
                .reduce(f64::max),
        );

        self.push_usage(snapshot, now, oldest);
        self.samples.retain(|_, list| {
            if list.back().map(|p| p.0) != Some(now) {
                list.push_back((now, None));
                while list.len() > 2 && list[1].0 < oldest {
                    list.pop_front();
                }
            }
            list.iter().any(|(_, v)| v.is_some())
        });
    }

    /// Records every process and app, dropping exited ones.
    fn push_usage(&mut self, snapshot: &Snapshot, now: f64, oldest: f64) {
        // Sparse samples join up here too (see `push`).
        self.times.push_back(now);
        while self.times.len() > 2 && self.times[1] < oldest {
            self.times.pop_front();
        }
        let keep = self.times.len();
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        for p in &snapshot.processes {
            let usage = self.processes.entry(identity(p)).or_default();
            if usage.tick == tick {
                continue;
            }
            usage.tick = tick;
            let fresh = usage.cpu.is_empty();
            if fresh {
                usage.session = Some(p.session_id);
            }
            if fresh || usage.app.is_none() {
                let origin = (p.path.as_deref().map_or(0, str::len), p.web_view.is_none());
                if fresh || usage.origin != origin {
                    let app = application_key(p);
                    usage.app = (!app.starts_with("g:instance:")).then_some(app);
                    usage.origin = origin;
                }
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
        self.processes.retain(|_, usage| usage.tick == tick);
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
        if self.shared.is_empty() {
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
    }
}
