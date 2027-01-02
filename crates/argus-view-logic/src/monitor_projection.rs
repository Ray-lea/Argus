//! Pure monitor gauge, curve, device-key, and taskbar-cell projection logic
//! shared between the desktop monitor, taskbar monitor, and device rail.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::time::Instant;

use argus_core::hardware::disk_details::DiskDetails;
use argus_core::monitors::{
    DeskStyle, Metric, MonitorGroup, Rate, Reading, TaskbarMonitor, TaskbarStyle, Thresholds,
    ValueFormat, own_of, parse_hex_color,
};
use argus_core::tr;

use crate::heat::{Bounds, DISK_WARNING, GPU_HOT, HIGH, Heat, LOW_BATTERY, Level};
use crate::model;
use crate::sensor_gap::SensorGap;
use crate::taskbar_layout::{Cell as TaskbarCell, Group as TaskbarGroup, Own, Tone as TaskbarTone};
use crate::units::{ByteUnit, ByteUnitExt, GIGA, status_uptime, watts};
use crate::value_format::{self, figure_of};
pub use crate::value_format::{Figure, Recent, Unit};

mod device_order;
pub use device_order::DeviceOrder;

/// How far inside the work area's top-right corner it first opens, and
/// what a strip leaves free at either side of its display.
pub const MARGIN: f32 = 24.;
/// Off every display: where the window is laid out before it first shows.
pub const AWAY: i32 = -32000;
/// An idle disk's or adapter's curve stays low below this rate, 1 MB/s.
pub const RATE_FLOOR: f64 = 1_048_576.;
/// How many samples a taskbar curve shows.
const CURVE: usize = 40;
/// How many samples a desktop monitor curve shows.
pub const CURVE_SAMPLES: usize = 60;

/// A reading's recent values for its curve, 0–1 and oldest first: one
/// series, or the two of a pair of rates on one scale; none without any.
pub type Curve = Vec<Vec<f32>>;

// ---- Stable device keys ---------------------------------------------------------
//
// What a hidden device or a monitor's reading is remembered by. Not its place
// in the list, its drive number or its adapter LUID: those change when it is
// plugged in again, when another device comes before it or when Windows
// restarts. Preferences and monitor settings keep these strings.

/// Bus component of a persisted disk key. Keep iSCSI under the former
/// catch-all bus name so existing monitor readings and rail preferences match.
fn disk_key_bus(bus: &str) -> &str {
    if bus == "iscsi" { "other" } else { bus }
}

pub fn disk_key(info: &argus_core::hardware::DiskInfo) -> String {
    format!(
        "disk:{}|{}|{}",
        disk_key_bus(info.bus),
        info.key_model(),
        info.size
    )
}

/// The connection name tells two ports of one adapter model apart.
pub fn nic_key(info: &argus_core::hardware::NicInfo) -> String {
    format!("nic:{}|{}", info.description, info.name)
}

pub fn gpu_key(info: &argus_core::hardware::GpuInfo) -> String {
    format!(
        "gpu:{}",
        info.reported_name.as_deref().unwrap_or(&info.name)
    )
}

/// A motherboard fan's key: its channel on the board's sensor chip, which
/// stays the same across restarts.
pub fn fan_key(channel: u8) -> String {
    format!("fan:{channel}")
}

pub fn npu_key(npu: &argus_core::hardware::NpuStats) -> String {
    format!("npu:{}", npu.name)
}

pub fn battery_key(bat: &argus_core::hardware::BatteryInfo) -> String {
    format!("bat:{}|{}", bat.name, bat.serial)
}

/// Devices whose keys come out alike (two drives of one model) are told apart
/// by their order: "…", "…#1", "…#2".
pub fn distinct(keys: Vec<String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    keys.into_iter()
        .map(|key| {
            let count = seen.entry(key.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                key
            } else {
                format!("{key}#{}", *count - 1)
            }
        })
        .collect()
}

// ---- Metric & Device catalog ----------------------------------------------------

/// A metric's name in settings and texts (`components.metric.*`).
pub fn metric_key(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "cpu",
        Metric::CpuTemperature => "cpuTemperature",
        Metric::CpuClock => "cpuClock",
        Metric::CpuPower => "cpuPower",
        Metric::Memory => "memory",
        Metric::MemoryUsed => "memoryUsed",
        Metric::MemoryTemperature => "memoryTemperature",
        Metric::Gpu => "gpu",
        Metric::Npu => "npu",
        Metric::GpuTemperature => "gpuTemperature",
        Metric::GpuHotspot => "gpuHotspot",
        Metric::GpuMemoryTemperature => "gpuMemoryTemperature",
        Metric::GpuMemory => "gpuMemory",
        Metric::GpuClock => "gpuClock",
        Metric::GpuPower => "gpuPower",
        Metric::GpuFan => "gpuFan",
        Metric::Disk => "disk",
        Metric::DiskActive => "diskActive",
        Metric::DiskTemperature => "diskTemperature",
        Metric::Network => "network",
        Metric::BoardFan => "boardFan",
        Metric::Battery => "battery",
        Metric::BatteryPower => "batteryPower",
        Metric::Uptime => "uptime",
    }
}

/// The kind of device a metric reads when it reads one of several, as the
/// performance page names it.
pub fn device_kind(metric: Metric) -> Option<&'static str> {
    match metric {
        Metric::Gpu
        | Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::GpuMemory
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan => Some("gpu"),
        Metric::Npu => Some("npu"),
        Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => Some("disk"),
        Metric::Network => Some("network"),
        Metric::BoardFan => Some("fan"),
        _ => None,
    }
}

/// The metrics that may be missing because the kernel sensors are off or
/// cannot read (`mark_sensor_gaps`).
pub fn sensor_backed(metric: Metric) -> bool {
    matches!(
        metric,
        Metric::CpuTemperature
            | Metric::CpuPower
            | Metric::MemoryTemperature
            | Metric::GpuTemperature
            | Metric::BoardFan
    )
}

/// Whether `metric` of `device` (the default device without one) is worth
/// offering on this computer: most do not report a GPU's hottest spot, its
/// memory's temperature, the memory modules' or the motherboard's fans.
/// Powered down, a GPU reports none of them, and is taken to.
pub fn offered(
    snapshot: Option<&argus_core::Snapshot>,
    metric: Metric,
    device: Option<&str>,
) -> bool {
    let Some(hardware) = snapshot.map(|s| &s.hardware) else {
        return !matches!(
            metric,
            Metric::GpuHotspot
                | Metric::Npu
                | Metric::GpuMemoryTemperature
                | Metric::MemoryTemperature
                | Metric::BoardFan
        );
    };
    let gpu = |reads: fn(&argus_core::hardware::GpuDetails) -> Option<f32>| {
        let gpu = match device {
            None => main_gpu(hardware),
            Some(key) => devices(snapshot, "gpu")
                .iter()
                .find(|gpu| gpu.key == key)
                .and_then(Device::gpu),
        };
        gpu.is_some_and(|gpu| gpu.low_power || gpu.details.as_deref().and_then(reads).is_some())
    };
    match metric {
        Metric::Npu => !hardware.npus.is_empty(),
        Metric::GpuHotspot => gpu(|details| details.hotspot_c),
        Metric::GpuMemoryTemperature => gpu(|details| details.memory_c),
        Metric::MemoryTemperature => memory_temperature(hardware).is_some(),
        Metric::BoardFan => !board_fans(hardware).is_empty(),
        _ => true,
    }
}

/// Whether `metric` is worth offering for any device of this computer.
pub fn offered_anywhere(snapshot: Option<&argus_core::Snapshot>, metric: Metric) -> bool {
    offered(snapshot, metric, None)
        || matches!(metric, Metric::GpuHotspot | Metric::GpuMemoryTemperature)
            && devices(snapshot, "gpu")
                .iter()
                .any(|gpu| offered(snapshot, metric, Some(&gpu.key)))
}

/// The hottest memory module's temperature, °C.
fn memory_temperature(hardware: &argus_core::hardware::Hardware) -> Option<f64> {
    let sensors = hardware.memory_sensors.as_deref()?;
    sensors.hottest_celsius().map(f64::from)
}

/// The motherboard's fans that turn, in the order of its channels.
fn board_fans(hardware: &argus_core::hardware::Hardware) -> &[argus_core::hardware::CpuFanReading] {
    hardware
        .cpu_sensors
        .as_ref()
        .map_or(&[], |sensors| &sensors.board_fans)
}

/// The metrics that show two rates rather than one value.
pub fn paired(metric: Metric) -> bool {
    metric.paired()
}

#[derive(Clone, Copy, Debug)]
enum DeviceSample<'a> {
    Gpu(&'a argus_core::hardware::GpuStats),
    Npu(&'a argus_core::hardware::NpuStats),
    Disk(&'a argus_core::hardware::DiskStats),
    Nic(&'a argus_core::hardware::NicStats),
    Fan(&'a argus_core::hardware::CpuFanReading),
}

impl<'a> DeviceSample<'a> {
    fn as_gpu(self) -> Option<&'a argus_core::hardware::GpuStats> {
        match self {
            Self::Gpu(gpu) => Some(gpu),
            _ => None,
        }
    }
    fn as_disk(self) -> Option<&'a argus_core::hardware::DiskStats> {
        match self {
            Self::Disk(disk) => Some(disk),
            _ => None,
        }
    }
    fn as_nic(self) -> Option<&'a argus_core::hardware::NicStats> {
        match self {
            Self::Nic(nic) => Some(nic),
            _ => None,
        }
    }
    fn as_fan(self) -> Option<&'a argus_core::hardware::CpuFanReading> {
        match self {
            Self::Fan(fan) => Some(fan),
            _ => None,
        }
    }
}

impl<'a> Device<'a> {
    /// The GPU, the disk or the connection it is, as the sample shows it.
    pub(crate) fn gpu(&self) -> Option<&'a argus_core::hardware::GpuStats> {
        self.sample.as_gpu()
    }
    pub(crate) fn disk(&self) -> Option<&'a argus_core::hardware::DiskStats> {
        self.sample.as_disk()
    }
    pub(crate) fn nic(&self) -> Option<&'a argus_core::hardware::NicStats> {
        self.sample.as_nic()
    }
}

/// A device the monitors can follow, as the sample lists it.
#[derive(Clone, Debug)]
pub struct Device<'a> {
    /// What its readings are saved with: what it reports of itself, which
    /// outlasts restarts and replugging (`disk_key`, etc.).
    pub key: String,
    /// Its name in the components page: its drive letters, its
    /// connection's name, its GPU's name.
    pub title: String,
    /// What tells it apart further: model and size, adapter, memory.
    pub detail: String,
    /// Its name before its readings on the desktop monitor.
    pub name: String,
    /// Before its readings on the taskbar: `C:`, `GPU0`, `WLAN`.
    pub short: String,
    sample: DeviceSample<'a>,
}

/// A disk's drive letters, or its number when it has none.
fn disk_title(info: &argus_core::hardware::DiskInfo) -> String {
    if info.volumes.is_empty() {
        tr!("components.metrics.diskNumber", index = info.index)
    } else {
        info.volumes.join(" ")
    }
}

/// A motherboard fan's name, as the performance page writes it: the sensor
/// chip numbers its channels from zero.
fn fan_title(channel: u8) -> String {
    tr!("performance.cpu.fan", index = u32::from(channel) + 1)
}

pub fn board_fan_title(fan: &argus_core::hardware::CpuFanReading) -> String {
    let mut title = fan_title(fan.channel);
    if let Some(header) = fan.header_name() {
        title.push_str(" · ");
        title.push_str(header);
    }
    title
}

/// A GPU's name without its maker's marks, where a model number stays:
/// "RTX 4060 Laptop GPU", "UHD Graphics 770", "Radeon Graphics".
pub fn gpu_name(name: &str) -> String {
    let mut name = name
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for maker in ["NVIDIA ", "GeForce ", "AMD ", "Radeon ", "Intel "] {
        if let Some(rest) = name.strip_prefix(maker)
            && rest.chars().any(|c| c.is_ascii_digit())
        {
            name = rest.to_owned();
        }
    }
    name
}

/// At most `count` characters of `text`, an ellipsis standing for the rest.
fn clipped(text: &str, count: usize) -> String {
    if text.chars().count() <= count {
        text.to_owned()
    } else {
        text.chars()
            .take(count.saturating_sub(1))
            .chain(Some('…'))
            .collect()
    }
}

/// Prefer the first device on ties. Retain its identity even with no usable samples.
pub fn busiest_npu(hw: &argus_core::hardware::Hardware) -> Option<&argus_core::hardware::NpuStats> {
    hw.npus.iter().reduce(|a, b| {
        if b.util.filter(|v| v.is_finite()) > a.util.filter(|v| v.is_finite()) {
            b
        } else {
            a
        }
    })
}

pub fn selected_npu<'a>(
    snapshot: &'a argus_core::Snapshot,
    key: Option<&str>,
) -> Option<&'a argus_core::hardware::NpuStats> {
    let Some(key) = key else {
        return busiest_npu(&snapshot.hardware);
    };
    devices(Some(snapshot), "npu")
        .into_iter()
        .find_map(|d| match d.sample {
            DeviceSample::Npu(npu) if d.key == key => Some(npu),
            _ => None,
        })
}

/// The devices of `kind` in the sample, in its order.
pub fn devices<'a>(snapshot: Option<&'a argus_core::Snapshot>, kind: &str) -> Vec<Device<'a>> {
    let Some(hw) = snapshot.map(|s| &s.hardware) else {
        return Vec::new();
    };
    let units = ByteUnit::current();
    match kind {
        "gpu" => {
            let keys = distinct(hw.gpus.iter().map(|g| gpu_key(&g.info)).collect());
            let many = hw.gpus.len() > 1;
            let prefix = argus_core::i18n::text("common.resource.gpu");
            hw.gpus
                .iter()
                .zip(keys)
                .enumerate()
                .map(|(index, (sample, key))| Device {
                    key,
                    title: sample.info.name.clone(),
                    detail: tr!(
                        "components.metrics.gpuMemory",
                        memory = units.size(sample.info.dedicated_total as f64)
                    ),
                    name: gpu_name(&sample.info.name),
                    short: if many {
                        format!("{prefix}{index}")
                    } else {
                        prefix.clone()
                    },
                    sample: DeviceSample::Gpu(sample),
                })
                .collect()
        }
        "npu" => {
            let keys = distinct(hw.npus.iter().map(npu_key).collect());
            let prefix = argus_core::i18n::text("common.resource.npu");
            hw.npus
                .iter()
                .zip(keys)
                .enumerate()
                .map(|(index, (sample, key))| {
                    let short = if hw.npus.len() > 1 {
                        format!("{prefix}{index}")
                    } else {
                        prefix.clone()
                    };
                    Device {
                        key,
                        title: sample.name.clone(),
                        detail: format!("{prefix} {index}"),
                        name: short.clone(),
                        short,
                        sample: DeviceSample::Npu(sample),
                    }
                })
                .collect()
        }
        "disk" => {
            let keys = distinct(hw.disks.iter().map(|d| disk_key(&d.info)).collect());
            hw.disks
                .iter()
                .zip(keys)
                .map(|(sample, key)| {
                    let info = &sample.info;
                    let title = disk_title(info);
                    let size = info.size as f64;
                    Device {
                        key,
                        detail: [
                            info.model.trim().to_owned(),
                            if size > 0. {
                                units.size(size)
                            } else {
                                String::new()
                            },
                        ]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · "),
                        name: title.clone(),
                        short: info
                            .volumes
                            .first()
                            .map_or_else(|| format!("#{}", info.index), String::clone),
                        title,
                        sample: DeviceSample::Disk(sample),
                    }
                })
                .collect()
        }
        "fan" => board_fans(hw)
            .iter()
            .map(|sample| {
                let title = board_fan_title(sample);
                Device {
                    key: fan_key(sample.channel),
                    detail: String::new(),
                    // Keep the monitor label stable when the device is absent.
                    name: fan_title(sample.channel),
                    short: tr!(
                        "components.metric.boardFan.numbered",
                        index = u32::from(sample.channel) + 1
                    ),
                    title,
                    sample: DeviceSample::Fan(sample),
                }
            })
            .collect(),
        _ => {
            let keys = distinct(hw.nics.iter().map(|n| nic_key(&n.info)).collect());
            hw.nics
                .iter()
                .zip(keys)
                .map(|(sample, key)| Device {
                    key,
                    title: sample.info.name.clone(),
                    detail: sample.info.description.clone(),
                    name: sample.info.name.clone(),
                    short: clipped(&sample.info.name, 6),
                    sample: DeviceSample::Nic(sample),
                })
                .collect()
        }
    }
}

/// The name a device's key gives it while it is away: a disk's model, a
/// connection's name, a GPU's name, a fan's number.
pub fn absent_name(key: &str) -> String {
    let key = key.rsplit_once('#').map_or(key, |(key, _)| key);
    let Some((kind, rest)) = key.split_once(':') else {
        return key.to_owned();
    };
    if kind == "fan"
        && let Ok(channel) = rest.parse()
    {
        return fan_title(channel);
    }
    let parts = rest.split('|').collect::<Vec<_>>();
    let name = match kind {
        "disk" | "nic" => parts.get(1),
        _ => parts.first(),
    };
    name.filter(|name| !name.is_empty())
        .map_or_else(|| key.to_owned(), |name| (*name).to_owned())
}

/// The kinds of reading, as the components page and the taskbar monitor's
/// panel offer them until arranged otherwise: a block of options each, its
/// key naming it in texts (`components.metrics.group.*`), its metrics in
/// the order of `Metric::ALL`.
pub const KINDS: [(&str, &[Metric]); 8] = [
    (
        "cpu",
        &[
            Metric::Cpu,
            Metric::CpuTemperature,
            Metric::CpuClock,
            Metric::CpuPower,
        ],
    ),
    (
        "memory",
        &[
            Metric::Memory,
            Metric::MemoryUsed,
            Metric::MemoryTemperature,
        ],
    ),
    (
        "gpu",
        &[
            Metric::Gpu,
            Metric::GpuTemperature,
            Metric::GpuHotspot,
            Metric::GpuMemoryTemperature,
            Metric::GpuMemory,
            Metric::GpuClock,
            Metric::GpuPower,
            Metric::GpuFan,
        ],
    ),
    ("npu", &[Metric::Npu]),
    (
        "disk",
        &[Metric::Disk, Metric::DiskActive, Metric::DiskTemperature],
    ),
    ("network", &[Metric::Network]),
    ("board", &[Metric::BoardFan]),
    (
        "other",
        &[Metric::Battery, Metric::BatteryPower, Metric::Uptime],
    ),
];

fn kind_of(metric: Metric) -> usize {
    KINDS
        .iter()
        .position(|(_, metrics)| metrics.contains(&metric))
        .unwrap_or(KINDS.len() - 1)
}

/// A kind of reading as a monitor's settings arrange it: its key in
/// `KINDS`, and its metrics in turn.
#[derive(Clone, Debug, PartialEq)]
pub struct Kind {
    pub key: &'static str,
    pub metrics: Vec<Metric>,
}

/// The kinds of reading in the order `order` (a monitor's saved `order`)
/// arranges them: a kind where its first metric is, its metrics in turn.
/// Metrics `order` leaves out follow the others of their kind, and kinds it
/// leaves out follow the others, in the order offered.
pub fn arranged(order: &[Metric]) -> Vec<Kind> {
    let rank = |metric: &Metric| {
        order.iter().position(|of| of == metric).unwrap_or_else(|| {
            order.len() + Metric::ALL.iter().position(|of| of == metric).unwrap_or(0)
        })
    };
    let mut kinds = KINDS
        .iter()
        .map(|(key, metrics)| {
            let mut metrics = metrics.to_vec();
            metrics.sort_by_key(rank);
            Kind { key, metrics }
        })
        .collect::<Vec<_>>();
    kinds.sort_by_key(|kind| kind.metrics.iter().map(rank).min());
    kinds
}

/// `kinds` as saved: every metric, kind after kind.
pub fn order_of(kinds: &[Kind]) -> Vec<Metric> {
    kinds
        .iter()
        .flat_map(|kind| kind.metrics.iter().copied())
        .collect()
}

/// `order` with the kinds `keys` names in that order; a kind it leaves out
/// keeps its place among the others.
pub fn with_kinds(order: &[Metric], keys: &[&str]) -> Vec<Metric> {
    let mut kinds = arranged(order);
    let named = kinds
        .iter()
        .enumerate()
        .filter(|(_, kind)| keys.contains(&kind.key))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let mut moved = keys
        .iter()
        .filter_map(|key| kinds.iter().find(|kind| kind.key == *key).cloned())
        .collect::<Vec<_>>()
        .into_iter();
    for index in named {
        if let Some(kind) = moved.next() {
            kinds[index] = kind;
        }
    }
    order_of(&kinds)
}

/// `order` with `metrics`, of one kind, in that order; the kind's metrics
/// it leaves out (a battery the computer does not have) keep their places
/// among the others.
pub fn with_metrics(order: &[Metric], metrics: &[Metric]) -> Vec<Metric> {
    let mut kinds = arranged(order);
    let Some(kind) = metrics
        .first()
        .and_then(|first| kinds.iter_mut().find(|kind| kind.metrics.contains(first)))
    else {
        return order_of(&kinds);
    };
    let mut moved = metrics
        .iter()
        .filter(|metric| kind.metrics.contains(metric))
        .copied()
        .collect::<Vec<_>>()
        .into_iter();
    for slot in kind.metrics.iter_mut() {
        if metrics.contains(slot)
            && let Some(metric) = moved.next()
        {
            *slot = metric;
        }
    }
    order_of(&kinds)
}

/// The default order of `readings`, before applying individual disk
/// positions (`DeviceOrder`): by kind as `order`
/// arranges them; within a kind the default device's first, then each
/// device's in the sample's order, those of a device that is away last;
/// each device's metrics in the kind's order.
pub fn arrange(
    snapshot: Option<&argus_core::Snapshot>,
    order: &[Metric],
    readings: Vec<Reading>,
) -> Vec<Reading> {
    DeviceOrder::from_keys(order, &[]).readings(snapshot, order, readings)
}

fn arrange_blocks(
    snapshot: Option<&argus_core::Snapshot>,
    order: &[Metric],
    mut readings: Vec<Reading>,
    blocks: &DeviceOrder,
) -> Vec<Reading> {
    let lists =
        ["gpu", "npu", "disk", "network", "fan"].map(|kind| (kind, devices(snapshot, kind)));
    let rank = |reading: &Reading| match (&reading.device, device_kind(reading.metric)) {
        (Some(key), Some(kind)) => lists
            .iter()
            .find(|(listed, _)| *listed == kind)
            .and_then(|(_, list)| list.iter().position(|device| device.key == *key))
            .map_or(usize::MAX, |position| position + 1),
        _ => 0,
    };
    let metrics = order_of(&arranged(order));
    let metric_rank = |metric: Metric| metrics.iter().position(|of| *of == metric);
    readings.sort_by_cached_key(|reading| {
        (
            blocks.reading_rank(reading),
            rank(reading),
            metric_rank(reading.metric),
        )
    });
    readings
}

// ---- Gauges, curves & taskbar cells ---------------------------------------------

/// One value of a reading.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    /// What a rate is (an arrow, read or write); empty for a single value.
    pub mark: String,
    pub text: String,
    /// The widest text the value takes, so that what holds it keeps its
    /// width.
    pub widest: String,
    /// The raw figure for formatting and averaging, in bytes a second
    /// for rates (`pair_level`), absent while unknown.
    pub value: Option<f64>,
    /// The unit the taskbar can format. Retain it across missing samples
    /// so that a dash reserves the same space as the next figure.
    pub unit: Option<Unit>,
    /// `text` says why there is no value ("未开启") rather than writing
    /// one: shown quieter, as a unit (`mark_sensor_gaps`).
    pub quiet: bool,
}

/// A reading as the monitors show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Gauge {
    pub reading: Reading,
    /// Its name on the desktop monitor: the metric's, or the device's with
    /// the metric's.
    pub name: String,
    /// The name of the device it reads where it names one of several; empty
    /// for the default device's.
    pub device: String,
    /// Before a single value on the taskbar, and before the marks of a
    /// device's rates there.
    pub short: String,
    /// What it is called beside others of its group on the desktop monitor
    /// (`caption`).
    pub caption: String,
    /// The parts are the other way round than the pair's (`turn`).
    pub turned: bool,
    /// One value, or the two rates of a pair (received and sent; read and
    /// written).
    pub parts: Vec<Part>,
    /// How far its bar fills, 0–1; none while the reading is unknown.
    pub fraction: Option<f64>,
    /// The reading has a scale, and a bar on the desktop monitor (shown
    /// empty while it is unknown, so that the window keeps its height).
    pub bar: bool,
    /// How its value shows: amber when high, red when critical. As
    /// `gauges` makes it, the level its value reaches at once; `settle`
    /// holds it as its limits say.
    pub level: Level,
    /// What its limits are measured against: the percent or the degrees
    /// as the limits are written (`measured`), a battery's charge on its
    /// own power, the faster of a pair's rates; none while unknown.
    pub value: Option<f64>,
    /// Its limits; none for a reading without any (a clock, a power).
    pub bounds: Option<Bounds>,
    /// Where its recent values are kept, for a curve.
    pub trend: Option<Trend>,
    /// A pair's two rates kept apart, for the desktop monitor's two curves.
    pub pair: Option<[Trend; 2]>,
    /// Its own colour on the desktop monitor, in place of its device's
    /// (`with_tones`).
    pub tone: Option<[u8; 3]>,
}

impl Gauge {
    /// Whether both show the same samples on the same scale, so that the bar
    /// of one repeats the other's: the memory's share and amount.
    pub fn same_bar_as(&self, other: &Self) -> bool {
        self.bar && other.bar && self.trend.is_some() && self.trend == other.trend
    }
}

/// The graphics card the GPU readings without a device follow: the one
/// with the most dedicated memory, the discrete card beside a processor's
/// graphics, so that the readings keep to one card.
pub fn main_gpu(
    hardware: &argus_core::hardware::Hardware,
) -> Option<&argus_core::hardware::GpuStats> {
    hardware.gpus.iter().fold(None, |main, gpu| match main {
        Some(main) if gpu.info.dedicated_total <= main.info.dedicated_total => Some(main),
        _ => Some(gpu),
    })
}

/// The key of the GPU readings without a device follow, among `gpus`.
pub fn main_gpu_key(snapshot: Option<&argus_core::Snapshot>, gpus: &[Device]) -> Option<String> {
    let main = main_gpu(&snapshot?.hardware)?;
    gpus.iter()
        .find(|gpu| matches!(gpu.sample, DeviceSample::Gpu(sample) if std::ptr::eq(sample, main)))
        .map(|gpu| gpu.key.clone())
}

/// `value` as its limits are written: whole, or to tenths once one of them
/// has a tenth, so that 80.3 % is high at 80.2 % and 79.8 % is not at
/// 79.9 %. Whole limits measure the whole percents and degrees every
/// monitor shows by default (79.6 % shows as 80 %, high at 80 %). Tenths
/// are rounded as a value written with one decimal is
/// (`value_format::tenths`): 80.25 % shows as 80.3 % and is high at 80.3 %.
/// A rate is measured as it is.
pub fn measured(value: f64, bounds: &Bounds) -> f64 {
    if bounds.rate {
        return value;
    }
    let tenths = [bounds.high, bounds.critical]
        .into_iter()
        .flatten()
        .any(|limit| limit.fract() != 0.);
    if tenths {
        value_format::tenths(value)
    } else {
        value.round()
    }
}

/// What a reading shows, before its names.
struct Shown {
    parts: Vec<Part>,
    fraction: Option<f64>,
    bar: bool,
    /// What its limits are measured against, as read (`measured` writes it
    /// as they are written for `Gauge::value`).
    value: Option<f64>,
    /// Its high limit when none is set: 80, a disk's warning temperature,
    /// a low battery's charge; none for a rate.
    built_in: Option<f64>,
}

/// The readings `readings` name in `snapshot`; rates in bits when `bits`,
/// and levels by `thresholds`, reached at once (`settle` holds them).
pub fn gauges(
    snapshot: Option<&argus_core::Snapshot>,
    readings: &[Reading],
    bits: bool,
    thresholds: &Thresholds,
) -> Vec<Gauge> {
    gauges_with_disk_details(snapshot, readings, bits, thresholds, None)
}

/// A disk's temperature: the sampled one, or that of its details while they
/// are less than a minute old. Details are fetched only on explicit request.
/// The host discards a cached answer when a different physical disk takes over
/// the same index.
pub fn recent_disk_temperature(
    live: Option<f32>,
    index: u32,
    timestamp: i64,
    details: Option<&HashMap<u64, DiskDetails>>,
) -> Option<f32> {
    let usable = |t: &f32| t.is_finite() && *t > 0.;
    if let Some(celsius) = live.filter(usable) {
        return Some(celsius);
    }
    let detail = details?.get(&u64::from(index))?;
    if detail.index != index
        || detail.queried_at == 0
        || u64::try_from(timestamp)
            .ok()?
            .checked_sub(detail.queried_at)?
            > 60_000
    {
        return None;
    }
    detail
        .smart_health
        .as_ref()
        .and_then(|s| s.temperature_celsius)
        .filter(usable)
        .or_else(|| {
            detail
                .ata_health
                .as_ref()?
                .temperature_celsius
                .filter(usable)
        })
}

/// Dashboard gauges may reuse a recent SMART answer without polling a drive.
/// The caller must invalidate entries on device replacement.
pub fn gauges_with_disk_details(
    snapshot: Option<&argus_core::Snapshot>,
    readings: &[Reading],
    bits: bool,
    thresholds: &Thresholds,
    details: Option<&HashMap<u64, DiskDetails>>,
) -> Vec<Gauge> {
    let system = snapshot.map(|s| &s.system);
    let hardware = snapshot.map(|s| &s.hardware);
    let missing = argus_core::i18n::text("format.missing");
    let finite = |value: Option<f64>| value.filter(|value| value.is_finite());
    // One value; with a bar when the reading has a scale, and measured
    // against its limits as `value`.
    let single = |text: Option<String>,
                  widest: String,
                  fraction: Option<f64>,
                  bar: bool,
                  value: Option<f64>,
                  built_in: Option<f64>| {
        Shown {
            parts: vec![Part {
                mark: String::new(),
                text: text.unwrap_or_else(|| missing.clone()),
                widest,
                value: None,
                unit: None,
                quiet: false,
            }],
            fraction: fraction.map(|fraction| fraction.clamp(0., 1.)),
            bar,
            value,
            built_in,
        }
    };
    // Percents, degrees and rates as every monitor writes them, each kept
    // as its figure for the taskbar's format (`write_values`).
    let units = ByteUnit::current();
    let plain = ValueFormat::default();
    let written = |unit: Unit, value: Option<f64>| {
        value.map(|value| value_format::write(Figure { unit, value }, &plain, units))
    };
    let widest = |unit: Unit| value_format::widest(unit, &plain, units);
    let figured = |mut shown: Shown, unit: Unit, value: Option<f64>| {
        shown.parts[0].unit = Some(unit);
        shown.parts[0].value = value;
        shown
    };
    let percent = |value: Option<f64>| {
        let value = finite(value);
        figured(
            single(
                written(Unit::Percent, value),
                widest(Unit::Percent),
                value.map(|v| v / 100.),
                true,
                value,
                Some(HIGH),
            ),
            Unit::Percent,
            value,
        )
    };
    let celsius = |value: Option<f64>, high: f64| {
        let value = finite(value).filter(|value| *value > 0.);
        figured(
            single(
                written(Unit::Celsius, value),
                widest(Unit::Celsius),
                value.map(|v| v / 100.),
                true,
                value,
                Some(high),
            ),
            Unit::Celsius,
            value,
        )
    };
    let gigahertz = |mhz: Option<f64>| {
        let mhz = finite(mhz).filter(|mhz| *mhz > 0.);
        single(
            mhz.map(|mhz| crate::regional::number!("{:.2} GHz", mhz / 1000.)),
            crate::regional::number!("{:.2} GHz", 8.88),
            None,
            false,
            mhz.map(|mhz| mhz / 1000.),
            None,
        )
    };
    let watts_shown = |value: Option<f64>| {
        let value = finite(value).filter(|value| *value >= 0.);
        // Both monitors use whole watts. Limits still take the raw sample.
        single(
            value.map(|v| format!("{} W", v.round())),
            "888 W".into(),
            None,
            false,
            value,
            None,
        )
    };
    let revolutions = |rpm: Option<f64>| {
        let rpm = finite(rpm);
        single(
            rpm.map(|rpm| format!("{rpm:.0} RPM")),
            "8888 RPM".into(),
            None,
            false,
            rpm,
            None,
        )
    };
    let gigabytes = |bytes: f64| units.figure(bytes, GIGA, 1);
    // A network's in bits when the interface counts them so.
    let rate = |network: bool| Unit::Rate {
        bits: network && bits,
    };
    let pair = |marks: [String; 2], rates: [Option<f64>; 2], network: bool| Shown {
        parts: marks
            .into_iter()
            .zip(rates)
            .map(|(mark, value)| {
                let value = value.filter(|value| value.is_finite());
                Part {
                    mark,
                    text: written(rate(network), value).unwrap_or_else(|| missing.clone()),
                    widest: widest(rate(network)),
                    value,
                    unit: Some(rate(network)),
                    quiet: false,
                }
            })
            .collect(),
        fraction: None,
        bar: false,
        // The faster of the two, in bytes a second.
        value: rates
            .into_iter()
            .flatten()
            .filter(|v| v.is_finite())
            .reduce(f64::max),
        built_in: None,
    };
    fn sum_opt<T>(list: &[&T], f: impl Fn(&T) -> Option<f64>) -> Option<f64> {
        if list.is_empty() {
            return None;
        }
        list.iter()
            .try_fold(0., |sum, device| Some(sum + f(device)?))
    }
    let gpus = devices(snapshot, "gpu");
    let npus = devices(snapshot, "npu");
    let disks = devices(snapshot, "disk");
    let nics = devices(snapshot, "network");
    let fans = devices(snapshot, "fan");
    let all_disks: Vec<&argus_core::hardware::DiskStats> =
        hardware.map_or_else(Vec::new, |h| h.disks.iter().collect());
    let all_nics: Vec<&argus_core::hardware::NicStats> = hardware.map_or_else(Vec::new, |h| {
        argus_core::hardware::counted_nics(&h.nics).collect()
    });
    readings
        .iter()
        .map(|reading| {
            let metric = reading.metric;
            let key = metric_key(metric);
            let device =
                reading
                    .device
                    .as_deref()
                    .zip(device_kind(metric))
                    .map(|(wanted, kind)| {
                        let list = match kind {
                            "gpu" => &gpus,
                            "npu" => &npus,
                            "disk" => &disks,
                            "fan" => &fans,
                            _ => &nics,
                        };
                        (wanted, list.iter().find(|device| device.key == wanted))
                    });
            let device_name = device
                .as_ref()
                .map(|(wanted, found)| {
                    found.map_or_else(|| absent_name(wanted), |device| device.name.clone())
                })
                .unwrap_or_default();
            let (name, short) = match &device {
                // A pair of rates goes by its marks alone.
                None if paired(metric) => (
                    argus_core::i18n::text(&format!("components.metric.{key}.name")),
                    String::new(),
                ),
                None => (
                    argus_core::i18n::text(&format!("components.metric.{key}.name")),
                    argus_core::i18n::text(&format!("components.metric.{key}.short")),
                ),
                Some((_, found)) => {
                    // A fan has one reading, which its name says.
                    let name = if paired(metric) || metric == Metric::BoardFan {
                        device_name.clone()
                    } else {
                        tr!(
                            "components.metric.onDevice",
                            device = device_name.clone(),
                            metric =
                                argus_core::i18n::text(&format!("components.metric.{key}.option"))
                        )
                    };
                    let short = found.map(|d| d.short.clone()).unwrap_or_default();
                    let short = if short.is_empty() && !paired(metric) {
                        argus_core::i18n::text(&format!("components.metric.{key}.short"))
                    } else {
                        short
                    };
                    (name, short)
                }
            };
            let gpu = match &device {
                None => hardware.and_then(main_gpu),
                Some((_, found)) => found.and_then(|device| device.sample.as_gpu()),
            };
            let npu = match device {
                None if metric == Metric::Npu => hardware.and_then(busiest_npu),
                Some((_, Some(d))) => match d.sample {
                    DeviceSample::Npu(n) => Some(n),
                    _ => None,
                },
                _ => None,
            };
            let (disk_list, nic_list): (
                Vec<&argus_core::hardware::DiskStats>,
                Vec<&argus_core::hardware::NicStats>,
            ) = match &device {
                None => (all_disks.clone(), all_nics.clone()),
                Some((_, found)) => (
                    found
                        .and_then(|device| device.sample.as_disk())
                        .into_iter()
                        .collect(),
                    found
                        .and_then(|device| device.sample.as_nic())
                        .into_iter()
                        .collect(),
                ),
            };
            let gpu_details = gpu.and_then(|gpu| gpu.details.as_deref());
            // The fan named, or all of them.
            let fan_list = match &device {
                None => hardware.map_or(&[][..], board_fans),
                Some((_, found)) => found
                    .and_then(|device| device.sample.as_fan())
                    .map_or(&[][..], std::slice::from_ref),
            };
            let hottest = if metric == Metric::DiskTemperature {
                disk_list
                    .iter()
                    .copied()
                    .filter_map(|disk| {
                        recent_disk_temperature(
                            disk.temperature,
                            disk.info.index,
                            snapshot?.timestamp,
                            details,
                        )
                        .map(|temperature| (disk, temperature))
                    })
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            } else {
                None
            };
            let shown = match metric {
                Metric::Cpu => percent(system.map(|s| f64::from(s.cpu))),
                Metric::CpuTemperature => celsius(hardware.and_then(model::cpu_temperature), HIGH),
                Metric::CpuClock => gigahertz(hardware.and_then(|h| h.cpu_mhz.map(f64::from))),
                Metric::CpuPower => watts_shown(
                    hardware.and_then(|h| h.power.package.or(h.power.cores).map(f64::from)),
                ),
                Metric::Memory => percent(system.and_then(|s| {
                    let total = s.mem_total as f64;
                    (total > 0.).then_some(s.mem_used as f64 / total * 100.)
                })),
                Metric::MemoryUsed => {
                    let total = system.map_or(0., |s| s.mem_total as f64);
                    let used = system
                        .map(|s| s.mem_used as f64)
                        .and_then(|v| finite(Some(v)))
                        .filter(|_| total > 0.);
                    single(
                        used.map(gigabytes),
                        // Used memory never shows more digits than the total.
                        gigabytes(total.max(units.multiple(GIGA) * 8.88)),
                        used.map(|used| used / total),
                        true,
                        // Measured as its share, which it follows.
                        used.map(|used| used / total * 100.),
                        Some(HIGH),
                    )
                }
                Metric::MemoryTemperature => celsius(hardware.and_then(memory_temperature), HIGH),
                Metric::Gpu => percent(gpu.map(|gpu| f64::from(gpu.util))),
                Metric::Npu => percent(npu.and_then(|n| n.util).map(f64::from)),
                Metric::GpuTemperature => {
                    celsius(gpu.and_then(|gpu| gpu.temperature.map(f64::from)), HIGH)
                }
                Metric::GpuHotspot => celsius(
                    gpu_details.and_then(|details| details.hotspot_c.map(f64::from)),
                    GPU_HOT,
                ),
                Metric::GpuMemoryTemperature => celsius(
                    gpu_details.and_then(|details| details.memory_c.map(f64::from)),
                    GPU_HOT,
                ),
                Metric::GpuMemory => percent(gpu.and_then(|gpu| {
                    let total = gpu.info.dedicated_total as f64;
                    (total > 0.).then_some(gpu.dedicated_used as f64 / total * 100.)
                })),
                Metric::GpuClock => gigahertz(gpu.and_then(|gpu| gpu.clock_mhz.map(f64::from))),
                Metric::GpuPower => match gpu {
                    // The board's power where the driver measures it, as the
                    // performance page shows it; otherwise the share of its
                    // budget.
                    Some(gpu) if gpu.board_power.is_none() && gpu.power.is_some() => {
                        let share = finite(gpu.power.map(f64::from)).filter(|share| *share > 0.);
                        let power_limit = finite(gpu.board_power_limit.map(f64::from))
                            .filter(|limit| *limit > 0.);
                        let watts = share
                            .zip(power_limit)
                            .map(|(share, limit)| share / 100. * limit);
                        single(
                            share.map(|share| crate::regional::number!("{share:.0}% TDP")),
                            crate::regional::number!("{:.0}% TDP", 100.),
                            None,
                            false,
                            watts,
                            None,
                        )
                    }
                    gpu => watts_shown(gpu.and_then(|gpu| gpu.board_power.map(f64::from))),
                },
                Metric::GpuFan => revolutions(gpu.and_then(|gpu| gpu.fan_rpm.map(f64::from))),
                // The fastest of them without one named; one at rest has no
                // reading.
                Metric::BoardFan => revolutions(
                    fan_list
                        .iter()
                        .map(|fan| f64::from(fan.rpm))
                        .filter(|rpm| rpm.is_finite() && *rpm > 0.)
                        .reduce(f64::max),
                ),
                Metric::Disk => pair(
                    [
                        argus_core::i18n::text("components.metric.read"),
                        argus_core::i18n::text("components.metric.write"),
                    ],
                    [
                        sum_opt(&disk_list, |d| d.read.map(|v| v as f64)),
                        sum_opt(&disk_list, |d| d.write.map(|v| v as f64)),
                    ],
                    false,
                ),
                // The busiest disk's.
                Metric::DiskActive => percent(
                    disk_list
                        .iter()
                        .filter_map(|disk| disk.active.map(f64::from))
                        .reduce(f64::max),
                ),
                // The hottest disk's, amber from the warning temperature it
                // reports, or from 70 °C, unless a limit is set.
                Metric::DiskTemperature => celsius(
                    hottest.map(|(_, temperature)| f64::from(temperature)),
                    hottest
                        .and_then(|(disk, _)| disk.temperature_warning.map(f64::from))
                        .filter(|warning| *warning > 0.)
                        .unwrap_or(DISK_WARNING),
                ),
                Metric::Network => pair(
                    ["↓".into(), "↑".into()],
                    [
                        sum_opt(&nic_list, |n| Some(n.rx as f64)),
                        sum_opt(&nic_list, |n| Some(n.tx as f64)),
                    ],
                    true,
                ),
                // Low is what needs attention: amber at 20 % and below, on
                // battery power; plugged in, it has no level.
                Metric::Battery => {
                    let battery = hardware.and_then(|h| h.batteries.first());
                    let charge =
                        battery.and_then(|battery| finite(Some(f64::from(battery.percent))));
                    let plugged = battery.is_some_and(|battery| battery.plugged_in);
                    figured(
                        single(
                            written(Unit::Percent, charge),
                            widest(Unit::Percent),
                            charge.map(|v| v / 100.),
                            true,
                            charge.filter(|_| !plugged),
                            Some(LOW_BATTERY),
                        ),
                        Unit::Percent,
                        charge,
                    )
                }
                Metric::BatteryPower => {
                    let power = hardware.and_then(|h| model::battery_power(&h.batteries));
                    single(
                        power.map(|w| {
                            if w < 0. {
                                format!("-{} W", watts(w.abs()))
                            } else if w > 0. {
                                format!("+{} W", watts(w))
                            } else {
                                format!("{} W", watts(0.))
                            }
                        }),
                        format!("+{} W", watts(0.888)),
                        None,
                        false,
                        None,
                        None,
                    )
                }
                Metric::Uptime => {
                    let seconds = system
                        .map(|s| s.uptime_ms as f64 / 1000.)
                        .filter(|s| *s > 0.);
                    let mut shown = single(
                        seconds.map(status_uptime),
                        status_uptime(88. * 86400. + 88. * 3600.),
                        None,
                        false,
                        None,
                        None,
                    );
                    // The taskbar has its own short form; keep the full
                    // localized duration for the desktop monitor.
                    shown.parts[0].value = seconds;
                    shown
                }
            };
            let bounds = Bounds::of(metric, thresholds, shown.built_in);
            let value = shown
                .value
                .map(|value| bounds.map_or(value, |bounds| measured(value, &bounds)));
            let level = bounds
                .zip(value)
                .map_or(Level::Normal, |(bounds, value)| bounds.level(value));
            // Where the timeline keeps the reading's recent values.
            use model::SeriesKey;
            let trend = match metric {
                Metric::Cpu => Some(Trend::one(SeriesKey::SystemCpu, Scale::Percent)),
                Metric::CpuTemperature => {
                    Some(Trend::one(SeriesKey::CpuTemperature, Scale::Percent))
                }
                Metric::CpuClock => Some(Trend::one(SeriesKey::CpuMhz, Scale::Span)),
                Metric::CpuPower => Some(Trend::one(
                    if hardware.is_some_and(|h| h.power.package.is_some()) {
                        SeriesKey::PowerPackage
                    } else {
                        SeriesKey::PowerCores
                    },
                    Scale::Span,
                )),
                Metric::Memory | Metric::MemoryUsed => Some(Trend::one(
                    SeriesKey::SystemMemUsed,
                    Scale::Of(system.map_or(0., |s| s.mem_total as f64)),
                )),
                Metric::MemoryTemperature => {
                    Some(Trend::one(SeriesKey::MemoryTemperature, Scale::Percent))
                }
                Metric::Npu => {
                    npu.map(|n| Trend::one(SeriesKey::NpuUtil(n.id.clone()), Scale::Percent))
                }
                Metric::Gpu => {
                    gpu.map(|g| Trend::one(SeriesKey::GpuUtil(g.info.id.clone()), Scale::Percent))
                }
                Metric::GpuTemperature => gpu.map(|g| {
                    Trend::one(SeriesKey::GpuTemperature(g.info.id.clone()), Scale::Percent)
                }),
                Metric::GpuHotspot => gpu
                    .map(|g| Trend::one(SeriesKey::GpuHotspot(g.info.id.clone()), Scale::Percent)),
                Metric::GpuMemoryTemperature => gpu.map(|g| {
                    Trend::one(
                        SeriesKey::GpuMemoryTemperature(g.info.id.clone()),
                        Scale::Percent,
                    )
                }),
                Metric::GpuMemory => gpu.map(|g| {
                    Trend::one(
                        SeriesKey::GpuDedicatedUsed(g.info.id.clone()),
                        Scale::Of(g.info.dedicated_total as f64),
                    )
                }),
                Metric::GpuClock => {
                    gpu.map(|g| Trend::one(SeriesKey::GpuClockMhz(g.info.id.clone()), Scale::Span))
                }
                Metric::GpuPower => match gpu {
                    Some(g) if g.board_power.is_none() => Some(Trend::one(
                        SeriesKey::GpuPower(g.info.id.clone()),
                        Scale::Percent,
                    )),
                    Some(g) => Some(Trend::one(
                        SeriesKey::GpuBoardPower(g.info.id.clone()),
                        Scale::Span,
                    )),
                    None => None,
                },
                Metric::GpuFan => {
                    gpu.map(|g| Trend::one(SeriesKey::GpuFanRpm(g.info.id.clone()), Scale::Span))
                }
                Metric::Disk => Some(match &device {
                    None => Trend::one(SeriesKey::TotalsDisk, Scale::Peak(RATE_FLOOR)),
                    Some(_) => Trend::new(
                        disk_list
                            .iter()
                            .flat_map(|disk| {
                                [
                                    SeriesKey::DiskRead(disk.info.index),
                                    SeriesKey::DiskWrite(disk.info.index),
                                ]
                            })
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                }),
                Metric::DiskActive => Some(Trend::new(
                    disk_list
                        .iter()
                        .map(|disk| SeriesKey::DiskActive(disk.info.index))
                        .collect(),
                    Combine::Max,
                    Scale::Percent,
                )),
                Metric::DiskTemperature => hottest.map(|(disk, _)| {
                    Trend::one(SeriesKey::DiskTemperature(disk.info.index), Scale::Percent)
                }),
                Metric::Network => Some(match &device {
                    None => Trend::one(SeriesKey::TotalsNetwork, Scale::Peak(RATE_FLOOR)),
                    Some(_) => Trend::new(
                        nic_list
                            .iter()
                            .flat_map(|nic| {
                                [
                                    SeriesKey::NicRx(nic.info.id.clone()),
                                    SeriesKey::NicTx(nic.info.id.clone()),
                                ]
                            })
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                }),
                // Kept while the fan stands still and is not reported.
                Metric::BoardFan => Some(Trend::new(
                    match &device {
                        None => fan_list
                            .iter()
                            .map(|fan| SeriesKey::BoardFan(fan.channel))
                            .collect(),
                        Some((wanted, _)) => wanted
                            .strip_prefix("fan:")
                            .and_then(|channel| channel.parse().ok())
                            .map(SeriesKey::BoardFan)
                            .into_iter()
                            .collect(),
                    },
                    Combine::Max,
                    Scale::Span,
                )),
                Metric::Battery => hardware.and_then(|h| h.batteries.first()).map(|battery| {
                    Trend::one(
                        SeriesKey::BatteryPercent(battery.info.id.clone()),
                        Scale::Percent,
                    )
                }),
                Metric::BatteryPower => hardware
                    .is_some_and(|h| !h.batteries.is_empty())
                    .then(|| Trend::one(SeriesKey::TotalsBatteryPower, Scale::Span)),
                Metric::Uptime => None,
            };
            let pair = match metric {
                Metric::Disk => Some([
                    Trend::new(
                        disk_list
                            .iter()
                            .map(|d| SeriesKey::DiskRead(d.info.index))
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                    Trend::new(
                        disk_list
                            .iter()
                            .map(|d| SeriesKey::DiskWrite(d.info.index))
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                ]),
                Metric::Network => Some([
                    Trend::new(
                        nic_list
                            .iter()
                            .map(|n| SeriesKey::NicRx(n.info.id.clone()))
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                    Trend::new(
                        nic_list
                            .iter()
                            .map(|n| SeriesKey::NicTx(n.info.id.clone()))
                            .collect(),
                        Combine::Sum,
                        Scale::Peak(RATE_FLOOR),
                    ),
                ]),
                _ => None,
            };
            let gauge = Gauge {
                reading: reading.clone(),
                name,
                device: device_name,
                short,
                caption: option_name(metric),
                turned: false,
                parts: shown.parts,
                fraction: shown.fraction,
                bar: shown.bar,
                level,
                value,
                bounds,
                trend,
                pair,
                tone: None,
            };
            match reading.rate {
                Some(rate) => half(gauge, rate),
                None => gauge,
            }
        })
        .collect()
}

/// One rate of the pair `gauge`, by itself: named with its mark, past a
/// limit once it is itself.
fn half(mut gauge: Gauge, rate: Rate) -> Gauge {
    let at = usize::from(rate == Rate::Out);
    if gauge.parts.len() != 2 {
        return gauge;
    }
    let part = gauge.parts.swap_remove(at);
    gauge.name = tr!(
        "components.metric.onDevice",
        device = gauge.name,
        metric = part.mark.clone()
    );
    gauge.caption.clone_from(&part.mark);
    gauge.value = part.value.map(|value| match &gauge.bounds {
        Some(bounds) => measured(value, bounds),
        None => value,
    });
    gauge.level = gauge
        .bounds
        .zip(gauge.value)
        .map_or(Level::Normal, |(bounds, value)| bounds.level(value));
    gauge.trend = gauge.pair.take().map(|pair| {
        let [first, second] = pair;
        if at == 0 { first } else { second }
    });
    gauge.parts = vec![part];
    gauge
}

/// Whether `gauges` are all of one device.
pub fn one_device(gauges: &[Gauge]) -> bool {
    let of = |gauge: &Gauge| gauge.reading.device_key();
    gauges.windows(2).all(|pair| of(&pair[0]) == of(&pair[1]))
}

/// The readings of `gauges` that show together, as ranges: as `by_hand`
/// (`DesktopMonitor::groups`) has them or, with none, those of a device in
/// turn (`groups`).
pub fn grouped(gauges: &[Gauge], by_hand: &[MonitorGroup]) -> Vec<Range<usize>> {
    let held = by_hand.iter().map(|group| group.readings.len());
    if by_hand.is_empty() || held.clone().sum::<usize>() != gauges.len() {
        return groups(gauges);
    }
    let mut from = 0;
    held.map(|count| {
        from += count;
        from - count..from
    })
    .collect()
}

/// What each of `gauges`, which show together, is called beside the others:
/// what it is of their one device; of several, whose it is where all are
/// the same of theirs, or both. A reading that stands for its device goes by
/// that alone.
pub fn captions(gauges: &[Gauge]) -> Vec<String> {
    let option = |gauge: &Gauge| match gauge.reading.rate {
        Some(_) => gauge.parts[0].mark.clone(),
        None => option_name(gauge.reading.metric),
    };
    if one_device(gauges) {
        return gauges.iter().map(option).collect();
    }
    let first = option(&gauges[0]);
    let alike = gauges
        .iter()
        .all(|gauge| gauge.reading.rate.is_none() && option(gauge) == first);
    let of = |gauge: &Gauge, what: String| {
        tr!(
            "components.metric.onDevice",
            device = device_title(gauge),
            metric = what
        )
    };
    gauges
        .iter()
        .map(|gauge| match gauge.reading.metric {
            Metric::BoardFan => gauge.name.clone(),
            _ if gauge.reading.rate.is_some() => of(gauge, gauge.parts[0].mark.clone()),
            metric if alike || stands_for_device(metric) => device_title(gauge),
            _ if gauge.device.is_empty() => gauge.name.clone(),
            _ => of(gauge, option(gauge)),
        })
        .collect()
}

/// Under its device's name alone, the value of `metric` is understood.
fn stands_for_device(metric: Metric) -> bool {
    matches!(
        metric,
        Metric::Cpu
            | Metric::Memory
            | Metric::Gpu
            | Metric::Npu
            | Metric::Disk
            | Metric::Network
            | Metric::Battery
            | Metric::Uptime
    )
}

/// What `metric` is of its device ("温度").
pub fn option_name(metric: Metric) -> String {
    argus_core::i18n::text(&format!("components.metric.{}.option", metric_key(metric)))
}

/// Gives `gauges`, grouped `by_hand`, their captions; in a group of several
/// devices each goes by its caption wherever it is named.
pub fn caption(gauges: &mut [Gauge], by_hand: &[MonitorGroup]) {
    for range in grouped(gauges, by_hand) {
        let gauges = &mut gauges[range];
        let captions = captions(gauges);
        let mixed = !one_device(gauges);
        for (gauge, caption) in gauges.iter_mut().zip(captions) {
            if mixed {
                gauge.name.clone_from(&caption);
            }
            gauge.caption = caption;
        }
    }
}

/// What a group of `gauges` of several devices is called: what they are
/// where all are the same, or their devices.
pub fn mixed_title(gauges: &[Gauge]) -> String {
    let text = |key: &str| argus_core::i18n::text(key);
    let option = |gauge: &Gauge| option_name(gauge.reading.metric);
    let first = option(&gauges[0]);
    if gauges.iter().all(|gauge| gauge.reading.metric.paired()) {
        return text("components.group.rates");
    }
    if gauges.iter().all(|gauge| option(gauge) == first) {
        return first;
    }
    let load = |metric| {
        matches!(
            metric,
            Metric::Cpu | Metric::Memory | Metric::Gpu | Metric::Npu | Metric::DiskActive
        )
    };
    if gauges.iter().all(|gauge| load(gauge.reading.metric)) {
        return text("components.group.load");
    }
    let mut devices: Vec<(String, String)> = Vec::new();
    for gauge in gauges {
        let key = gauge.reading.device_key();
        if !devices.iter().any(|(of, _)| *of == key) {
            devices.push((key, device_title(gauge)));
        }
    }
    match devices.as_slice() {
        [(_, one), (_, other)] => tr!("components.group.two", one = one, two = other),
        _ => text("components.group.other"),
    }
}

/// The same where there is little room.
pub fn device_brief(gauge: &Gauge) -> String {
    let memory = matches!(
        gauge.reading.metric,
        Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature
    );
    if memory && gauge.device.is_empty() {
        return argus_core::i18n::text("components.metric.memory.short");
    }
    device_title(gauge)
}

/// What the device of `gauge` is called.
pub fn device_title(gauge: &Gauge) -> String {
    if !gauge.device.is_empty() {
        return if gauge.short.is_empty() {
            gauge.device.clone()
        } else {
            gauge.short.clone()
        };
    }
    let whole = match gauge.reading.metric {
        Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => Metric::Cpu,
        Metric::MemoryUsed | Metric::MemoryTemperature => Metric::Memory,
        Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::GpuMemory
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan => Metric::Gpu,
        Metric::DiskActive | Metric::DiskTemperature => Metric::Disk,
        Metric::BatteryPower => Metric::Battery,
        metric => metric,
    };
    argus_core::i18n::text(&format!("components.metric.{}.name", metric_key(whole)))
}

/// Holds the gauges' levels in `heat` as their limits say, at `now`: one
/// changes colour once its value has stayed past a limit for its hold.
pub fn settle(heat: &mut Heat, gauges: &mut [Gauge], now: Instant) {
    for gauge in gauges {
        if let Some(bounds) = gauge.bounds {
            gauge.level = heat.settle(&gauge.reading.text(), gauge.value, &bounds, now);
        }
    }
}

/// Where `recent` keeps a part's latest values.
fn recent_key(reading: &str, part: usize) -> String {
    format!("{reading}#{part}")
}

/// Writes the values of `gauges` as the taskbar's `format` says. The
/// figures of sample `seq` are kept in `recent` first, once per sample
/// (none for a preview), so that a format averaging the latest samples
/// writes their average; levels stay as the latest sample's. At the
/// default format the values stay as `gauges` wrote them.
pub fn write_values(
    gauges: &mut [Gauge],
    format: &ValueFormat,
    recent: &mut Recent,
    seq: Option<u64>,
) {
    if let Some(seq) = seq {
        recent.keep(
            seq,
            gauges.iter().flat_map(|gauge| {
                let reading = gauge.reading.text();
                gauge
                    .parts
                    .iter()
                    .enumerate()
                    .filter_map(move |(at, part)| Some((recent_key(&reading, at), part.value?)))
            }),
        );
    }
    if *format == ValueFormat::default() {
        return;
    }
    let units = ByteUnit::current();
    for gauge in gauges {
        let reading = gauge.reading.text();
        for (at, part) in gauge.parts.iter_mut().enumerate() {
            let Some(unit) = part.unit else {
                continue;
            };
            part.widest = value_format::widest(unit, format, units);
            let Some(raw) = part.value else {
                continue;
            };
            let value = recent
                .average(&recent_key(&reading, at), format.average)
                .unwrap_or(raw);
            part.text = value_format::write(Figure { value, unit }, format, units);
        }
    }
}

/// Keeps no more room for the rates of `gauges`, written as `format` says,
/// than one under a hundred gigabytes takes: a strip has none to spare. One
/// over that is shown whole, and the strip is wider for it.
pub fn tighten(gauges: &mut [Gauge], format: &ValueFormat) {
    let units = ByteUnit::current();
    for part in gauges.iter_mut().flat_map(|gauge| &mut gauge.parts) {
        if let Some(unit @ Unit::Rate { .. }) = part.unit {
            part.widest = value_format::widest_seen(unit, format, units);
        }
    }
}

/// The processor, memory and the network's rates at made-up values,
/// written as by default (rates in bits when `bits`).
#[cfg(test)]
fn format_sample(bits: bool) -> Vec<Gauge> {
    let readings = [Metric::Cpu, Metric::Memory, Metric::Network].map(Reading::from);
    let mut sample = gauges(None, &readings, bits, &Thresholds::default());
    let rate = Unit::Rate { bits };
    let figures = [
        vec![(Unit::Percent, 74.4)],
        vec![(Unit::Percent, 73.1)],
        vec![(rate, 1_321_000.), (rate, 88_000.)],
    ];
    let (plain, units) = (ValueFormat::default(), ByteUnit::current());
    for (gauge, figures) in sample.iter_mut().zip(figures) {
        for (part, (unit, value)) in gauge.parts.iter_mut().zip(figures) {
            let figure = Figure { unit, value };
            part.text = value_format::write(figure, &plain, units);
            part.value = Some(value);
            part.unit = Some(unit);
        }
    }
    sample
}

/// How a trend's series add up at each sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Combine {
    Sum,
    Max,
}

/// What a trend's values are measured against: a hundred percent (or
/// degrees), a total, the largest value it shows but no less than a floor
/// (so that an idle rate stays low), or the span between its lowest and
/// highest values (a clock, a power or a fan, which seldom drop to nothing:
/// measured from zero their curves would lie flat along the top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    Percent,
    Of(f64),
    Peak(f64),
    Span,
}

/// Where the timeline keeps a reading's recent values, for its curve on the
/// taskbar: one series, or several added up or the largest of them taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    pub keys: Vec<model::SeriesKey>,
    pub combine: Combine,
    pub scale: Scale,
}

impl Trend {
    pub fn new(keys: Vec<model::SeriesKey>, combine: Combine, scale: Scale) -> Self {
        Self {
            keys,
            combine,
            scale,
        }
    }

    pub fn one(key: model::SeriesKey, scale: Scale) -> Self {
        Self::new(vec![key], Combine::Sum, scale)
    }
}

/// `trend`'s last values, 0–1 and oldest first; an unknown one repeats the
/// one before it. Empty when the timeline keeps none of its series.
pub fn history(timeline: &model::Timeline, trend: &Trend) -> Vec<f32> {
    history_of(timeline, trend, CURVE)
}

/// `trend`'s last `count` values, as `history`.
pub fn history_of(timeline: &model::Timeline, trend: &Trend, count: usize) -> Vec<f32> {
    let values = combined(timeline, trend, count);
    span(&values, trend.scale).map_or_else(Vec::new, |span| scaled(&values, span))
}

/// The last `count` values of a pair's two rates, 0–1 on one scale, so
/// that the curves compare.
pub fn pair_history(timeline: &model::Timeline, pair: &[Trend; 2], count: usize) -> Vec<Vec<f32>> {
    let [one, two] = pair
        .each_ref()
        .map(|trend| combined(timeline, trend, count));
    match span_of(one.iter().chain(&two).flatten().copied(), pair[0].scale) {
        Some(span) => vec![scaled(&one, span), scaled(&two, span)],
        None => Vec::new(),
    }
}

/// What the desktop monitor's curve for `gauge` shows: its recent values,
/// a pair's two rates apart.
pub fn desk_curve(timeline: &model::Timeline, gauge: &Gauge) -> Curve {
    match (&gauge.pair, &gauge.trend) {
        (Some(pair), _) => pair_history(timeline, pair, CURVE_SAMPLES),
        (None, Some(trend)) => vec![history_of(timeline, trend, CURVE_SAMPLES)],
        (None, None) => Vec::new(),
    }
}

/// `trend`'s series added up or the largest taken at each of the last
/// `count` samples, oldest first; none where none is known.
pub fn combined(timeline: &model::Timeline, trend: &Trend, count: usize) -> Vec<Option<f64>> {
    // Newest first, so that series of different lengths line up at the end.
    let mut values = Vec::<Option<f64>>::new();
    for key in &trend.keys {
        // Read only the visible tail of each device's ring buffer. Process
        // series, when requested, have separate timestamps and values.
        let points;
        let (head, tail) = if let Some(samples) = timeline.samples.get(key) {
            samples.as_slices()
        } else {
            let Some(samples) = timeline.points(key) else {
                continue;
            };
            points = samples;
            (points.as_slice(), &[][..])
        };
        let len = count.min(head.len() + tail.len());
        if len > values.len() {
            values.resize(len, None);
        }
        for (slot, &(_, sample)) in values
            .iter_mut()
            .zip(head.iter().chain(tail).rev())
            .take(len)
        {
            if let Some(value) = sample {
                *slot = Some(match (*slot, trend.combine) {
                    (None, _) => value,
                    (Some(old), Combine::Sum) => old + value,
                    (Some(old), Combine::Max) => old.max(value),
                });
            }
        }
    }
    values.reverse();
    values
}

/// Where 0 and 1 of a curve of `values` lie on `scale`; none when they
/// cannot be told.
pub fn span(values: &[Option<f64>], scale: Scale) -> Option<(f64, f64)> {
    span_of(values.iter().flatten().copied(), scale)
}

fn span_of(known: impl Iterator<Item = f64>, scale: Scale) -> Option<(f64, f64)> {
    let (low, high) = known.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| {
        (low.min(v), high.max(v))
    });
    let (bottom, top) = match scale {
        Scale::Percent => (0., 100.),
        Scale::Of(total) => (0., total),
        Scale::Peak(floor) => (0., floor.max(high)),
        // A span too small to see (a fixed clock) lies flat in the middle.
        Scale::Span if high - low > high.abs() * 0.01 => {
            let margin = (high - low) * 0.25;
            (low - margin, high + margin)
        }
        Scale::Span => (low - 1., low + 1.),
    };
    (!top.is_nan() && !bottom.is_nan() && top > bottom).then_some((bottom, top))
}

/// `values` from `bottom` (0) to `top` (1); an unknown one repeats the one
/// before it.
pub fn scaled(values: &[Option<f64>], (bottom, top): (f64, f64)) -> Vec<f32> {
    let mut last = None;
    values
        .iter()
        .map(|value| {
            if value.is_some() {
                last = *value;
            }
            last.map_or(0., |last| ((last - bottom) / (top - bottom)).clamp(0., 1.)) as f32
        })
        .collect()
}

/// The colour a metric's readings take on the taskbar: its device's.
pub fn tone(metric: Metric) -> TaskbarTone {
    match metric {
        Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => {
            TaskbarTone::Cpu
        }
        Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature => TaskbarTone::Memory,
        Metric::Gpu
        | Metric::GpuTemperature
        | Metric::GpuHotspot
        | Metric::GpuMemoryTemperature
        | Metric::GpuMemory
        | Metric::GpuClock
        | Metric::GpuPower
        | Metric::GpuFan => TaskbarTone::Gpu,
        Metric::Npu => TaskbarTone::Npu,
        Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => TaskbarTone::Disk,
        Metric::Network => TaskbarTone::Network,
        Metric::Battery | Metric::BatteryPower => TaskbarTone::Battery,
        Metric::BoardFan | Metric::Uptime => TaskbarTone::Plain,
    }
}

/// Writes why in place of the missing values that only the kernel sensors
/// give, quieter than a value (`Part::quiet`): the CPU's temperature, its
/// power where Windows meters none, the memory modules' temperature, the
/// motherboard's fans, and the temperature of an Intel processor's graphics. `gap` is why a value they give is missing
/// (`SensorGap::for_missing`): none while they start, which keeps "—", as
/// does a missing sample. The memory modules' temperature goes by their
/// own sensors' state (`memory_temperature_gap`).
pub fn mark_sensor_gaps(
    gauges: &mut [Gauge],
    snapshot: Option<&argus_core::Snapshot>,
    gap: Option<SensorGap>,
) {
    let (Some(snapshot), Some(gap)) = (snapshot, gap) else {
        return;
    };
    let missing = argus_core::i18n::text("format.missing");
    let word = argus_core::i18n::text(gap.word());
    let memory_word = memory_temperature_gap(&snapshot.hardware, gap)
        .map(|gap| argus_core::i18n::text(gap.word()));
    let gpus = devices(Some(snapshot), "gpu");
    for gauge in gauges {
        let word = match gauge.reading.metric {
            Metric::MemoryTemperature => memory_word.as_ref(),
            _ => Some(&word),
        };
        let sensed = match gauge.reading.metric {
            Metric::GpuTemperature => match gauge.reading.device.as_deref() {
                None => main_gpu(&snapshot.hardware),
                Some(key) => gpus
                    .iter()
                    .find(|device| device.key == key)
                    .and_then(|device| device.sample.as_gpu()),
            }
            .is_some_and(|gpu| gpu.info.intel_integrated),
            metric => sensor_backed(metric),
        };
        if let [part] = gauge.parts.as_mut_slice()
            && sensed
            && part.text == missing
            && let Some(word) = word
        {
            part.text.clone_from(word);
            part.quiet = true;
        }
    }
}

/// Why the memory modules' temperature is missing, given why the kernel
/// sensors' values are (`gap`): once they read, what the memory sensors
/// said of it. A frame still on its way, or a read that failed this once,
/// keeps the dash. Taken from the CPU's sensors alone, every such gap read
/// "unsupported", and the taskbar went back and forth between it and the
/// temperature.
fn memory_temperature_gap(
    hardware: &argus_core::hardware::Hardware,
    gap: SensorGap,
) -> Option<SensorGap> {
    use argus_core::hardware::SensorState;
    let Some(cpu) = hardware
        .cpu_sensors
        .as_ref()
        .filter(|cpu| gap == SensorGap::Unsupported && cpu.state == SensorState::Ready)
    else {
        return Some(gap);
    };
    let Some(memory) = hardware.memory_sensors.as_deref() else {
        // A privileged service from before the memory sensors reads none.
        return (!cpu.memory_snapshot_available).then_some(SensorGap::Unsupported);
    };
    match memory.temperature_state {
        SensorState::Unsupported => Some(SensorGap::Unsupported),
        state @ (SensorState::ServiceUnavailable
        | SensorState::DriverUnavailable
        | SensorState::ModuleRejected) => Some(SensorGap::Failing(state)),
        SensorState::Pending | SensorState::NoData | SensorState::Ready => None,
    }
}

fn short_uptime(s: u64) -> String {
    let (days, hours, minutes) = (s / 86400, s % 86400 / 3600, s % 3600 / 60);
    if days > 0 {
        argus_core::tr!("format.uptime.shortDays", days = days, hours = hours)
    } else if hours > 0 {
        argus_core::tr!("format.uptime.shortHours", hours = hours, minutes = minutes)
    } else {
        argus_core::tr!(
            "format.uptime.shortMinutes",
            minutes = minutes,
            seconds = s % 60
        )
    }
}

/// The taskbar's cells for `gauges`.
pub fn taskbar_groups(gauges: &[Gauge], timeline: Option<&model::Timeline>) -> Vec<TaskbarGroup> {
    let mut run = 0;
    gauges
        .iter()
        .enumerate()
        .map(|(index, gauge)| {
            let t = tone(gauge.reading.metric);
            let follows = matches!(
                t,
                TaskbarTone::Cpu | TaskbarTone::Gpu | TaskbarTone::Battery
            ) && index > 0
                && gauges[index - 1].reading.device == gauge.reading.device
                && tone(gauges[index - 1].reading.metric) == t;
            if !follows {
                run = index + 1;
            }
            TaskbarGroup {
                tone: t,
                history: timeline
                    .zip(gauge.trend.as_ref())
                    .map(|(timeline, trend)| history(timeline, trend))
                    .unwrap_or_default(),
                pair: gauge
                    .pair
                    .as_ref()
                    .zip(timeline)
                    .map(|(pair, timeline)| pair_history(timeline, pair, CURVE))
                    .unwrap_or_default(),
                bunch: None,
                own: Own::default(),
                cells: match gauge.parts.as_slice() {
                    [part] => vec![TaskbarCell {
                        label: format!("{}{}", gauge.short, part.mark),
                        name: if follows {
                            argus_core::i18n::text(&format!(
                                "components.metric.{}.tag",
                                metric_key(gauge.reading.metric)
                            ))
                        } else {
                            String::new()
                        },
                        run,
                        key: gauge.reading.text(),
                        value: if gauge.reading.metric == Metric::Uptime {
                            part.value
                                .map_or_else(|| part.text.clone(), |s| short_uptime(s as u64))
                        } else {
                            part.text.clone()
                        },
                        widest: if gauge.reading.metric == Metric::Uptime {
                            let days = part.value.unwrap_or_default() as u64 / 86400;
                            short_uptime(days.max(88) * 86400 + 18 * 3600)
                        } else {
                            part.widest.clone()
                        },
                        level: gauge.level,
                        quiet: part.quiet,
                    }],
                    parts => parts
                        .iter()
                        .enumerate()
                        .map(|(index, part)| TaskbarCell {
                            label: format!("{}{}", gauge.short, part.mark),
                            name: String::new(),
                            run,
                            key: gauge.reading.text(),
                            value: part.text.clone(),
                            widest: part.widest.clone(),
                            level: pair_level(gauge, index),
                            quiet: part.quiet,
                        })
                        .collect(),
                },
            }
        })
        .collect()
}

/// Whether `marked` names `reading`, or the pair it is one rate of.
pub fn marks(marked: &BTreeSet<String>, reading: &Reading) -> bool {
    !marked.is_empty()
        && (marked.contains(&reading.text()) || marked.contains(&reading.whole().text()))
}

/// Gives `gauges` the colours `tones` has for them
/// (`DesktopMonitor::tones`).
pub fn with_tones(gauges: &mut [Gauge], tones: &BTreeMap<String, String>) {
    if tones.is_empty() {
        return;
    }
    for gauge in gauges {
        gauge.tone = own_of(tones, &gauge.reading).and_then(|tone| parse_hex_color(tone));
    }
}

/// Has the values of `gauges` that `unitless` names show without their
/// units: `TaskbarMonitor::unitless`, a rate by itself as its pair.
pub fn without_units(gauges: &mut [Gauge], unitless: &BTreeSet<String>) {
    if unitless.is_empty() {
        return;
    }
    for gauge in gauges {
        if marks(unitless, &gauge.reading) {
            for part in gauge.parts.iter_mut().filter(|part| !part.quiet) {
                part.text = figure_of(&part.text).to_owned();
                part.widest = figure_of(&part.widest).to_owned();
            }
        }
    }
}

/// Has the pairs of rates of `gauges` that `swapped` names show the other
/// way round, for the styles that draw the gauges themselves.
pub fn turn(gauges: &mut [Gauge], swapped: &BTreeSet<String>) {
    if swapped.is_empty() {
        return;
    }
    for gauge in gauges {
        if gauge.parts.len() == 2 && swapped.contains(&gauge.reading.text()) {
            gauge.parts.reverse();
            if let Some(pair) = &mut gauge.pair {
                pair.reverse();
            }
            gauge.turned = !gauge.turned;
        }
    }
}

/// What the taskbar's `monitor` shows of `gauges`: grouped, named and turned
/// round as it says, with their recent values where `timeline` is given.
pub fn taskbar_shown(
    gauges: &[Gauge],
    timeline: Option<&model::Timeline>,
    monitor: &TaskbarMonitor,
) -> Vec<TaskbarGroup> {
    let groups = in_groups(taskbar_groups(gauges, timeline), gauges, &monitor.groups);
    let groups = with_names(groups, gauges, &monitor.names);
    with_swapped(groups, gauges, &monitor.swapped)
}

/// `groups`, as `taskbar_groups` makes them of `gauges`, each in the one of
/// `by_hand` that has it: the first of a device's in one says whose it is.
fn in_groups(
    mut groups: Vec<TaskbarGroup>,
    gauges: &[Gauge],
    by_hand: &[MonitorGroup],
) -> Vec<TaskbarGroup> {
    // Some of the readings alone, for a picture of a style, are in no group.
    let held = by_hand.iter().map(|group| group.readings.len());
    if by_hand.is_empty() || held.sum::<usize>() != gauges.len() {
        return groups;
    }
    for (bunch, range) in grouped(gauges, by_hand).into_iter().enumerate() {
        let mut lead: Option<(usize, usize)> = None;
        for (place, group) in groups[range.clone()].iter_mut().enumerate() {
            group.bunch = Some(bunch);
            let first = range.start + place + 1;
            for cell in &mut group.cells {
                // What follows a reading of the group before starts anew.
                let run = match lead {
                    Some((was, now)) if was == cell.run => now,
                    _ => {
                        cell.name.clear();
                        lead = Some((cell.run, first));
                        first
                    }
                };
                cell.run = run;
            }
        }
    }
    groups
}

/// `groups`, as `taskbar_groups` makes them of `gauges`, under the
/// readings' own names (`TaskbarMonitor::names`): a single value's name
/// stands for its device's and its parameter's wherever it shows, a pair's
/// goes before each rate's mark, unless a rate has a name of its own. An
/// empty one leaves a value alone, or a rate with its mark.
pub fn with_names(
    mut groups: Vec<TaskbarGroup>,
    gauges: &[Gauge],
    names: &BTreeMap<String, String>,
) -> Vec<TaskbarGroup> {
    for (group, gauge) in groups.iter_mut().zip(gauges) {
        let whole = gauge.reading.whole();
        let named = names.get(&whole.text());
        if !whole.metric.paired() {
            if let Some((name, cell)) = named.zip(group.cells.first_mut()) {
                cell.label = name.clone();
                cell.name = name.clone();
            }
            continue;
        }
        let rates = match gauge.reading.rate {
            Some(_) => vec![gauge.reading.clone()],
            None => whole.halves(),
        };
        for ((cell, part), rate) in group.cells.iter_mut().zip(&gauge.parts).zip(rates) {
            if let Some(own) = names.get(&rate.text()) {
                cell.label.clone_from(own);
            } else if let Some(name) = named {
                cell.label = format!("{name}{}", part.mark);
            }
        }
    }
    groups
}

/// `groups`, as `with_names` leaves them for `gauges`, with the pairs of
/// rates that `swapped` names (`TaskbarMonitor::swapped`) the other way up:
/// sent above received, written above read, and first where they stand side
/// by side. Each cell keeps its own mark, name and level, so it comes after
/// `with_names`, which gives a pair's cells their marks in the gauge's order.
pub fn with_swapped(
    mut groups: Vec<TaskbarGroup>,
    gauges: &[Gauge],
    swapped: &BTreeSet<String>,
) -> Vec<TaskbarGroup> {
    for (group, gauge) in groups.iter_mut().zip(gauges) {
        if group.cells.len() == 2 && swapped.contains(&gauge.reading.text()) {
            group.cells.reverse();
            group.pair.reverse();
        }
    }
    groups
}

/// What each of `gauges` goes by on the taskbar in `style` on `rows` rows
/// without a name of its own: a single value's parameter after a reading of
/// its device ("Temp"), else its short name ("CPU"); in labels and graphs,
/// by where it stands, a column's first name naming its device (issue #553);
/// a pair's short name, before its rates' marks (none for every disk or
/// adapter), and a rate's by itself with its mark.
pub fn usual_names(gauges: &[Gauge], monitor: &TaskbarMonitor) -> Vec<String> {
    let groups = in_groups(taskbar_groups(gauges, None), gauges, &monitor.groups);
    let rows = label_rows(monitor);
    let placed = match monitor.style {
        TaskbarStyle::Labels | TaskbarStyle::Graphs => {
            crate::taskbar_layout::label_tags(&groups, rows)
        }
        _ => vec![None; groups.len()],
    };
    groups
        .into_iter()
        .zip(placed)
        .zip(gauges)
        .map(|((group, placed), gauge)| match group.cells.as_slice() {
            [_] if let Some(tag) = placed => tag,
            [cell] if !cell.name.is_empty() => cell.name.clone(),
            [cell] => cell.label.clone(),
            _ => gauge.short.clone(),
        })
        .collect()
}

/// How many rows of labels `monitor` has: the graphs lay readings out like
/// labels, on two whatever is chosen.
pub fn label_rows(monitor: &TaskbarMonitor) -> usize {
    match monitor.style {
        TaskbarStyle::Graphs => 2,
        _ => usize::from(monitor.rows).clamp(1, 2),
    }
}

/// The level of a pair's rate `index`: the faster carries the pair's (its
/// limits are measured against the faster), the other none.
pub fn pair_level(gauge: &Gauge, index: usize) -> Level {
    let faster = gauge
        .parts
        .iter()
        .enumerate()
        .filter_map(|(at, part)| part.value.map(|value| (at, value)))
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map(|(at, _)| at);
    if faster == Some(index) {
        gauge.level
    } else {
        Level::Normal
    }
}

// ---- Desktop monitor grouping & text pieces -------------------------------------

/// The panel's width in each style, logical pixels.
pub fn panel_width(style: DeskStyle) -> f32 {
    match style {
        DeskStyle::List | DeskStyle::Plain => 264.,
        DeskStyle::Curves => 280.,
        // Two tiles a row, each with room beside its ring for a name of
        // six characters ("磁盘活动时间").
        DeskStyle::Gauges => 336.,
        // What they start at: tiles take the width chosen, the matrix as
        // much as its readings do.
        DeskStyle::Tiles => 336.,
        DeskStyle::Matrix => 268.,
    }
}

/// The kind of device a metric reads, for grouping; time since system
/// started is a group of its own.
fn family(metric: Metric) -> u8 {
    match metric {
        Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => 0,
        Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature => 1,
        Metric::BoardFan => 5,
        Metric::Battery | Metric::BatteryPower => 6,
        Metric::Uptime => 7,
        metric => match device_kind(metric) {
            Some("gpu") => 2,
            Some("npu") => 8,
            Some("disk") => 3,
            _ => 4,
        },
    }
}

/// The readings in turn that are of one device, as ranges of `gauges`:
/// the groups the desktop monitor shows.
pub fn groups(gauges: &[Gauge]) -> Vec<Range<usize>> {
    let mut groups: Vec<Range<usize>> = Vec::new();
    for (index, gauge) in gauges.iter().enumerate() {
        let reading = &gauge.reading;
        let joins = index > 0 && {
            let before = &gauges[index - 1].reading;
            family(reading.metric) != family(Metric::Uptime)
                && family(reading.metric) == family(before.metric)
                && reading.device == before.device
        };
        match groups.last_mut() {
            Some(group) if joins => group.end = index + 1,
            _ => groups.push(index..index + 1),
        }
    }
    groups
}

/// `text` as runs of figures and of units, the spaces between them left
/// out: "3.94 GHz" is "3.94" and "GHz"; a space between digits (a
/// thousands separator) and one inside a unit ("% TDP") stay, as does the
/// full stop of a shortened word ("Выкл.").
pub fn pieces(text: &str) -> Vec<(String, bool)> {
    let chars = text.chars().collect::<Vec<_>>();
    let mut pieces: Vec<(String, bool)> = Vec::new();
    for (index, &c) in chars.iter().enumerate() {
        let digit = |at: Option<&char>| at.is_some_and(char::is_ascii_digit);
        if c.is_whitespace() {
            let next = chars.get(index + 1);
            match pieces.last_mut() {
                Some((piece, false))
                    if digit(index.checked_sub(1).map(|i| &chars[i])) && digit(next) =>
                {
                    piece.push(c)
                }
                Some((piece, true)) if next.is_some_and(|n| !n.is_whitespace()) && !digit(next) => {
                    piece.push(c)
                }
                _ => {}
            }
            continue;
        }
        let word_stop = c == '.'
            && !digit(chars.get(index + 1))
            && index
                .checked_sub(1)
                .is_some_and(|i| chars[i].is_alphabetic());
        let unit = word_stop
            || !(c.is_ascii_digit() || matches!(c, '.' | ',' | ':' | '+' | '-' | '−' | '–' | '—'));
        match pieces.last_mut() {
            Some((piece, kind)) if *kind == unit => piece.push(c),
            _ => pieces.push((c.to_string(), unit)),
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taskbar_layout::Tone as TaskbarTone;
    use argus_core::hardware::{
        BatteryInfo, BatteryStats, CpuFanReading, CpuPower, CpuSensors, DiskInfo, DiskStats,
        GpuDetails, GpuInfo, GpuStats, Hardware, MemorySensors, MemoryTemperature, NicInfo,
        NicStats, NpuStats,
    };
    use argus_core::monitors::{Decimals, Limit};
    use argus_core::{Snapshot, SystemStats};
    use std::sync::Arc;

    #[test]
    fn disk_temperature_uses_only_recent_matching_details_after_a_missing_sample() {
        let mut detail = DiskDetails {
            index: 3,
            queried_at: 50_000,
            ..Default::default()
        };
        detail
            .ata_health
            .get_or_insert_default()
            .temperature_celsius = Some(22.);
        let mut cache = HashMap::from([(3, detail)]);
        let read = |live, index, at| recent_disk_temperature(live, index, at, Some(&cache));
        assert_eq!(read(Some(42.), 3, 55_000), Some(42.));
        assert_eq!(read(None, 3, 50_000), Some(22.));
        assert_eq!(read(Some(0.), 3, 110_000), Some(22.));
        assert_eq!(read(None, 3, 110_001), None);
        assert_eq!(read(None, 3, 49_999), None);
        assert_eq!(read(None, 2, 55_000), None);
        cache.get_mut(&3).unwrap().index = 4;
        assert_eq!(recent_disk_temperature(None, 3, 55_000, Some(&cache)), None);
    }

    /// The gauges with the built-in limits.
    fn gauges(snapshot: Option<&Snapshot>, readings: &[Reading], bits: bool) -> Vec<Gauge> {
        super::gauges(snapshot, readings, bits, &Thresholds::default())
    }

    fn high(gauge: &Gauge) -> bool {
        gauge.level == Level::High
    }

    fn gpu_info(name: &str, dedicated_total: u64) -> Arc<GpuInfo> {
        let mut info = GpuInfo::default();
        info.name = name.into();
        info.dedicated_total = dedicated_total;
        Arc::new(info)
    }

    fn disk_info(
        index: u32,
        bus: &'static str,
        model: &str,
        size: u64,
        volumes: Vec<String>,
    ) -> Arc<DiskInfo> {
        let mut info = DiskInfo::default();
        info.index = index;
        info.bus = bus;
        info.model = model.into();
        info.size = size;
        info.volumes = volumes;
        Arc::new(info)
    }

    fn nic_info(id: &str, name: &str, description: &str) -> Arc<NicInfo> {
        let mut info = NicInfo::default();
        info.id = id.into();
        info.name = name.into();
        info.description = description.into();
        Arc::new(info)
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            system: SystemStats {
                cpu: 83.6,
                mem_used: 4_294_967_296,
                mem_total: 17_179_869_184,
                uptime_ms: 90_061_000,
                ..Default::default()
            },
            hardware: Hardware {
                cpu_mhz: Some(3420),
                power: CpuPower {
                    cores: Some(21.5),
                    ..Default::default()
                },
                cpu_sensors: Some(CpuSensors {
                    package_celsius: Some(61.2),
                    ..Default::default()
                }),
                gpus: vec![
                    GpuStats {
                        info: gpu_info("", 134_217_728),
                        util: 90.0,
                        temperature: Some(50.0),
                        dedicated_used: 0,
                        power: Some(40.0),
                        ..Default::default()
                    },
                    GpuStats {
                        info: gpu_info("", 8_589_934_592),
                        util: 12.0,
                        temperature: Some(79.6),
                        dedicated_used: 2_147_483_648,
                        clock_mhz: Some(1850.0),
                        board_power: Some(120.4),
                        fan_rpm: Some(1500),
                        ..Default::default()
                    },
                ],
                disks: vec![
                    DiskStats {
                        read: Some(2_097_152),
                        write: Some(0),
                        active: Some(12.0),
                        temperature: Some(41.0),
                        ..Default::default()
                    },
                    DiskStats {
                        read: Some(1_048_576),
                        write: Some(512),
                        active: Some(63.4),
                        temperature: Some(58.0),
                        temperature_warning: Some(55.0),
                        ..Default::default()
                    },
                ],
                nics: vec![NicStats {
                    rx: 2048,
                    tx: 0,
                    ..Default::default()
                }],
                batteries: vec![BatteryStats {
                    percent: 18.2,
                    rate: Some(-14500),
                    plugged_in: false,
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn plain(metrics: &[Metric]) -> Vec<Reading> {
        metrics.iter().copied().map(Reading::from).collect()
    }

    fn texts(gauge: &Gauge) -> Vec<String> {
        gauge.parts.iter().map(|part| part.text.clone()).collect()
    }

    #[test]
    fn values_only_the_kernel_sensors_give_say_why_they_are_missing() {
        let readings = plain(&[
            Metric::CpuTemperature,
            Metric::CpuPower,
            Metric::Cpu,
            Metric::GpuTemperature,
        ]);
        let mut sample = snapshot();
        sample.hardware.cpu_sensors = None;
        sample.hardware.power = CpuPower::default();
        // The main GPU's, a discrete card's: not the sensors' to give.
        sample.hardware.gpus[1].temperature = None;
        let dashes = gauges(Some(&sample), &readings, false);
        let mut shown = dashes.clone();
        mark_sensor_gaps(&mut shown, Some(&sample), Some(SensorGap::Off));
        for gauge in &shown[..2] {
            assert!(gauge.parts[0].quiet);
        }
        assert_ne!(texts(&shown[0]), texts(&dashes[0]));
        assert_eq!(shown[2..], dashes[2..]);
        let groups = taskbar_groups(&shown, None);
        assert!(groups[0].cells[0].quiet);
        assert!(!groups[2].cells[0].quiet);
        // An Intel processor's graphics take theirs from the sensors.
        Arc::get_mut(&mut sample.hardware.gpus[1].info)
            .unwrap()
            .intel_integrated = true;
        let mut shown = gauges(Some(&sample), &readings, false);
        mark_sensor_gaps(&mut shown, Some(&sample), Some(SensorGap::Off));
        assert!(shown[3].parts[0].quiet);
        // While the sensors start, and before a sample, the dash stays.
        let mut starting = dashes.clone();
        mark_sensor_gaps(&mut starting, Some(&sample), None);
        mark_sensor_gaps(&mut starting, None, Some(SensorGap::Off));
        assert_eq!(starting, dashes);
        // A value there stays one.
        let mut read = gauges(Some(&snapshot()), &readings, false);
        let values = read.clone();
        mark_sensor_gaps(&mut read, Some(&snapshot()), Some(SensorGap::Unsupported));
        assert_eq!(read[..3], values[..3]);
    }

    #[test]
    fn monitor_rate_columns_hold_each_unit_even_before_the_first_sample() {
        for units in ByteUnit::ALL {
            let unit = Unit::Rate { bits: false };
            let room = value_format::widest(unit, &ValueFormat::default(), units);
            for power in [crate::units::MEGA, GIGA, crate::units::TERA] {
                let rate = units.rate(units.multiple(power) * 0.99999);
                assert!(rate.chars().count() <= room.chars().count());
            }
        }
        let readings = plain(&[
            Metric::Cpu,
            Metric::GpuTemperature,
            Metric::Disk,
            Metric::Network,
        ]);
        let sample = snapshot();
        for bits in [false, true] {
            for format in [
                ValueFormat::default(),
                ValueFormat {
                    brief: true,
                    ..Default::default()
                },
                ValueFormat {
                    decimals: Decimals::One,
                    bare: true,
                    ..Default::default()
                },
            ] {
                let mut missing = gauges(None, &readings, bits);
                let mut shown = gauges(Some(&sample), &readings, bits);
                for gauges in [&mut missing, &mut shown] {
                    write_values(gauges, &format, &mut Recent::default(), None);
                }
                for (idle, busy) in missing.iter().zip(shown) {
                    for (empty, full) in idle.parts.iter().zip(busy.parts) {
                        assert!(empty.value.is_none());
                        assert_eq!(empty.widest, full.widest);
                        assert_eq!(empty.unit, full.unit);
                    }
                }
            }
        }
    }

    #[test]
    fn npu_gauges_follow_named_devices_and_keep_missing_distinct_from_idle() {
        crate::catalog::register();
        let mut s = snapshot();
        assert!(!offered(Some(&s), Metric::Npu, None));
        s.hardware.npus = vec![
            NpuStats {
                id: "1".into(),
                name: "Contoso A".into(),
                util: Some(0.),
                ..Default::default()
            },
            NpuStats {
                id: "2".into(),
                name: "Contoso B".into(),
                util: Some(38.),
                ..Default::default()
            },
        ];
        let list = devices(Some(&s), "npu");
        let chosen = [
            of(Metric::Npu, &list[0]),
            of(Metric::Npu, &list[1]),
            Metric::Npu.into(),
        ];
        s.hardware.npus.reverse();
        let values = gauges(Some(&s), &chosen, false);
        assert_eq!(values[0].parts[0].value, Some(0.));
        assert_eq!(values[1].parts[0].value, Some(38.));
        assert_eq!(values[2].parts[0].value, Some(38.));
        s.hardware.npus.pop();
        assert_eq!(gauges(Some(&s), &chosen, false)[0].parts[0].value, None);
    }

    #[test]
    fn the_taskbar_writes_values_in_its_format_from_the_latest_samples() {
        let readings = plain(&[Metric::Cpu, Metric::Disk, Metric::Network, Metric::CpuClock]);
        let mut sample = snapshot();
        let mut recent = Recent::default();
        // At the default the values stay as written, while they are kept.
        let mut shown = gauges(Some(&sample), &readings, false);
        let written = shown.clone();
        write_values(&mut shown, &ValueFormat::default(), &mut recent, Some(1));
        assert_eq!(shown, written);
        // Briefly: rates by their unit's first letter, a clock as ever.
        let brief = ValueFormat {
            brief: true,
            ..ValueFormat::default()
        };
        let mut shown = gauges(Some(&sample), &readings, false);
        write_values(&mut shown, &brief, &mut Recent::default(), None);
        assert_eq!(texts(&shown[1]), ["3.0M", "1K"]);
        assert_eq!(texts(&shown[2]), ["2K", "0K"]);
        assert_eq!(shown[2].parts[0].widest, "999M");
        assert_eq!(texts(&shown[3]), texts(&written[3]));
        // The average of the latest three samples, each once; the level
        // stays the latest sample's.
        let steady = ValueFormat {
            average: 3,
            ..ValueFormat::default()
        };
        for (seq, cpu) in [(2, 30.), (3, 60.), (3, 60.), (4, 90.)] {
            sample.system.cpu = cpu;
            shown = gauges(Some(&sample), &readings, false);
            write_values(&mut shown, &steady, &mut recent, Some(seq));
        }
        assert_eq!(texts(&shown[0]), ["60%"]);
        assert!(high(&shown[0]));
        // What a choice of format is shown on.
        assert_eq!(
            format_sample(false).iter().map(texts).collect::<Vec<_>>(),
            [vec!["74%"], vec!["73%"], vec!["1.3 MB/s", "86 KB/s"]]
        );
    }

    #[test]
    fn a_device_is_remembered_by_what_survives_replugging_and_restarts() {
        // Preferences and monitor settings hold these strings: a change here
        // would forget the saved choices.
        for (index, volume) in [(2, "E:"), (5, "F:")] {
            let disk = disk_info(index, "usb", "Portable SSD", 1000, vec![volume.into()]);
            assert_eq!(disk_key(&disk), "disk:usb|Portable SSD|1000");
        }
        let iscsi = disk_info(2, "iscsi", "SYNOLOGY Storage", 4_398_046_511_104, vec![]);
        assert_eq!(
            disk_key(&iscsi),
            "disk:other|SYNOLOGY Storage|4398046511104"
        );
        for luid in ["1688849860263936", "1688849877041152"] {
            let nic = nic_info(luid, "Tunnel", "Tunnel Adapter");
            assert_eq!(nic_key(&nic), "nic:Tunnel Adapter|Tunnel");
            let mut gpu = GpuInfo::default();
            gpu.id = luid.into();
            gpu.name = "Graphics Adapter".into();
            assert_eq!(gpu_key(&gpu), "gpu:Graphics Adapter");
            let npu = NpuStats {
                id: luid.into(),
                name: "Neural Adapter".into(),
                util: None,
                ..Default::default()
            };
            assert_eq!(npu_key(&npu), "npu:Neural Adapter");
            let battery = BatteryInfo {
                id: luid.into(),
                name: "Primary".into(),
                serial: "0042".into(),
                ..Default::default()
            };
            assert_eq!(battery_key(&battery), "bat:Primary|0042");
        }
        // Two ports of one adapter model.
        assert_eq!(
            nic_key(&nic_info("1", "Ethernet 2", "Tunnel Adapter")),
            "nic:Tunnel Adapter|Ethernet 2"
        );
        assert_eq!(fan_key(3), "fan:3");
    }

    #[test]
    fn devices_alike_are_told_apart_by_their_order() {
        let keys = distinct(vec!["a".into(), "b".into(), "a".into(), "a".into()]);
        assert_eq!(keys, ["a", "b", "a#1", "a#2"]);
    }

    #[test]
    fn readings_follow_the_sample_and_turn_high_from_80() {
        let snap = snapshot();
        let all = gauges(Some(&snap), &plain(&Metric::ALL), false);
        assert_eq!(all.len(), Metric::ALL.len());
        let by = |metric| {
            all.iter()
                .find(|gauge| gauge.reading.metric == metric)
                .unwrap()
        };
        assert_eq!(texts(by(Metric::Cpu)), ["84%"]);
        assert!(high(by(Metric::Cpu)));
        assert_eq!(by(Metric::Memory).fraction, Some(0.25));
        assert!(!high(by(Metric::Memory)));
        assert_eq!(texts(by(Metric::Gpu)), ["12%"]);
        assert_eq!(texts(by(Metric::GpuMemory)), ["25%"]);
        assert!(high(by(Metric::GpuTemperature)));
        assert!((by(Metric::CpuTemperature).fraction.unwrap() - 0.612).abs() < 1e-6);
        assert_eq!(texts(by(Metric::Disk))[1], "1 KB/s");
        assert_eq!(texts(by(Metric::Network)), ["2 KB/s", "0 KB/s"]);
        assert_eq!(
            texts(&gauges(Some(&snap), &plain(&[Metric::Network]), true)[0])[1],
            "0 Kbps"
        );
        let no_bar = [
            Metric::CpuClock,
            Metric::CpuPower,
            Metric::GpuClock,
            Metric::GpuPower,
            Metric::GpuFan,
            Metric::BoardFan,
            Metric::BatteryPower,
            Metric::Uptime,
        ];
        assert!(
            no_bar
                .iter()
                .all(|metric| !by(*metric).bar && by(*metric).fraction.is_none())
        );
        assert!(texts(by(Metric::CpuClock))[0].ends_with(" GHz"));
        assert!(texts(by(Metric::CpuPower))[0].ends_with(" W"));
        assert!(texts(by(Metric::GpuPower))[0].ends_with(" W"));
        assert_eq!(texts(by(Metric::BatteryPower)), ["-15 W"]);
        assert_eq!(texts(by(Metric::GpuFan)), ["1500 RPM"]);
        assert_ne!(
            texts(by(Metric::Uptime))[0],
            argus_core::i18n::text("format.missing")
        );
        assert!(texts(by(Metric::MemoryUsed))[0].ends_with(" GB"));
        assert_eq!(by(Metric::MemoryUsed).fraction, Some(0.25));
        assert!(by(Metric::MemoryUsed).same_bar_as(by(Metric::Memory)));
        assert!(!by(Metric::MemoryUsed).same_bar_as(by(Metric::Cpu)));
        assert!(!by(Metric::CpuClock).same_bar_as(by(Metric::CpuClock)));
        assert_eq!(texts(by(Metric::DiskActive)), ["63%"]);
        assert!(high(by(Metric::DiskTemperature)));
        assert_eq!(texts(by(Metric::Battery)), ["18%"]);
        assert!(high(by(Metric::Battery)));
        let plugged = Snapshot {
            hardware: Hardware {
                batteries: vec![BatteryStats {
                    percent: 18.0,
                    plugged_in: true,
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!high(
            &gauges(Some(&plugged), &plain(&[Metric::Battery]), false)[0]
        ));
        let budget = Snapshot {
            hardware: Hardware {
                gpus: vec![GpuStats {
                    info: gpu_info("", 1),
                    power: Some(40.0),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(
            texts(&gauges(Some(&budget), &plain(&[Metric::GpuPower]), false)[0])[0]
                .ends_with("% TDP")
        );
    }

    #[test]
    fn readings_without_data_stay_unknown() {
        let empty = gauges(None, &plain(&Metric::ALL), false);
        assert!(
            empty
                .iter()
                .all(|gauge| gauge.fraction.is_none() && gauge.level == Level::Normal)
        );
        let missing = empty[0].parts[0].text.clone();
        assert!(
            empty
                .iter()
                .all(|gauge| gauge.parts.iter().all(|part| part.text == missing))
        );
        assert!(main_gpu(&Hardware::default()).is_none());
    }

    #[test]
    fn a_limit_with_a_tenth_measures_the_value_to_tenths() {
        let mut snap = snapshot();
        let reading = [Reading::from(Metric::Cpu)];
        let level = |snap: &Snapshot, high: f64| {
            let limit = Limit {
                high: Some(high),
                ..Default::default()
            };
            let thresholds = Thresholds([("cpu".to_owned(), limit)].into());
            super::gauges(Some(snap), &reading, false, &thresholds)[0].level
        };
        for (cpu, high, expected) in [
            (80.3_f32, 80.2, Level::High),
            (79.8, 79.9, Level::Normal),
            (80.4, 80.5, Level::Normal),
            (80.5, 80.5, Level::High),
            (80.6, 80.5, Level::High),
            // Whole limits measure whole percents, as the value shows.
            (79.6, 80., Level::High),
            (79.4, 80., Level::Normal),
        ] {
            snap.system.cpu = cpu;
            assert_eq!(level(&snap, high), expected, "{cpu} against {high}");
        }
    }

    /// Written with one decimal and not smoothed, 80.25 % shows as 80.3 %
    /// and is high at 80.3 %: the writing and the measure round its tenths
    /// alike.
    #[test]
    fn a_value_with_one_decimal_is_shown_as_it_is_measured() {
        let mut snap = snapshot();
        snap.system.cpu = 80.25;
        let limit = Limit {
            high: Some(80.3),
            ..Default::default()
        };
        let thresholds = Thresholds([("cpu".to_owned(), limit)].into());
        let reading = [Reading::from(Metric::Cpu)];
        let mut shown = super::gauges(Some(&snap), &reading, false, &thresholds);
        let tenth = ValueFormat {
            decimals: Decimals::One,
            average: 1,
            ..ValueFormat::default()
        };
        write_values(&mut shown, &tenth, &mut Recent::default(), Some(1));
        assert_eq!(texts(&shown[0]), ["80.3%"]);
        assert_eq!(shown[0].level, Level::High);
    }

    #[test]
    fn whole_degrees_agree_with_the_integer_temperature_limit() {
        let mut snap = snapshot();
        snap.hardware.gpus[1].temperature = Some(70.5);
        let limit = Limit {
            high: Some(71.),
            ..Default::default()
        };
        let thresholds = Thresholds([("gpuTemperature".to_owned(), limit)].into());
        for decimals in [Decimals::Auto, Decimals::None] {
            let mut shown = super::gauges(
                Some(&snap),
                &[Reading::from(Metric::GpuTemperature)],
                false,
                &thresholds,
            );
            write_values(
                &mut shown,
                &ValueFormat {
                    decimals,
                    ..Default::default()
                },
                &mut Recent::default(),
                Some(1),
            );
            assert_eq!(shown[0].level, Level::High);
            assert_eq!(texts(&shown[0]), ["71 °C"]);
        }
    }

    #[test]
    fn values_are_measured_to_the_precision_of_their_limits() {
        let bounds = |high: f64, critical: Option<f64>, rate: bool| Bounds {
            high: Some(high),
            critical,
            hold: 0,
            falling: false,
            percentage: !rate,
            rate,
        };
        let tenths = bounds(80.5, None, false);
        for (value, expected) in [
            (80.4, Level::Normal),
            (80.44, Level::Normal),
            // A CPU sample of 80.45 (an `f32`) is 80.449997: 80.4.
            (f64::from(80.45_f32), Level::Normal),
            (80.46, Level::High),
            (80.5, Level::High),
            (80.6, Level::High),
        ] {
            let measured = measured(value, &tenths);
            assert_eq!(tenths.level(measured), expected, "{value} as {measured}");
        }
        // One limit with a tenth measures both to tenths.
        assert_eq!(measured(79.96, &bounds(80., Some(90.5), false)), 80.);
        assert_eq!(measured(79.6, &bounds(80., Some(90.), false)), 80.);
        assert_eq!(measured(1234.56, &bounds(1000.5, None, true)), 1234.56);
    }

    #[test]
    fn gpu_power_share_uses_a_reported_budget_for_watt_thresholds() {
        let mut snap = snapshot();
        snap.hardware.gpus.truncate(1);
        let gpu = &mut snap.hardware.gpus[0];
        gpu.board_power = None;
        gpu.power = Some(75.);
        gpu.board_power_limit = Some(120.);
        let configured = Thresholds(
            [(
                "gpuPower".into(),
                Limit {
                    high: Some(80.),
                    ..Limit::default()
                },
            )]
            .into(),
        );
        let readings = plain(&[Metric::GpuPower]);
        let measured = super::gauges(Some(&snap), &readings, false, &configured);
        assert_eq!(measured[0].value, Some(90.));
        assert_eq!(measured[0].level, Level::High);
        assert_eq!(texts(&measured[0]), ["75% TDP"]);

        snap.hardware.gpus[0].board_power_limit = None;
        let unknown = super::gauges(Some(&snap), &readings, false, &configured);
        assert_eq!(unknown[0].value, None);
        assert_eq!(unknown[0].level, Level::Normal);
        assert_eq!(texts(&unknown[0]), ["75% TDP"]);
    }

    #[test]
    fn set_limits_colour_readings_and_a_pair_by_its_faster_rate() {
        let snap = snapshot();
        let set = Thresholds(
            [
                (
                    "cpu".to_owned(),
                    Limit {
                        high: Some(90.),
                        ..Default::default()
                    },
                ),
                (
                    "gpuTemperature".to_owned(),
                    Limit {
                        critical: Some(80.),
                        ..Default::default()
                    },
                ),
                (
                    "network".to_owned(),
                    Limit {
                        high: Some(1000.),
                        ..Default::default()
                    },
                ),
            ]
            .into(),
        );
        let shown = super::gauges(
            Some(&snap),
            &plain(&[
                Metric::Cpu,
                Metric::GpuTemperature,
                Metric::Network,
                Metric::Uptime,
            ]),
            false,
            &set,
        );
        let levels = shown.iter().map(|gauge| gauge.level).collect::<Vec<_>>();
        assert_eq!(
            levels,
            [Level::Normal, Level::Critical, Level::High, Level::Normal]
        );
        assert_eq!(shown[1].value, Some(80.));
        assert!(shown[3].bounds.is_none());
        let cells = taskbar_groups(&shown, None)[2].cells.clone();
        assert_eq!(
            cells.iter().map(|cell| cell.level).collect::<Vec<_>>(),
            [Level::High, Level::Normal]
        );

        // Held: amber only once it has stayed past the limit.
        let held = Thresholds(
            [(
                "cpu".to_owned(),
                Limit {
                    hold: 3,
                    ..Default::default()
                },
            )]
            .into(),
        );
        let start = Instant::now();
        let mut heat = Heat::default();
        let mut cpu = super::gauges(Some(&snap), &plain(&[Metric::Cpu]), false, &held);
        assert_eq!(cpu[0].level, Level::High);
        settle(&mut heat, &mut cpu, start);
        assert_eq!(cpu[0].level, Level::Normal);
        let mut later = super::gauges(Some(&snap), &plain(&[Metric::Cpu]), false, &held);
        settle(
            &mut heat,
            &mut later,
            start + std::time::Duration::from_secs(3),
        );
        assert_eq!(later[0].level, Level::High);
    }

    #[test]
    fn taskbar_uptime_uses_two_short_units_without_changing_the_desktop() {
        let mut snap = snapshot();
        for secs in [58, 60, 3599, 3600, 48840, 86400, 100 * 86400] {
            snap.system.uptime_ms = secs * 1000;
            let shown = gauges(Some(&snap), &plain(&[Metric::Uptime]), false);
            let groups = taskbar_groups(&shown, None);
            assert_eq!(groups[0].cells[0].value, super::short_uptime(secs));
            assert_eq!(shown[0].parts[0].text, super::status_uptime(secs as f64));
        }
    }

    #[test]
    fn the_taskbar_shows_single_values_by_name_and_rates_by_mark() {
        let snap = snapshot();
        let groups = taskbar_groups(
            &gauges(Some(&snap), &plain(&[Metric::Cpu, Metric::Network]), false),
            None,
        );
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].cells.len(), 1);
        assert_eq!(groups[0].cells[0].level, Level::High);
        assert_eq!(groups[0].cells[0].widest, "100%");
        assert_eq!(groups[0].tone, TaskbarTone::Cpu);
        assert_eq!(groups[1].tone, TaskbarTone::Network);
        assert!(groups[0].history.is_empty());
        assert_eq!(
            groups[1]
                .cells
                .iter()
                .map(|cell| cell.label.as_str())
                .collect::<Vec<_>>(),
            ["↓", "↑"]
        );
        let groups = taskbar_groups(
            &gauges(
                Some(&snap),
                &plain(&[
                    Metric::Cpu,
                    Metric::CpuTemperature,
                    Metric::CpuPower,
                    Metric::Memory,
                    Metric::MemoryUsed,
                    Metric::GpuTemperature,
                ]),
                false,
            ),
            None,
        );
        let cells = groups
            .iter()
            .map(|group| &group.cells[0])
            .collect::<Vec<_>>();
        let tag = |key: &str| argus_core::i18n::text(&format!("components.metric.{key}.tag"));
        assert_eq!(
            cells
                .iter()
                .map(|cell| cell.name.clone())
                .collect::<Vec<_>>(),
            [
                String::new(),
                tag("cpuTemperature"),
                tag("cpuPower"),
                String::new(),
                String::new(),
                String::new(),
            ]
        );
        assert!(cells[0].run == cells[1].run && cells[1].run == cells[2].run);
        assert!(cells[2].run != cells[3].run && cells[3].run != cells[4].run);
        assert!(cells[4].run != cells[5].run);
    }

    #[test]
    fn a_reading_of_its_own_name_goes_by_it_wherever_it_shows() {
        let snap = snapshot();
        let shown = gauges(
            Some(&snap),
            &plain(&[
                Metric::Cpu,
                Metric::CpuTemperature,
                Metric::Network,
                Metric::Memory,
            ]),
            false,
        );
        let text = |key: &str| argus_core::i18n::text(&format!("components.metric.{key}"));
        // Without names: the parameter after its device, a pair's marks
        // alone, else the short name.
        assert_eq!(
            usual_names(
                &shown,
                &TaskbarMonitor {
                    style: TaskbarStyle::Capsules,
                    ..Default::default()
                }
            ),
            [
                text("cpu.short"),
                text("cpuTemperature.tag"),
                String::new(),
                text("memory.short"),
            ]
        );
        let names = BTreeMap::from([
            ("cpuTemperature".to_owned(), "核心".to_owned()),
            ("network".to_owned(), "Net".to_owned()),
            // Not shown: nothing to name.
            ("gpu".to_owned(), "dGPU".to_owned()),
        ]);
        let groups = with_names(taskbar_groups(&shown, None), &shown, &names);
        let cells = |index: usize| {
            groups[index]
                .cells
                .iter()
                .map(|cell| (cell.label.as_str(), cell.name.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(cells(0), [(text("cpu.short").as_str(), "")]);
        assert_eq!(cells(1), [("核心", "核心")]);
        assert_eq!(cells(2), [("Net↓", ""), ("Net↑", "")]);
        assert_eq!(cells(3), [(text("memory.short").as_str(), "")]);
        // The reading keeps its run: still one device with the CPU's.
        assert_eq!(groups[0].cells[0].run, groups[1].cells[0].run);
        // An empty name hides the usual one, in every place; a pair keeps
        // its marks.
        let names = ["cpu", "cpuTemperature", "network"].map(|key| (key.to_owned(), String::new()));
        let groups = with_names(taskbar_groups(&shown, None), &shown, &names.into());
        let tags = crate::taskbar_layout::label_tags(&groups, 2);
        assert_eq!(tags[..2], [Some(String::new()), Some(String::new())]);
        let marks = groups[2].cells.iter().map(|cell| cell.label.as_str());
        assert_eq!(marks.collect::<Vec<_>>(), ["↓", "↑"]);
    }

    #[test]
    fn a_reading_heading_a_column_of_labels_goes_by_its_devices_name() {
        let snap = snapshot();
        // On two rows the GPU's power opens a column of its own (issue #553).
        let shown = gauges(
            Some(&snap),
            &plain(&[Metric::Gpu, Metric::GpuTemperature, Metric::GpuPower]),
            false,
        );
        let text = |key: &str| argus_core::i18n::text(&format!("components.metric.{key}"));
        let named = |gauges: &[Gauge], style, rows| {
            let monitor = TaskbarMonitor {
                style,
                rows,
                ..Default::default()
            };
            usual_names(gauges, &monitor)
        };
        let power = |style, rows| named(&shown, style, rows).swap_remove(2);
        assert_eq!(power(TaskbarStyle::Labels, 2), text("gpuPower.short"));
        // In one row it stands after the GPU's share; elsewhere its colour
        // names the device.
        assert_eq!(power(TaskbarStyle::Labels, 1), text("gpuPower.tag"));
        assert_eq!(power(TaskbarStyle::Capsules, 2), text("gpuPower.tag"));
        // Graphs lays out like labels on two rows, whatever rows say.
        assert_eq!(power(TaskbarStyle::Graphs, 2), text("gpuPower.short"));
        assert_eq!(power(TaskbarStyle::Graphs, 1), text("gpuPower.short"));
        // Under the GPU's share it goes by its own name on two rows too.
        let under = gauges(Some(&snap), &plain(&[Metric::Gpu, Metric::GpuPower]), false);
        for style in [TaskbarStyle::Labels, TaskbarStyle::Graphs] {
            assert_eq!(named(&under, style, 2)[1], text("gpuPower.tag"));
        }
    }

    #[test]
    fn a_pair_swapped_shows_the_other_way_up_each_rate_as_it_was() {
        // CPU, memory and both rates, received the faster.
        let mut shown = format_sample(false);
        shown[2].level = Level::High;
        let names = BTreeMap::from([("network".to_owned(), "Net".to_owned())]);
        let cells = |swapped: &[&str]| {
            let swapped = swapped.iter().map(|key| key.to_string()).collect();
            with_swapped(
                with_names(taskbar_groups(&shown, None), &shown, &names),
                &shown,
                &swapped,
            )
            .into_iter()
            .map(|group| {
                group
                    .cells
                    .into_iter()
                    .map(|cell| (cell.label, cell.value, cell.level))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
        };
        let usual = cells(&[]);
        let rate = |label: &str, at: usize, level| {
            (label.to_owned(), shown[2].parts[at].text.clone(), level)
        };
        assert_eq!(
            usual[2],
            [rate("Net↓", 0, Level::High), rate("Net↑", 1, Level::Normal)]
        );
        // Sent above received, the faster still amber; a single value and a
        // pair not shown stay as they are.
        let swapped = cells(&["network", "cpu", "disk"]);
        assert_eq!(
            swapped[2],
            [rate("Net↑", 1, Level::Normal), rate("Net↓", 0, Level::High)]
        );
        assert_eq!(swapped[..2], usual[..2]);
        // Another adapter's pair is not this one.
        assert_eq!(cells(&["network@nic:x"]), usual);
    }

    fn several() -> Snapshot {
        Snapshot {
            hardware: Hardware {
                gpus: vec![
                    GpuStats {
                        info: gpu_info("NVIDIA GeForce RTX 4060 Laptop GPU", 8_589_934_592),
                        util: 40.0,
                        ..Default::default()
                    },
                    GpuStats {
                        info: gpu_info("Intel(R) UHD Graphics", 134_217_728),
                        util: 7.0,
                        ..Default::default()
                    },
                ],
                disks: vec![
                    DiskStats {
                        info: disk_info(
                            0,
                            "nvme",
                            "Samsung SSD 990 PRO 2TB",
                            2_000_000_000_000,
                            vec!["C:".into()],
                        ),
                        read: Some(1_048_576),
                        write: Some(0),
                        active: Some(20.0),
                        temperature: Some(45.0),
                        ..Default::default()
                    },
                    DiskStats {
                        info: disk_info(1, "sata", "WDC WD40", 4_000_000_000_000, Vec::new()),
                        read: Some(0),
                        write: Some(2_097_152),
                        active: Some(60.0),
                        temperature: Some(35.0),
                        ..Default::default()
                    },
                ],
                nics: vec![
                    NicStats {
                        info: nic_info("", "WLAN", "Intel Wi-Fi 6E AX211"),
                        rx: 4096,
                        tx: 1024,
                    },
                    NicStats {
                        info: nic_info("", "vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter"),
                        rx: 2048,
                        tx: 0,
                    },
                ],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn of(metric: Metric, device: &Device) -> Reading {
        Reading::of(metric, Some(device.key.clone()))
    }

    #[test]
    fn devices_are_told_apart_by_letters_names_and_models() {
        let snapshot = several();
        let disks = devices(Some(&snapshot), "disk");
        assert_eq!(
            (disks[0].title.as_str(), disks[0].short.as_str()),
            ("C:", "C:")
        );
        assert!(disks[0].detail.starts_with("Samsung SSD 990 PRO 2TB · "));
        assert_eq!(disks[1].short, "#1");
        let gpus = devices(Some(&snapshot), "gpu");
        assert_eq!(gpus[0].name, "RTX 4060 Laptop GPU");
        assert_eq!(gpus[1].name, "Intel UHD Graphics");
        assert_eq!(
            main_gpu_key(Some(&snapshot), &gpus).as_deref(),
            Some(gpus[0].key.as_str())
        );
        let nics = devices(Some(&snapshot), "network");
        assert_eq!(nics[1].short, "vEthe…");
        assert_eq!(gpu_name("AMD Radeon(TM) Graphics"), "AMD Radeon Graphics");
        assert_eq!(gpu_name("AMD Radeon RX 7900 XTX"), "RX 7900 XTX");
        assert_eq!(absent_name("disk:usb|Portable SSD|1000#1"), "Portable SSD");
        assert_eq!(absent_name("nic:Intel Wi-Fi|WLAN"), "WLAN");
        assert_eq!(
            absent_name("gpu:NVIDIA GeForce RTX 4060"),
            "NVIDIA GeForce RTX 4060"
        );
    }

    #[test]
    fn a_completed_nvme_model_keeps_saved_keys_even_with_duplicate_descriptors() {
        let mut snapshot = several();
        let reported = "NVMe Samsung SSD 970";
        for (index, disk) in snapshot.hardware.disks.iter_mut().enumerate() {
            disk.info = disk_info(
                index as u32,
                "nvme",
                reported,
                1_000_204_886_016,
                Vec::new(),
            );
        }
        let before = devices(Some(&snapshot), "disk")
            .into_iter()
            .map(|disk| disk.key)
            .collect::<Vec<_>>();
        let info = Arc::make_mut(&mut snapshot.hardware.disks[0].info);
        let model = "Samsung SSD 970 EVO Plus 1TB";
        info.reported_model = Some(std::mem::replace(&mut info.model, model.into()));
        let after = devices(Some(&snapshot), "disk");
        assert!(after[0].detail.starts_with(model));
        assert!(after[1].detail.starts_with(reported));
        assert_eq!(after[0].key, before[0]);
        assert_eq!(after[1].key, before[1]);
        assert_ne!(after[0].key, after[1].key);
    }

    #[test]
    fn a_resolved_gpu_model_keeps_both_saved_keys_when_the_reported_names_match() {
        let mut snapshot = several();
        let reported = "AMD Radeon(TM) Graphics";
        let model = "AMD Radeon PRO W6600";
        for gpu in &mut snapshot.hardware.gpus {
            Arc::make_mut(&mut gpu.info).name = reported.into();
        }
        let saved = devices(Some(&snapshot), "gpu")
            .into_iter()
            .map(|gpu| gpu.key)
            .collect::<Vec<_>>();
        let card = Arc::make_mut(&mut snapshot.hardware.gpus[0].info);
        card.reported_name = Some(std::mem::replace(&mut card.name, model.into()));
        let gpus = devices(Some(&snapshot), "gpu");
        assert_eq!(gpus[0].title, model);
        assert_eq!(gpus[1].title, reported);
        assert_eq!(gpus[0].key, saved[0]);
        assert_eq!(gpus[1].key, saved[1]);
        assert_ne!(saved[0], saved[1]);
    }

    #[test]
    fn gpu_numbers_follow_the_sample_while_saved_readings_follow_the_device() {
        crate::catalog::register();
        let mut snapshot = several();
        let gpus = devices(Some(&snapshot), "gpu");
        let discrete = of(Metric::Gpu, &gpus[0]);
        let integrated = of(Metric::Gpu, &gpus[1]);
        let saved = [discrete, integrated, Reading::from(Metric::Gpu)];
        let prefix = argus_core::i18n::text("common.resource.gpu");
        for (discrete_index, integrated_index) in [(0, 1), (1, 0)] {
            let shown = gauges(Some(&snapshot), &saved, false);
            let groups = taskbar_groups(&shown, None);
            for (slot, index) in [(0, discrete_index), (1, integrated_index)] {
                let cell = &groups[slot].cells[0];
                assert_eq!(cell.label, format!("{prefix}{index}"));
                assert_eq!(cell.key, saved[slot].text());
            }
            assert_eq!(texts(&shown[2]), texts(&shown[0]));
            assert_ne!(texts(&shown[2]), texts(&shown[1]));
            assert_eq!(
                shown[2].short,
                argus_core::i18n::text("components.metric.gpu.short")
            );
            snapshot.hardware.gpus.reverse();
        }
        snapshot.hardware.gpus.truncate(1);
        assert_eq!(devices(Some(&snapshot), "gpu")[0].short, prefix);
    }

    #[test]
    fn a_device_s_readings_keep_to_it() {
        // Build both device labels and gauges from the same catalog even
        // when another test registers desktop translations concurrently.
        crate::catalog::register();
        let snapshot = several();
        let (disks, gpus, nics) = (
            devices(Some(&snapshot), "disk"),
            devices(Some(&snapshot), "gpu"),
            devices(Some(&snapshot), "network"),
        );
        let shown = gauges(
            Some(&snapshot),
            &[
                of(Metric::DiskTemperature, &disks[1]),
                of(Metric::Disk, &disks[0]),
                of(Metric::Gpu, &gpus[1]),
                of(Metric::Network, &nics[1]),
                Reading::from(Metric::DiskActive),
                Reading::from(Metric::Gpu),
                Reading::of(Metric::DiskActive, Some("disk:usb|Gone|1".into())),
            ],
            false,
        );
        assert_eq!(
            texts(&shown[0]),
            [crate::regional::number!("{:.0} °C", 35.)]
        );
        assert_eq!(shown[0].short, "#1");
        assert_eq!(shown[1].name, "C:");
        assert!(texts(&shown[1])[0].ends_with("MB/s"));
        assert_eq!(texts(&shown[1])[1], "0 KB/s");
        assert_eq!(
            shown[1].parts[0].mark,
            argus_core::i18n::text("components.metric.read")
        );
        let cells = taskbar_groups(&shown, None);
        assert_eq!(
            cells[1].cells[0].label,
            format!("C:{}", argus_core::i18n::text("components.metric.read"))
        );
        assert_eq!(cells[3].cells[1].label, "vEthe…↑");
        assert_eq!(
            taskbar_groups(
                &gauges(Some(&snapshot), &[Reading::from(Metric::Network)], false),
                None
            )[0]
            .cells[0]
                .label,
            "↓"
        );
        assert_eq!(texts(&shown[2]), ["7%"]);
        assert_eq!(shown[2].short, gpus[1].short);
        assert_eq!(texts(&shown[3]), ["2 KB/s", "0 KB/s"]);
        assert_eq!(texts(&shown[4]), ["60%"]);
        assert_eq!(texts(&shown[5]), ["40%"]);
        assert_eq!(texts(&shown[6]), [argus_core::i18n::text("format.missing")]);
        assert!(!shown[6].bar || shown[6].fraction.is_none());
    }

    #[test]
    fn readings_go_by_kind_then_device_then_metric() {
        let snapshot = several();
        let disks = devices(Some(&snapshot), "disk");
        let gone = Reading::of(Metric::Disk, Some("disk:usb|Gone|1".into()));
        let readings = vec![
            of(Metric::Disk, &disks[1]),
            Reading::from(Metric::Network),
            gone.clone(),
            of(Metric::DiskActive, &disks[0]),
            Reading::from(Metric::Cpu),
            Reading::from(Metric::Disk),
            of(Metric::Disk, &disks[0]),
        ];
        assert_eq!(
            arrange(Some(&snapshot), &[], readings.clone()),
            [
                Reading::from(Metric::Cpu),
                Reading::from(Metric::Disk),
                of(Metric::Disk, &disks[0]),
                of(Metric::DiskActive, &disks[0]),
                of(Metric::Disk, &disks[1]),
                gone.clone(),
                Reading::from(Metric::Network),
            ]
        );
        let order = with_metrics(
            &with_kinds(&[], &["disk", "cpu"]),
            &[Metric::DiskActive, Metric::Disk],
        );
        assert_eq!(
            arrange(Some(&snapshot), &order, readings),
            [
                Reading::from(Metric::Disk),
                of(Metric::DiskActive, &disks[0]),
                of(Metric::Disk, &disks[0]),
                of(Metric::Disk, &disks[1]),
                gone,
                Reading::from(Metric::Cpu),
                Reading::from(Metric::Network),
            ]
        );
    }

    /// `snapshot` with a hot spot and memory temperature on its main GPU,
    /// two memory modules' temperatures and two motherboard fans.
    fn sensed() -> Snapshot {
        let mut sample = snapshot();
        sample.hardware.gpus[1].details = Some(Arc::new(GpuDetails {
            hotspot_c: Some(96.),
            memory_c: Some(84.),
            ..Default::default()
        }));
        sample.hardware.memory_sensors = Some(Arc::new(MemorySensors {
            temperatures: vec![
                MemoryTemperature {
                    address: 0x50,
                    celsius: 47.5,
                },
                MemoryTemperature {
                    address: 0x52,
                    celsius: 51.2,
                },
            ],
            ..Default::default()
        }));
        sample.hardware.cpu_sensors.as_mut().unwrap().board_fans = vec![
            CpuFanReading {
                channel: 1,
                rpm: 812.,
                header: Some("CPU_FAN".into()),
            },
            CpuFanReading {
                channel: 4,
                rpm: 1430.,
                header: None,
            },
        ];
        sample
    }

    const SENSED: [Metric; 4] = [
        Metric::GpuHotspot,
        Metric::GpuMemoryTemperature,
        Metric::MemoryTemperature,
        Metric::BoardFan,
    ];

    #[test]
    fn a_gpu_fan_at_rest_reads_zero_and_a_board_fan_nothing() {
        crate::catalog::register();
        let mut sample = sensed();
        sample.hardware.gpus[1].fan_rpm = Some(0);
        for fan in &mut sample.hardware.cpu_sensors.as_mut().unwrap().board_fans {
            fan.rpm = 0.;
        }
        let read = |sample: &Snapshot| {
            gauges(
                Some(sample),
                &plain(&[Metric::GpuFan, Metric::BoardFan]),
                false,
            )
            .iter()
            .map(|gauge| texts(gauge)[0].to_owned())
            .collect::<Vec<_>>()
        };
        let missing = argus_core::i18n::text("format.missing");
        assert_eq!(read(&sample), ["0 RPM".to_owned(), missing.to_string()]);
        sample.hardware.gpus[1].fan_rpm = None;
        assert_eq!(read(&sample)[0], missing.to_string());
    }

    #[test]
    fn hot_spots_memory_temperatures_and_board_fans_read_the_sample() {
        let sample = sensed();
        let mut readings = plain(&SENSED);
        readings.push(Reading::of(Metric::BoardFan, Some(fan_key(1))));
        let shown = gauges(Some(&sample), &readings, false);
        let values = shown.iter().map(|gauge| gauge.value).collect::<Vec<_>>();
        // The hottest module and the fastest fan without one named.
        assert_eq!(
            values,
            [Some(96.), Some(84.), Some(51.), Some(1430.), Some(812.)]
        );
        // A GPU's hot spot and memory are high later than the GPU is.
        assert!(high(&shown[0]));
        assert!(!high(&shown[1]));
        assert!(shown.iter().all(|gauge| gauge.trend.is_some()));
        // The curve follows the fastest fan at each sample.
        let mut timeline = model::Timeline::new();
        timeline.push(&sample, 1000.);
        let latest = |gauge: &Gauge| {
            combined(&timeline, gauge.trend.as_ref().unwrap(), 1)[0].map(f64::round)
        };
        assert_eq!(latest(&shown[0]), Some(96.));
        assert_eq!(latest(&shown[2]), Some(51.));
        assert_eq!(latest(&shown[3]), Some(1430.));
        assert_eq!(latest(&shown[4]), Some(812.));
    }

    #[test]
    fn a_missing_memory_temperature_says_what_its_sensors_said() {
        use argus_core::hardware::SensorState;
        let readings = plain(&[Metric::MemoryTemperature, Metric::CpuTemperature]);
        let word = |gap: SensorGap| argus_core::i18n::text(gap.word());
        let dash = argus_core::i18n::text("format.missing");
        let shown = |memory: Option<SensorState>, service: bool, gap| {
            let mut sample = snapshot();
            let cpu = sample.hardware.cpu_sensors.as_mut().unwrap();
            cpu.state = SensorState::Ready;
            cpu.package_celsius = None;
            cpu.memory_snapshot_available = service;
            sample.hardware.memory_sensors = memory.map(|state| {
                Arc::new(MemorySensors {
                    temperature_state: state,
                    ..Default::default()
                })
            });
            let mut shown = gauges(Some(&sample), &readings, false);
            mark_sensor_gaps(&mut shown, Some(&sample), Some(gap));
            let part = &shown[0].parts[0];
            // The CPU's temperature still goes by the CPU's sensors.
            assert_eq!(shown[1].parts[0].text, word(gap));
            (part.text.clone(), part.quiet)
        };
        let unsupported = SensorGap::Unsupported;
        // No frame yet, or none young enough: a dash, not "unsupported".
        assert_eq!(shown(None, true, unsupported), (dash.clone(), false));
        // A read that failed this once, or one still to come.
        for state in [SensorState::NoData, SensorState::Pending] {
            assert_eq!(shown(Some(state), true, unsupported), (dash.clone(), false));
        }
        // No sensor on these modules, or a service that reads none.
        assert_eq!(
            shown(Some(SensorState::Unsupported), true, unsupported),
            (word(unsupported), true)
        );
        assert_eq!(shown(None, false, unsupported), (word(unsupported), true));
        // The driver standing in the way.
        let failing = SensorGap::Failing(SensorState::DriverUnavailable);
        assert_eq!(
            shown(Some(SensorState::DriverUnavailable), true, unsupported),
            (word(failing), true)
        );
        // Sensors off say so whatever the last frame was.
        assert_eq!(
            shown(Some(SensorState::NoData), true, SensorGap::Off),
            (word(SensorGap::Off), true)
        );
    }

    #[test]
    fn a_fan_header_identifies_the_choice_without_changing_the_device() {
        crate::catalog::register();
        let mut sample = sensed();
        let fan = &mut sample.hardware.cpu_sensors.as_mut().unwrap().board_fans[0];
        fan.channel = 19;
        fan.header = Some("MOS_FAN1".into());
        let rows = devices(Some(&sample), "fan");
        assert_eq!(rows[0].key, fan_key(19));
        assert!(rows[0].title.contains("MOS_FAN1"));
        assert_eq!(rows[0].name, absent_name(&fan_key(19)));
        assert_eq!(rows[1].title, rows[1].name);
    }

    #[test]
    fn a_fan_keeps_its_number_while_it_stands_still() {
        crate::catalog::register();
        let fan = Reading::of(Metric::BoardFan, Some(fan_key(1)));
        let turning = gauges(Some(&sensed()), std::slice::from_ref(&fan), false);
        let still = gauges(Some(&snapshot()), std::slice::from_ref(&fan), false);
        assert_eq!(turning[0].name, still[0].name);
        assert_eq!(still[0].value, None);
        assert_eq!(turning[0].trend, still[0].trend);
        assert_ne!(absent_name(&fan_key(1)), absent_name(&fan_key(4)));
    }

    #[test]
    fn readings_the_computer_does_not_report_are_not_offered() {
        let offers = |sample: Option<&Snapshot>| SENSED.map(|m| offered(sample, m, None));
        assert_eq!(offers(None), [false; 4]);
        assert_eq!(offers(Some(&snapshot())), [false; 4]);
        assert_eq!(offers(Some(&sensed())), [true; 4]);
        // Those every computer may have are, even before the first sample.
        assert!(offered(None, Metric::CpuTemperature, None));
        // A GPU that is powered down may report them once it is up again.
        let mut asleep = snapshot();
        asleep.hardware.gpus[0].low_power = true;
        assert!(!offered(Some(&asleep), Metric::GpuHotspot, None));
        assert!(offered_anywhere(Some(&asleep), Metric::GpuHotspot));
        let blank = gauges(Some(&asleep), &plain(&SENSED), false);
        assert!(blank.iter().all(|gauge| gauge.value.is_none()));
    }

    #[test]
    fn kinds_and_metrics_keep_the_order_they_were_given() {
        let key = |kinds: &[Kind]| kinds.iter().map(|kind| kind.key).collect::<Vec<_>>();
        assert_eq!(order_of(&arranged(&[])), Metric::ALL);
        assert_eq!(
            key(&arranged(&[])),
            [
                "cpu", "memory", "gpu", "npu", "disk", "network", "board", "other"
            ]
        );
        let kinds = arranged(&[Metric::Uptime, Metric::DiskTemperature, Metric::Cpu]);
        assert_eq!(
            key(&kinds),
            [
                "other", "disk", "cpu", "memory", "gpu", "npu", "network", "board"
            ]
        );
        assert_eq!(
            kinds[0].metrics,
            [Metric::Uptime, Metric::Battery, Metric::BatteryPower]
        );
        assert_eq!(
            kinds[1].metrics,
            [Metric::DiskTemperature, Metric::Disk, Metric::DiskActive]
        );
        let order = order_of(&kinds);
        assert_eq!(order.len(), Metric::ALL.len());
        assert_eq!(arranged(&order), kinds);
        assert_eq!(
            key(&arranged(&with_kinds(&order, &["gpu", "other"]))),
            [
                "gpu", "disk", "cpu", "memory", "other", "npu", "network", "board"
            ]
        );
        let cpu = with_metrics(&[], &[Metric::CpuPower, Metric::Cpu]);
        assert_eq!(
            arranged(&cpu)[0].metrics,
            [
                Metric::CpuPower,
                Metric::CpuTemperature,
                Metric::CpuClock,
                Metric::Cpu
            ]
        );
        let other = with_metrics(&order, &[Metric::Battery]);
        assert_eq!(
            arranged(&other)[0].metrics,
            [Metric::Uptime, Metric::Battery, Metric::BatteryPower]
        );
        assert_eq!(
            arranged(&with_metrics(&order, &[Metric::Battery, Metric::Uptime]))[0].metrics,
            [Metric::Battery, Metric::Uptime, Metric::BatteryPower]
        );
    }

    #[test]
    fn combined_curves_align_wrapped_series_and_keep_gaps() {
        let mut timeline = model::Timeline::new();
        let mut first = std::collections::VecDeque::with_capacity(4);
        first.extend([(0., None), (1., Some(1.)), (2., Some(2.)), (3., None)]);
        first.pop_front();
        first.push_back((4., Some(4.)));
        timeline.samples.insert(model::SeriesKey::SystemCpu, first);
        timeline.samples.insert(
            model::SeriesKey::TotalsGpu,
            [(2., Some(3.)), (3., None), (4., Some(1.))].into(),
        );
        let mut trend = Trend::new(
            vec![model::SeriesKey::TotalsGpu, model::SeriesKey::SystemCpu],
            Combine::Sum,
            Scale::Percent,
        );
        assert_eq!(
            combined(&timeline, &trend, 8),
            [Some(1.), Some(5.), None, Some(5.)]
        );
        trend.combine = Combine::Max;
        assert_eq!(combined(&timeline, &trend, 3), [Some(3.), None, Some(4.)]);
        assert!(combined(&timeline, &trend, 0).is_empty());
    }

    #[test]
    fn a_curve_follows_the_timeline_and_scales_to_its_reading() {
        let mut timeline = model::Timeline::new();
        let at = |time: i64, cpu: f32, rx: u64, tx: u64| Snapshot {
            timestamp: time,
            system: SystemStats {
                cpu,
                mem_used: 1,
                mem_total: 4,
                ..Default::default()
            },
            hardware: Hardware {
                nics: vec![NicStats {
                    info: nic_info("1", "WLAN", ""),
                    rx,
                    tx,
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        for (time, cpu, rx, tx) in [
            (1000, 10., 0, 0),
            (2000, 50., 2_097_152, 1_048_576),
            (3000, 30., 4_194_304, 0),
        ] {
            timeline.push(&at(time, cpu, rx, tx), 1000.);
        }
        let latest = at(3000, 30., 4_194_304, 0);
        let shown = gauges(
            Some(&latest),
            &plain(&[Metric::Cpu, Metric::Network]),
            false,
        );
        let groups = taskbar_groups(&shown, Some(&timeline));
        assert_eq!(groups[0].history, [0.1, 0.5, 0.3]);
        assert_eq!(groups[1].history, [0., 0.75, 1.]);
        // The network's two rates keep their own curves, scaled together:
        // the same span as the merged rate, not each series' own peak.
        // Received comes first on the taskbar, and swapping the pair turns
        // them over.
        assert_eq!(groups[1].pair, [vec![0., 0.5, 1.], vec![0., 0.25, 0.]]);
        let swapped = with_swapped(
            groups.clone(),
            &shown,
            &std::collections::BTreeSet::from(["network".to_owned()]),
        );
        assert_eq!(swapped[1].pair, [vec![0., 0.25, 0.], vec![0., 0.5, 1.]]);
    }

    #[test]
    fn a_tunnel_is_listed_but_left_out_of_all_adapters() {
        // #1368: the TUN mode of a proxy doubled the total.
        let mut tunnel = nic_info("2", "TUN", "");
        Arc::get_mut(&mut tunnel).unwrap().tunnel = true;
        let mut latest = Snapshot {
            timestamp: 1000,
            hardware: Hardware {
                nics: vec![
                    NicStats {
                        info: nic_info("1", "Ethernet", ""),
                        rx: 4_194_304,
                        tx: 1_048_576,
                    },
                    NicStats {
                        info: tunnel,
                        rx: 3_145_728,
                        tx: 1_048_576,
                    },
                ],
                ..Default::default()
            },
            ..Default::default()
        };
        let values = |snapshot: &Snapshot, reading: Reading| {
            let shown = gauges(Some(snapshot), &[reading], false);
            shown[0]
                .parts
                .iter()
                .map(|part| part.value)
                .collect::<Vec<_>>()
        };
        let all = || Reading::from(Metric::Network);
        assert_eq!(values(&latest, all()), [Some(4_194_304.), Some(1_048_576.)]);
        let mut timeline = model::Timeline::new();
        timeline.push(&latest, 1000.);
        assert_eq!(
            timeline.max_value(&model::SeriesKey::TotalsNetwork),
            5_242_880.
        );
        let own = of(Metric::Network, &devices(Some(&latest), "network")[1]);
        assert_eq!(values(&latest, own), [Some(3_145_728.), Some(1_048_576.)]);
        // With nothing to carry it, the tunnel is all there is to show.
        latest.hardware.nics.remove(0);
        assert_eq!(values(&latest, all()), [Some(3_145_728.), Some(1_048_576.)]);
    }

    #[test]
    fn a_clock_s_curve_spans_its_own_range() {
        let mut timeline = model::Timeline::new();
        for (time, mhz) in [(1000, 3000), (2000, 4000), (3000, 3500)] {
            timeline.push(
                &Snapshot {
                    timestamp: time,
                    hardware: Hardware {
                        cpu_mhz: Some(mhz),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                1000.,
            );
        }
        let clock = Trend {
            keys: vec![model::SeriesKey::CpuMhz],
            combine: Combine::Sum,
            scale: Scale::Span,
        };
        let curve = history(&timeline, &clock);
        assert!((curve[0] - 1. / 6.).abs() < 1e-6 && (curve[1] - 5. / 6.).abs() < 1e-6);
        assert!((curve[2] - 0.5).abs() < 1e-6);
        let mut steady = model::Timeline::new();
        for time in [1000, 2000] {
            steady.push(
                &Snapshot {
                    timestamp: time,
                    hardware: Hardware {
                        cpu_mhz: Some(3000),
                        ..Default::default()
                    },
                    ..Default::default()
                },
                1000.,
            );
        }
        assert_eq!(history(&steady, &clock), [0.5, 0.5]);
    }

    #[test]
    fn cpu_and_gpu_power_use_whole_watts_without_rounding_the_sample() {
        let mut sample = snapshot();
        let readings = plain(&[Metric::CpuPower, Metric::GpuPower]);
        let room = gauges(None, &readings, false);
        for (watts, shown) in [
            (0.031, "0 W"),
            (0.5, "1 W"),
            (7.4, "7 W"),
            (19.5, "20 W"),
            (195., "195 W"),
        ] {
            sample.hardware.power.package = Some(watts);
            for gpu in &mut sample.hardware.gpus {
                gpu.board_power = Some(watts);
            }
            for (gauge, idle) in gauges(Some(&sample), &readings, false).iter().zip(&room) {
                assert_eq!(texts(gauge), [shown]);
                assert_eq!(gauge.value, Some(f64::from(watts)));
                assert_eq!(gauge.parts[0].widest, idle.parts[0].widest);
                assert_eq!(gauge.parts[0].widest.len(), "999 W".len());
            }
        }
    }

    #[test]
    fn battery_power_sums_batteries_groups_and_splits_signed_pieces() {
        let snap = |batteries: Vec<BatteryStats>| Snapshot {
            hardware: Hardware {
                batteries,
                ..Default::default()
            },
            ..Default::default()
        };
        let multi = snap(vec![
            BatteryStats {
                percent: 80.0,
                rate: Some(-4200),
                plugged_in: false,
                ..Default::default()
            },
            BatteryStats {
                percent: 60.0,
                rate: Some(-3200),
                plugged_in: false,
                ..Default::default()
            },
        ]);
        assert_eq!(
            texts(&gauges(Some(&multi), &plain(&[Metric::BatteryPower]), false)[0]),
            [crate::regional::number!("-{:.1} W", 7.4)]
        );
        let charging = snap(vec![BatteryStats {
            percent: 40.0,
            rate: Some(45000),
            plugged_in: true,
            ..Default::default()
        }]);
        assert_eq!(
            texts(&gauges(Some(&charging), &plain(&[Metric::BatteryPower]), false)[0]),
            ["+45 W"]
        );
        let idle = snap(vec![BatteryStats {
            percent: 100.0,
            rate: Some(0),
            plugged_in: true,
            ..Default::default()
        }]);
        assert_eq!(
            texts(&gauges(Some(&idle), &plain(&[Metric::BatteryPower]), false)[0]),
            [crate::regional::number!("{:.1} W", 0.)]
        );
        let missing = snap(vec![BatteryStats {
            percent: 50.0,
            ..Default::default()
        }]);
        assert_eq!(
            texts(&gauges(Some(&missing), &plain(&[Metric::BatteryPower]), false)[0]),
            [argus_core::i18n::text("format.missing")]
        );
        let mut timeline = model::Timeline::new();
        for (time, rate) in [(1000, -10000), (2000, -20000), (3000, -15000)] {
            timeline.push(
                &Snapshot {
                    timestamp: time,
                    hardware: Hardware {
                        batteries: vec![BatteryStats {
                            percent: 50.0,
                            rate: Some(rate),
                            plugged_in: false,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                1000.,
            );
        }
        let shown = gauges(
            Some(&snapshot()),
            &plain(&[Metric::Battery, Metric::BatteryPower, Metric::Uptime]),
            false,
        );
        assert_eq!(groups(&shown), [0..2, 2..3]);
        let tb = taskbar_groups(&shown[..2], Some(&timeline));
        assert_eq!(tb.len(), 2);
        assert_eq!(tb[0].tone, TaskbarTone::Battery);
        assert_eq!(tb[1].tone, TaskbarTone::Battery);
        assert_eq!(tb[0].cells[0].run, tb[1].cells[0].run);
        assert_eq!(
            tb[1].cells[0].name,
            argus_core::i18n::text("components.metric.batteryPower.tag")
        );
        assert!(!tb[1].history.is_empty());
        assert_eq!(pieces("+45 W"), [("+45".into(), false), ("W".into(), true)]);
        assert_eq!(pieces("-15 W"), [("-15".into(), false), ("W".into(), true)]);
        // A shortened word keeps its full stop.
        assert_eq!(pieces("Выкл."), [("Выкл.".into(), true)]);
        assert_eq!(
            pieces("12 об."),
            [("12".into(), false), ("об.".into(), true)]
        );
    }
}
