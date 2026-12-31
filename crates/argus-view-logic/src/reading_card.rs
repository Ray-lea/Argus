//! What the card of a taskbar monitor's reading shows while the pointer
//! rests on the reading: its device's main value with three more figures
//! (`summary`), and the applications that use the device the most
//! (`busiest_of`), the processes of each together as the processes page
//! groups them (`model::AppKeys`), the other processes summed up
//! below.

use std::collections::HashMap;
use std::sync::Arc;

use argus_core::monitors::{Metric, Reading, Thresholds};
use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};

use crate::gpu_usage::{self, EngineUsage, GpuUsage};
use crate::model;
use crate::monitor_projection::{self, Gauge};
use crate::sensor_gap::SensorGap;
use crate::units::{self, ByteUnit, ByteUnitExt, GIGA};

/// The device a card tells about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Memory,
    Gpu,
    Npu,
    Disk,
    Network,
}

impl Device {
    /// The card a reading opens: its device's. A battery's charge, a
    /// motherboard fan and the time since Windows started have none.
    pub fn of(metric: Metric) -> Option<Self> {
        Some(match metric {
            Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => Self::Cpu,
            Metric::Memory | Metric::MemoryUsed | Metric::MemoryTemperature => Self::Memory,
            Metric::Gpu
            | Metric::GpuTemperature
            | Metric::GpuHotspot
            | Metric::GpuMemoryTemperature
            | Metric::GpuMemory
            | Metric::GpuClock
            | Metric::GpuPower
            | Metric::GpuFan => Self::Gpu,
            Metric::Npu => Self::Npu,
            Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => Self::Disk,
            Metric::Network => Self::Network,
            Metric::BoardFan | Metric::Battery | Metric::BatteryPower | Metric::Uptime => {
                return None;
            }
        })
    }

    /// Its name's key under `common.resource`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
            Self::Npu => "npu",
            Self::Disk => "disk",
            Self::Network => "network",
        }
    }

    /// The card of the reading saved as `text` (`Reading::text`); none for
    /// a reading without one or one this version does not know.
    pub fn of_reading(text: &str) -> Option<Self> {
        Self::of(Reading::parse(text)?.metric)
    }

    /// Whether what an application takes of it is two figures: read and
    /// written, received and sent.
    pub fn pair(self) -> bool {
        matches!(self, Self::Disk | Self::Network)
    }

    /// The reading it shows large: its load, a disk's active time, a
    /// network's rates.
    pub fn main(self) -> Metric {
        match self {
            Self::Cpu => Metric::Cpu,
            Self::Memory => Metric::Memory,
            Self::Gpu => Metric::Gpu,
            Self::Npu => Metric::Npu,
            Self::Disk => Metric::DiskActive,
            Self::Network => Metric::Network,
        }
    }

    /// What `p` takes of it: a share of the processors, bytes of memory,
    /// bytes a second; none where the process cannot tell (a disk's, without
    /// the counters for it). A GPU's share is its engines' (`gpu_busiest`).
    fn figures(self, p: &ProcessRow) -> Option<[f64; 2]> {
        match self {
            Self::Cpu => Some([f64::from(p.cpu), 0.]),
            Self::Memory => Some([p.private_ws as f64, 0.]),
            Self::Gpu | Self::Npu => None,
            Self::Disk => match (p.disk_read, p.disk_write) {
                (None, None) => None,
                (read, write) => Some([read.unwrap_or(0) as f64, write.unwrap_or(0) as f64]),
            },
            Self::Network => Some([p.net_received as f64, p.net_sent as f64]),
        }
    }

    /// The most its applications' figures may add up to: a whole
    /// processor; none for amounts and rates.
    fn most(self) -> Option<f64> {
        (self == Self::Cpu).then_some(100.)
    }
}

/// An application among those using the device the most: its processes
/// together.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its processes' key (`model::AppKeys`): those that ending it
    /// ends.
    pub key: String,
    /// The name and icon of the process its row on the processes page goes
    /// by (`model::lead_order`).
    pub name: String,
    /// How many processes it has.
    pub count: usize,
    /// Each of its processes is told apart from a later one that takes its
    /// PID (its start time is known), so that it can be ended.
    pub ready: bool,
    /// The GPU engine its busiest process uses most, without the adapter
    /// before it: "3D" of "GPU 0 - 3D".
    pub engine: Option<String>,
    /// What its processes take together; the second of a pair, else 0.
    pub figures: [f64; 2],
    /// Its part of the first application's figures, 0–1: the bar under it.
    pub share: f64,
    /// Its busiest process, which its actions take.
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub icon: Option<u32>,
    pub icon_source: crate::process_icon::Source,
    pub path: Option<Arc<str>>,
}

/// The processes using the device besides the applications shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rest {
    pub count: usize,
    pub figures: [f64; 2],
}

/// The applications using a device the most, and the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busiest {
    pub apps: Vec<App>,
    pub rest: Option<Rest>,
    /// No process tells what it takes (a disk's, without per-process
    /// counters).
    pub unknown: bool,
    /// The figures are dedicated GPU memory in bytes, not the engines'
    /// share: the card of the GPU memory reading (issue #525).
    pub memory: bool,
}

/// The `count` applications using `reading`'s device the most in
/// `snapshot` (`busiest`): of a GPU, only its own engines, none of one no
/// longer there; of the GPU memory reading, by dedicated GPU memory; of the
/// network, unknown without per-process counters.
pub fn busiest_of(snapshot: &Snapshot, reading: &Reading, device: Device, count: usize) -> Busiest {
    match device {
        Device::Network if !snapshot.process_network => Busiest {
            unknown: true,
            ..Busiest::default()
        },
        // A process's dedicated memory is its total over every adapter:
        // Windows does not split it by GPU.
        Device::Gpu if reading.metric == Metric::GpuMemory => {
            gpu_memory_busiest(&snapshot.processes, count)
        }
        Device::Npu => {
            let Some(n) = monitor_projection::selected_npu(snapshot, reading.device.as_deref())
            else {
                return Busiest::default();
            };
            let luid = n.id.parse().ok();
            neural_busiest(&snapshot.processes, luid, count)
        }
        Device::Gpu => {
            let gpus = &snapshot.hardware.gpus;
            let place = match &reading.device {
                Some(key) => monitor_projection::distinct(
                    gpus.iter()
                        .map(|gpu| monitor_projection::gpu_key(&gpu.info))
                        .collect(),
                )
                .iter()
                .position(|candidate| candidate == key),
                // The main GPU's: the components page saves it without a key.
                None => monitor_projection::main_gpu(&snapshot.hardware)
                    .and_then(|main| gpus.iter().position(|gpu| std::ptr::eq(gpu, main))),
            };
            match place {
                Some(place) => {
                    let adapter = Adapter {
                        luid: gpus[place].info.id.parse().ok(),
                        label: format!("GPU {place} - "),
                    };
                    gpu_busiest(&snapshot.processes, Some(&adapter), count)
                }
                // No GPU known yet: every engine counts.
                None if reading.device.is_none() => gpu_busiest(&snapshot.processes, None, count),
                None => Busiest::default(),
            }
        }
        _ => busiest(&snapshot.processes, device, count),
    }
}

/// The `count` applications among `processes` using `device` the most,
/// busiest first, and how many other processes use it and how much. The
/// idle processor's process counts for none.
pub fn busiest(processes: &[ProcessRow], device: Device, count: usize) -> Busiest {
    if device == Device::Npu {
        return neural_busiest(processes, None, count);
    }
    if device == Device::Gpu {
        return gpu_busiest(processes, None, count);
    }
    ranked(processes, |p| device.figures(p), device.most(), count)
}

/// The `count` applications among `processes` holding the most dedicated
/// GPU memory, in bytes.
pub fn gpu_memory_busiest(processes: &[ProcessRow], count: usize) -> Busiest {
    Busiest {
        memory: true,
        ..ranked(
            processes,
            |p| p.gpu_dedicated.map(|bytes| [bytes as f64, 0.]),
            None,
            count,
        )
    }
}

/// The `count` applications whose processes' `figures` add up the most,
/// each capped at `most`.
fn ranked(
    processes: &[ProcessRow],
    figures_of: impl Fn(&ProcessRow) -> Option<[f64; 2]>,
    most: Option<f64>,
    count: usize,
) -> Busiest {
    struct Group<'a> {
        figures: [f64; 2],
        processes: usize,
        /// Its processes with a figure above nothing.
        using: usize,
        ready: bool,
        top: &'a ProcessRow,
        top_total: f64,
        /// The process that names it (`model::lead_order`).
        lead: &'a ProcessRow,
    }
    // An idle reading needs no application keys. Once any process is busy,
    // group all of them: an idle parent can still name a busy child.
    let mut rows = processes.iter().filter(|p| p.pid > 0);
    let mut known = false;
    let busy = rows.clone().filter_map(&figures_of).any(|[a, b]| {
        known = true;
        a > 0. || b > 0.
    });
    if !busy {
        return Busiest {
            unknown: !known && rows.next().is_some(),
            ..Busiest::default()
        };
    }

    let keys = model::AppKeys::of(processes);
    let mut groups: HashMap<&str, Group> = HashMap::new();
    for (index, p) in processes.iter().enumerate().filter(|(_, p)| p.pid > 0) {
        let figures = figures_of(p).unwrap_or_default();
        let total = figures[0] + figures[1];
        let group = groups.entry(keys.get(index)).or_insert_with(|| Group {
            figures: [0.; 2],
            processes: 0,
            using: 0,
            ready: true,
            top: p,
            top_total: f64::NEG_INFINITY,
            lead: p,
        });
        if group.processes != 0 && model::lead_order(p) < model::lead_order(group.lead) {
            group.lead = p;
        }
        group.figures[0] += figures[0];
        group.figures[1] += figures[1];
        group.processes += 1;
        group.using += usize::from(total > 0.);
        group.ready &= p.create_time.0 >= 0;
        if total > group.top_total {
            group.top = p;
            group.top_total = total;
        }
    }
    let total = |group: &Group| group.figures[0] + group.figures[1];
    let mut groups = groups
        .into_iter()
        .filter(|(_, group)| total(group) > 0.)
        .collect::<Vec<_>>();
    // The same order at every sample for equal figures.
    groups.sort_by(|(_, a), (_, b)| {
        total(b)
            .total_cmp(&total(a))
            .then_with(|| a.top.pid.cmp(&b.top.pid))
    });
    let first = groups.first().map_or(0., |(_, group)| total(group));
    let shown = groups.len().min(count);
    let apps = groups[..shown]
        .iter()
        .map(|(key, group)| {
            let p = group.top;
            let figures = match most {
                Some(most) => [group.figures[0].min(most), group.figures[1]],
                None => group.figures,
            };
            App {
                key: (*key).to_owned(),
                name: model::title(group.lead),
                count: group.processes,
                ready: group.ready,
                engine: None,
                figures,
                share: if first > 0. {
                    (total(group) / first).min(1.)
                } else {
                    0.
                },
                pid: p.pid,
                create_time: p.create_time,
                icon: group.lead.icon,
                icon_source: crate::process_icon::Source::of(group.lead),
                path: p.path.clone(),
            }
        })
        .collect();
    let rest = groups[shown..]
        .iter()
        .fold(None, |rest: Option<Rest>, (_, group)| {
            let rest = rest.unwrap_or_default();
            Some(Rest {
                count: rest.count + group.using,
                figures: [
                    rest.figures[0] + group.figures[0],
                    rest.figures[1] + group.figures[1],
                ],
            })
        })
        .map(|rest| match most {
            Some(most) => Rest {
                figures: [rest.figures[0].min(most), rest.figures[1]],
                ..rest
            },
            None => rest,
        });
    Busiest {
        apps,
        rest,
        unknown: false,
        memory: false,
    }
}

/// One GPU among the engines a process uses.
struct Adapter {
    /// Its LUID, by which engines name their adapter (`GpuEngineUsage::adapter`).
    luid: Option<u64>,
    /// How older readings, naming only the busiest engine, begin it: "GPU 0 - ".
    label: String,
}

impl Adapter {
    /// What `process` takes of this GPU's engines.
    fn usage(&self, process: &ProcessRow) -> GpuUsage {
        if process.gpu_engines.is_empty() {
            let ours = process
                .gpu_engine
                .as_deref()
                .is_some_and(|name| name.starts_with(&self.label));
            return if ours {
                GpuUsage::of_process(process)
            } else {
                GpuUsage::default()
            };
        }
        GpuUsage {
            engines: process
                .gpu_engines
                .iter()
                .filter(|engine| self.luid.is_some() && engine.adapter() == self.luid)
                .map(|engine| EngineUsage {
                    id: engine.id.to_string(),
                    name: engine.name.to_string(),
                    util: f64::from(engine.util),
                })
                .collect(),
            ..GpuUsage::default()
        }
    }
}

/// `busiest` for a single engine (e.g. `"3D"`, `"Copy"`, `"Video Decode"`) of
/// the GPU identified by `gpu_key` (matching `monitor_projection::distinct`
/// over `gpu_key`).
pub fn gpu_engine_busiest(
    snapshot: &Snapshot,
    gpu_key: &str,
    engine_name: &str,
    count: usize,
) -> Busiest {
    let gpus = &snapshot.hardware.gpus;
    let place = monitor_projection::distinct(
        gpus.iter()
            .map(|gpu| monitor_projection::gpu_key(&gpu.info))
            .collect(),
    )
    .iter()
    .position(|candidate| candidate == gpu_key);
    let Some(place) = place else {
        return Busiest::default();
    };
    let adapter = Adapter {
        luid: gpus[place].info.id.parse().ok(),
        label: format!("GPU {place} - "),
    };
    engine_busiest(&snapshot.processes, count, |p| {
        let mut usage = adapter.usage(p);
        let matches_engine =
            |name: &str| name.split_once(" - ").map_or(name, |(_, short)| short) == engine_name;
        if !usage.engines.is_empty() {
            usage.engines.retain(|e| matches_engine(&e.name));
            usage.engine = None;
            usage.gpu = 0.;
            usage
        } else if usage.engine.as_deref().is_some_and(matches_engine) {
            usage
        } else {
            GpuUsage::default()
        }
    })
}

/// `busiest` for a GPU, of `adapter`'s engines or of all: an application's
/// share is that of its busiest engine with its processes' work on each
/// engine added up (`gpu_usage::aggregate`), as the processes page groups it.
fn gpu_busiest(processes: &[ProcessRow], adapter: Option<&Adapter>, count: usize) -> Busiest {
    engine_busiest(processes, count, |p| {
        adapter.map_or_else(|| GpuUsage::of_process(p), |gpu| gpu.usage(p))
    })
}

fn neural_busiest(processes: &[ProcessRow], luid: Option<u64>, count: usize) -> Busiest {
    let mut ranked = engine_busiest(processes, count, |p| {
        GpuUsage::of_npu(p, luid).unwrap_or_default()
    });
    ranked.unknown = !processes.iter().any(|p| p.npu.is_some());
    ranked
}

fn engine_busiest(
    processes: &[ProcessRow],
    count: usize,
    usage_of: impl Fn(&ProcessRow) -> GpuUsage,
) -> Busiest {
    let keys = model::AppKeys::of(processes);
    let mut members = HashMap::<&str, Vec<&ProcessRow>>::new();
    for (index, p) in processes.iter().enumerate().filter(|(_, p)| p.pid > 0) {
        members.entry(keys.get(index)).or_default().push(p);
    }
    let mut groups = Vec::new();
    for (key, members) in members {
        // The process using the engines the most, which the application's
        // actions take; how many use them at all.
        let mut top = None;
        let mut peak = 0.;
        let mut using = 0;
        let usage = gpu_usage::aggregate(members.iter().map(|&p| {
            let own = usage_of(p);
            let usage = gpu_usage::aggregate([own]);
            if usage.gpu > peak {
                top = Some(p);
                peak = usage.gpu;
            }
            using += usize::from(usage.gpu > 0.);
            usage
        }));
        let Some(p) = top else { continue };
        let lead = members
            .iter()
            .copied()
            .min_by_key(|m| model::lead_order(m))
            .unwrap_or(p);
        let app = App {
            key: key.to_owned(),
            name: model::title(lead),
            count: members.len(),
            ready: members.iter().all(|p| p.create_time.0 >= 0),
            engine: usage.engine.as_deref().map(|engine| {
                engine
                    .split_once(" - ")
                    .map_or(engine, |(_, name)| name)
                    .to_owned()
            }),
            figures: [usage.gpu, 0.],
            share: 0.,
            pid: p.pid,
            create_time: p.create_time,
            icon: lead.icon,
            icon_source: crate::process_icon::Source::of(lead),
            path: p.path.clone(),
        };
        groups.push((app, usage, using));
    }
    // The same order at every sample for equal figures.
    groups.sort_by(|(a, ..), (b, ..)| {
        b.figures[0]
            .total_cmp(&a.figures[0])
            .then_with(|| a.pid.cmp(&b.pid))
    });
    let others = groups.split_off(groups.len().min(count));
    let rest = (!others.is_empty()).then(|| Rest {
        count: others.iter().map(|(.., using)| using).sum(),
        figures: [
            gpu_usage::aggregate(others.into_iter().map(|(_, usage, _)| usage)).gpu,
            0.,
        ],
    });
    let first = groups.first().map_or(0., |(app, ..)| app.figures[0]);
    Busiest {
        apps: groups
            .into_iter()
            .map(|(app, ..)| App {
                share: app.figures[0] / first,
                ..app
            })
            .collect(),
        rest,
        unknown: false,
        memory: false,
    }
}

/// A figure below the main one: its name's key under
/// `components.taskbar.detail.stat`, and its value as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub name: &'static str,
    pub value: String,
    /// `value` says why there is none (`monitor_projection::Part::quiet`).
    pub quiet: bool,
}

/// What a card shows of its device: what tells the device apart (its
/// model, its size, its adapter), its main reading, and three more figures.
#[derive(Clone, Debug)]
pub struct Summary {
    pub subtitle: String,
    pub main: Gauge,
    pub stats: Vec<Stat>,
    /// The device on the performance page that the card opens: "cpu",
    /// "memory", "gpu:…", "disk:…" or "nic:…"; the processor's for a GPU or
    /// disk no longer there, none for a network adapter no longer there.
    pub page: String,
    /// Why the processor's temperature is missing, on its card: what the
    /// card says under its figures, with the way to the setting.
    pub sensors: Option<SensorGap>,
}

/// What `reading`'s card shows of `device` in `snapshot`: rates in bits
/// when `bits`, levels by `thresholds`. A disk's or a connection's reading
/// without a device of its own tells of the busiest. `gap` is why a value
/// only the kernel sensors give is missing (`SensorGap::for_missing`).
pub fn summary(
    snapshot: &Snapshot,
    reading: &Reading,
    device: Device,
    bits: bool,
    thresholds: &Thresholds,
    gap: Option<SensorGap>,
) -> Summary {
    let at = |metric: Metric| Reading::of(metric, reading.device.clone());
    let missing = || argus_core::i18n::text("format.missing");
    let units = ByteUnit::current();
    let gigabytes = |bytes: u64| units.figure(bytes as f64, GIGA, 1);
    let mut readings = vec![at(device.main())];
    readings.extend(
        match device {
            Device::Cpu => &[Metric::CpuTemperature, Metric::CpuClock, Metric::CpuPower][..],
            Device::Memory => &[Metric::MemoryUsed],
            Device::Gpu => &[Metric::GpuTemperature, Metric::GpuPower],
            Device::Disk => &[Metric::Disk, Metric::DiskTemperature],
            Device::Network | Device::Npu => &[],
        }
        .iter()
        .map(|metric| at(*metric)),
    );
    let mut gauges = monitor_projection::gauges(Some(snapshot), &readings, bits, thresholds);
    monitor_projection::mark_sensor_gaps(&mut gauges, Some(snapshot), gap);
    let text = |gauge: &Gauge, part: usize| {
        gauge
            .parts
            .get(part)
            .map_or_else(missing, |part| part.text.clone())
    };
    let quiet = |gauge: &Gauge| gauge.parts.first().is_some_and(|part| part.quiet);
    let stat = |name, value| Stat {
        name,
        value,
        quiet: false,
    };
    // A gauge's value, or why it has none.
    let shown = |name, gauge: &Gauge| Stat {
        name,
        value: text(gauge, 0),
        quiet: quiet(gauge),
    };
    let sensors = match device {
        Device::Cpu => gap.filter(|_| quiet(&gauges[1])),
        _ => None,
    };
    let hardware = &snapshot.hardware;
    let system = &snapshot.system;
    let page = |id: Option<String>| id.unwrap_or_else(|| "cpu".into());
    let (subtitle, stats, page) = match device {
        Device::Cpu => (
            hardware.cpu.name.trim().to_owned(),
            vec![
                shown("temperature", &gauges[1]),
                stat("clock", text(&gauges[2], 0)),
                shown("power", &gauges[3]),
            ],
            page(None),
        ),
        Device::Memory => (
            if system.mem_total > 0 {
                gigabytes(system.mem_total)
            } else {
                String::new()
            },
            vec![
                stat("used", text(&gauges[1], 0)),
                stat(
                    "available",
                    if system.mem_total > 0 {
                        gigabytes(system.mem_available)
                    } else {
                        missing()
                    },
                ),
                stat(
                    "committed",
                    if system.commit_limit > 0 {
                        gigabytes(system.commit_used)
                    } else {
                        missing()
                    },
                ),
            ],
            "memory".into(),
        ),
        Device::Npu => {
            let n = monitor_projection::selected_npu(snapshot, reading.device.as_deref());
            (
                n.map(|n| n.name.clone()).unwrap_or_default(),
                Vec::new(),
                page(n.map(|n| format!("npu:{}", n.id))),
            )
        }
        Device::Gpu => {
            let gpus = monitor_projection::devices(Some(snapshot), "gpu");
            let key = reading
                .device
                .clone()
                .or_else(|| monitor_projection::main_gpu_key(Some(snapshot), &gpus));
            let gpu = gpus
                .iter()
                .find(|gpu| Some(&gpu.key) == key.as_ref())
                .and_then(|gpu| gpu.gpu());
            let memory =
                gpu.filter(|gpu| gpu.info.dedicated_total > 0)
                    .map_or_else(missing, |gpu| {
                        format!(
                            "{} / {}",
                            units.gigabytes(gpu.dedicated_used as f64),
                            gigabytes(gpu.info.dedicated_total)
                        )
                    });
            (
                gpu.map(|gpu| gpu.info.name.trim().to_owned())
                    .unwrap_or_default(),
                vec![
                    shown("temperature", &gauges[1]),
                    stat("memory", memory),
                    stat("power", text(&gauges[2], 0)),
                ],
                page(gpu.map(|gpu| format!("gpu:{}", gpu.info.id))),
            )
        }
        Device::Disk => {
            let disks = monitor_projection::devices(Some(snapshot), "disk");
            let (subtitle, shown) = match &reading.device {
                Some(key) => {
                    let disk = disks.iter().find(|disk| &disk.key == key);
                    (
                        disk.map(|disk| joined(&disk.title, &disk.detail))
                            .unwrap_or_default(),
                        disk.and_then(|disk| disk.disk()),
                    )
                }
                // The busiest disk, whose active time shows.
                None => {
                    let busiest = disks
                        .iter()
                        .filter_map(|disk| Some((disk, disk.disk()?)))
                        .max_by(|(_, a), (_, b)| {
                            a.active.unwrap_or(0.).total_cmp(&b.active.unwrap_or(0.))
                        });
                    (
                        busiest
                            .map(|(disk, sample)| {
                                argus_core::tr!(
                                    "components.taskbar.detail.busiestDisk",
                                    disk = joined(&disk.title, sample.info.model.trim())
                                )
                            })
                            .unwrap_or_default(),
                        busiest.map(|(_, sample)| sample),
                    )
                }
            };
            (
                subtitle,
                vec![
                    stat("read", text(&gauges[1], 0)),
                    stat("write", text(&gauges[1], 1)),
                    stat("temperature", text(&gauges[2], 0)),
                ],
                page(shown.map(|sample| format!("disk:{}", sample.info.index))),
            )
        }
        Device::Network => {
            let nics = monitor_projection::devices(Some(snapshot), "network");
            let own = reading
                .device
                .as_ref()
                .and_then(|key| nics.iter().find(|nic| &nic.key == key));
            if reading.device.is_some() && own.is_none() {
                // An adapter of its own, unplugged: its saved name, and
                // nothing of another adapter's.
                return Summary {
                    subtitle: format!(
                        "{} · {}",
                        gauges[0].name,
                        argus_core::i18n::text("components.metrics.absent")
                    ),
                    stats: ["connection", "kind", "link"]
                        .map(|name| stat(name, missing()))
                        .to_vec(),
                    main: gauges.swap_remove(0),
                    page: String::new(),
                    sensors: None,
                };
            }
            // Of all connections, the busiest tells its kind and speed.
            let nic = own.or_else(|| {
                nics.iter().max_by_key(|nic| {
                    nic.nic()
                        .map_or(0, |sample| sample.rx.saturating_add(sample.tx))
                })
            });
            let sample = nic.and_then(|nic| nic.nic());
            (
                match own {
                    Some(nic) => nic.detail.clone(),
                    None => argus_core::i18n::text("components.metrics.all.network"),
                },
                vec![
                    stat(
                        "connection",
                        nic.map_or_else(missing, |nic| nic.title.clone()),
                    ),
                    stat(
                        "kind",
                        sample.map_or_else(missing, |sample| {
                            let kind = match sample.info.kind {
                                kind @ ("ethernet" | "wifi" | "virtual") => kind,
                                _ => "other",
                            };
                            argus_core::i18n::text(&format!("performance.network.kind.{kind}"))
                        }),
                    ),
                    stat(
                        "link",
                        sample
                            .filter(|sample| sample.info.link_speed > 0)
                            .map_or_else(missing, |sample| {
                                units::link_speed(sample.info.link_speed as f64)
                            }),
                    ),
                ],
                page(sample.map(|sample| format!("nic:{}", sample.info.id))),
            )
        }
    };
    Summary {
        subtitle,
        main: gauges.swap_remove(0),
        stats,
        page,
        sensors,
    }
}

/// A figure as written, split into its number and its unit, which shows
/// smaller: "74%" into "74" and "%", "1.2 MB/s" into "1.2" and "MB/s". Text
/// that does not start with a digit (a connection's name, an unknown value)
/// stays whole.
pub fn figure_parts(text: &str) -> (&str, &str) {
    if !text.starts_with(|c: char| c.is_ascii_digit()) {
        return (text, "");
    }
    // Digits are one byte each: the number ends right after the last.
    let end = text
        .rfind(|c: char| c.is_ascii_digit())
        .map_or(0, |at| at + 1);
    (&text[..end], text[end..].trim())
}

/// A device's name and what tells it apart, as one: "C: · Contoso SSD".
fn joined(name: &str, detail: &str) -> String {
    match (name.is_empty(), detail.is_empty()) {
        (_, true) => name.to_owned(),
        (true, false) => detail.to_owned(),
        (false, false) => format!("{name} · {detail}"),
    }
}

#[cfg(test)]
mod tests {
    use super::{Busiest, Device, Rest, busiest, busiest_of, figure_parts, summary};
    use crate::monitor_projection;
    use argus_core::monitors::{Metric, Reading, Thresholds};
    use argus_core::{ProcessRow, Snapshot};
    use serde_json::{Value, json};

    #[test]
    fn figures_part_from_their_units() {
        assert_eq!(figure_parts("74%"), ("74", "%"));
        assert_eq!(figure_parts("1,2 MB/s"), ("1,2", "MB/s"));
        assert_eq!(figure_parts("3.4 / 8.0 GB"), ("3.4 / 8.0", "GB"));
        assert_eq!(figure_parts("71\u{a0}°C"), ("71", "°C"));
        assert_eq!(figure_parts("0"), ("0", ""));
        // Names and unknown values stay whole.
        assert_eq!(figure_parts("Wi-Fi 6E"), ("Wi-Fi 6E", ""));
        assert_eq!(figure_parts("—"), ("—", ""));
    }

    fn processes(list: &[Value]) -> Vec<ProcessRow> {
        list.iter()
            .map(|value| serde_json::from_value(value.clone()).unwrap())
            .collect()
    }

    fn process(pid: u32, path: &str, extra: Value) -> Value {
        let name = path.rsplit('\\').next().unwrap_or(path);
        let mut value = json!({"pid": pid, "createTime": pid * 10, "name": name, "path": path});
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        value
    }

    #[test]
    fn readings_open_their_devices_card() {
        assert_eq!(Device::of(Metric::CpuClock), Some(Device::Cpu));
        assert_eq!(Device::of(Metric::MemoryUsed), Some(Device::Memory));
        assert_eq!(Device::of(Metric::GpuFan), Some(Device::Gpu));
        assert_eq!(Device::of(Metric::DiskTemperature), Some(Device::Disk));
        assert_eq!(Device::of(Metric::Network), Some(Device::Network));
        assert_eq!(Device::of(Metric::Battery), None);
        assert_eq!(Device::of(Metric::Uptime), None);
        assert_eq!(Device::of_reading("cpuTemperature"), Some(Device::Cpu));
        assert_eq!(Device::of_reading("diskActive@disk:a"), Some(Device::Disk));
        assert_eq!(Device::of_reading("uptime"), None);
        assert_eq!(Device::of_reading("unknown"), None);
        assert_eq!(Device::Disk.main(), Metric::DiskActive);
        assert!(Device::Network.pair() && !Device::Gpu.pair());
    }

    #[test]
    fn an_applications_processes_count_together() {
        let list = processes(&[
            process(0, "", json!({"name": "Idle", "cpu": 90.})),
            process(
                1,
                r"C:\Apps\chrome.exe",
                json!({"cpu": 3., "description": "Browser"}),
            ),
            // The browser's children.
            process(2, r"C:\Apps\chrome.exe", json!({"cpu": 6., "ppid": 1})),
            process(3, r"C:\Apps\chrome.exe", json!({"cpu": 0., "ppid": 1})),
            process(4, r"C:\Tools\rustc.exe", json!({"cpu": 25.5})),
            process(5, r"C:\Apps\code.exe", json!({"cpu": 4.})),
            process(6, r"C:\Apps\teams.exe", json!({"cpu": 1.})),
            process(7, r"C:\Apps\idle.exe", json!({"cpu": 0.})),
        ]);
        let top = busiest(&list, Device::Cpu, 2);
        // The idle processor's process is not among them.
        let names = top
            .apps
            .iter()
            .map(|app| app.name.as_str())
            .collect::<Vec<_>>();
        // Named as its row on the processes page: by its first process.
        assert_eq!(names, ["rustc.exe", "Browser"]);
        let chrome = &top.apps[1];
        assert_eq!((chrome.count, chrome.figures), (3, [9., 0.]));
        // Ending it ends all three.
        assert_eq!(chrome.key, crate::model::app_key(&list, &list[3]));
        assert!(chrome.ready);
        // Acting on its busiest process.
        assert_eq!(chrome.pid, 2);
        assert!((chrome.share - 9. / 25.5).abs() < 1e-9);
        assert_eq!(top.apps[0].share, 1.);
        // The other two processes using the processors: code and teams.
        assert_eq!(
            top.rest,
            Some(Rest {
                count: 2,
                figures: [5., 0.]
            })
        );
        // Nothing past the busiest shown: no rest.
        assert_eq!(busiest(&list, Device::Cpu, 5).rest, None);
        // A process whose start is not known yet cannot be told from a
        // later one with its PID: its application is not to be ended.
        let early = processes(&[process(
            9,
            r"C:\Apps\new.exe",
            json!({"cpu": 1., "createTime": -1}),
        )]);
        assert!(!busiest(&early, Device::Cpu, 5).apps[0].ready);
    }

    #[test]
    fn a_packaged_app_goes_by_the_app_not_its_busier_service() {
        let package = json!({"package": "Contoso.Notes_1.0.0.0_x64__8wekyb3d8bbwe"});
        let app = json!({
            "package": "Contoso.Notes_1.0.0.0_x64__8wekyb3d8bbwe",
            "appId": "Contoso.Notes_8wekyb3d8bbwe!App",
        });
        let with = |mut value: Value, extra: &Value| {
            value
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            value
        };
        let list = processes(&[
            // Started before the app, and the busier.
            with(
                process(1, r"C:\Apps\service.exe", json!({"cpu": 5., "icon": 7})),
                &package,
            ),
            with(
                process(
                    2,
                    r"C:\Apps\notes.exe",
                    json!({"cpu": 1., "description": "Notes", "listedApp": true, "icon": 3}),
                ),
                &app,
            ),
        ]);
        let notes = &busiest(&list, Device::Cpu, 1).apps[0];
        assert_eq!((notes.name.as_str(), notes.count), ("Notes", 2));
        assert_eq!(notes.icon, Some(3));
        assert_eq!(notes.pid, 1);
        let mut gpu = list.clone();
        gpu[0].gpu = 30.;
        gpu[1].gpu = 2.;
        let notes = &busiest(&gpu, Device::Gpu, 1).apps[0];
        assert_eq!((notes.name.as_str(), notes.icon), ("Notes", Some(3)));
    }

    #[test]
    fn pairs_add_both_figures() {
        let list = processes(&[
            process(
                1,
                r"C:\Apps\a.exe",
                json!({"netReceived": 100, "netSent": 900}),
            ),
            process(
                2,
                r"C:\Apps\b.exe",
                json!({"netReceived": 800, "netSent": 0}),
            ),
        ]);
        let network = busiest(&list, Device::Network, 5);
        assert_eq!(network.apps[0].figures, [100., 900.]);
        assert_eq!(network.apps[1].figures, [800., 0.]);
    }

    #[test]
    fn disks_without_counters_are_unknown() {
        let list = processes(&[process(1, r"C:\Apps\a.exe", json!({"ioRead": 5000}))]);
        assert_eq!(
            busiest(&list, Device::Disk, 5),
            Busiest {
                unknown: true,
                ..Busiest::default()
            }
        );
        let list = processes(&[
            process(1, r"C:\Apps\a.exe", json!({"diskRead": 5000})),
            process(2, r"C:\Apps\b.exe", json!({"diskRead": 0, "diskWrite": 0})),
        ]);
        let disk = busiest(&list, Device::Disk, 5);
        assert!(!disk.unknown);
        assert_eq!(disk.apps.len(), 1);
        assert_eq!(disk.apps[0].figures, [5000., 0.]);
        // No process at all: idle, not unknown.
        assert_eq!(busiest(&[], Device::Disk, 5), Busiest::default());
    }

    #[test]
    fn idle_disk_readings_keep_unknown_counters_and_idle_parents_distinct() {
        let mut list = processes(&[
            process(0, "", json!({"diskRead": 90})),
            process(1, r"C:\Apps\app.exe", json!({"description": "Browser"})),
            process(2, r"C:\Apps\app.exe", json!({"ppid": 1})),
        ]);
        assert_eq!(busiest(&list[..1], Device::Disk, 5), Busiest::default());
        assert!(busiest(&list, Device::Disk, 5).unknown);
        list[2].disk_write = Some(0);
        assert_eq!(busiest(&list, Device::Disk, 5), Busiest::default());
        list[2].disk_write = Some(42);
        let busy = busiest(&list, Device::Disk, 5);
        assert_eq!(busy.apps.len(), 1);
        let app = &busy.apps[0];
        assert_eq!(app.name, "Browser");
        assert_eq!((app.count, app.pid, app.figures), (2, 2, [0., 42.]));
    }

    #[test]
    fn network_cards_tell_missing_counters_from_idle_traffic() {
        let mut snapshot = Snapshot {
            processes: processes(&[process(1, r"C:\Apps\browser.exe", json!({}))]),
            ..Snapshot::default()
        };
        let reading = Reading::from(Metric::Network);
        let rank = |snapshot: &Snapshot| busiest_of(snapshot, &reading, Device::Network, 5);
        assert!(rank(&snapshot).unknown);
        snapshot.processes[0].net_received = 9000;
        assert!(rank(&snapshot).apps.is_empty());
        snapshot.process_network = true;
        assert_eq!(rank(&snapshot).apps[0].figures, [9000., 0.]);
        snapshot.processes[0].net_received = 0;
        assert_eq!(rank(&snapshot), Busiest::default());
        snapshot.processes.clear();
        assert_eq!(rank(&snapshot), Busiest::default());
    }

    #[test]
    fn the_gpu_memory_card_ranks_by_dedicated_memory() {
        const MIB: u64 = 1 << 20;
        let snapshot = Snapshot {
            processes: processes(&[
                // Busy engines, little memory.
                process(
                    1,
                    r"C:\Apps\game.exe",
                    json!({"gpu": 90., "gpuDedicated": 100 * MIB}),
                ),
                process(
                    2,
                    r"C:\Apps\model.exe",
                    json!({"gpu": 0., "gpuDedicated": 600 * MIB}),
                ),
                process(3, r"C:\Apps\worker.exe", json!({"gpuDedicated": 400 * MIB})),
                process(4, r"C:\Apps\idle.exe", json!({})),
            ]),
            ..Snapshot::default()
        };
        let ranked = busiest_of(&snapshot, &Reading::from(Metric::GpuMemory), Device::Gpu, 1);
        assert!(ranked.memory);
        assert_eq!((ranked.apps[0].pid, ranked.apps[0].count), (2, 1));
        assert_eq!(ranked.apps[0].figures, [(600 * MIB) as f64, 0.]);
        assert_eq!(ranked.apps[0].engine, None);
        let rest = ranked.rest.unwrap();
        assert_eq!((rest.count, rest.figures[0]), (2, (500 * MIB) as f64));
        // The utilization reading of the same GPU keeps its engines' order.
        assert!(!busiest_of(&snapshot, &Reading::from(Metric::Gpu), Device::Gpu, 1).memory);
    }

    #[test]
    fn an_applications_gpu_share_is_its_busiest_engine() {
        let row = |pid: u32, path: &str, node: &str, engine: &str, util: f64| {
            process(
                pid,
                path,
                json!({"gpu": util, "gpuEngine": engine,
                       "gpuEngines": [{"id": node, "name": engine, "util": util}]}),
            )
        };
        let mut list = processes(&[
            row(1, r"C:\Apps\a.exe", "1:0:0", "GPU 0 - Video Decode", 70.),
            row(2, r"C:\Apps\a.exe", "1:0:1", "GPU 0 - 3D", 50.),
            row(3, r"C:\Apps\b.exe", "1:0:2", "GPU 0 - Copy", 80.),
        ]);
        // Two engines at 70 and 50 are no 120: b's single 80 comes first.
        let ranked = busiest(&list, Device::Gpu, 5);
        assert_eq!(ranked.apps[0].pid, 3);
        assert_eq!(ranked.apps[1].figures, [70., 0.]);
        assert_eq!(ranked.apps[1].engine.as_deref(), Some("Video Decode"));
        assert_eq!(ranked.apps[1].share, 70. / 80.);
        let rest = busiest(&list, Device::Gpu, 0).rest.unwrap();
        assert_eq!((rest.count, rest.figures), (3, [80., 0.]));
        // Older readings name only the busiest engine.
        for p in &mut list {
            p.gpu_engines.clear();
        }
        let ranked = busiest(&list, Device::Gpu, 5);
        assert_eq!(ranked.apps[1].figures, [70., 0.]);
        assert_eq!(ranked.apps[1].engine.as_deref(), Some("Video Decode"));
    }

    #[test]
    fn a_gpus_card_ranks_only_its_own_engines() {
        let mut snapshot = Snapshot::default();
        snapshot.hardware.gpus = serde_json::from_value(json!([
            {"info": {"id": "1", "name": "Contoso Graphics A"}},
            {"info": {"id": "2", "name": "Contoso Graphics B"}}
        ]))
        .unwrap();
        snapshot.processes = processes(&[
            process(
                1,
                r"C:\Apps\both.exe",
                json!({"gpu": 90, "gpuEngine": "GPU 1 - 3D", "gpuEngines": [
                    {"id": "1:0:1", "name": "GPU 0 - Copy", "util": 20},
                    {"id": "2:0:0", "name": "GPU 1 - 3D", "util": 90}]}),
            ),
            process(
                2,
                r"C:\Apps\other.exe",
                json!({"gpu": 80, "gpuEngine": "GPU 1 - 3D", "gpuEngines": [
                    {"id": "2:0:0", "name": "GPU 1 - 3D", "util": 80}]}),
            ),
        ]);
        let first = Reading::of(
            Metric::Gpu,
            Some(monitor_projection::gpu_key(&snapshot.hardware.gpus[0].info)),
        );
        let ranked = busiest_of(&snapshot, &first, Device::Gpu, 5);
        assert_eq!(ranked.apps.len(), 1);
        assert_eq!((ranked.apps[0].pid, ranked.apps[0].figures), (1, [20., 0.]));
        assert_eq!(ranked.apps[0].engine.as_deref(), Some("Copy"));
        // Without a device: the main GPU's, here the first (equal memory).
        let main = Reading::from(Metric::Gpu);
        assert_eq!(busiest_of(&snapshot, &main, Device::Gpu, 5), ranked);
        // Older readings: by the adapter's place in the same sample.
        for p in &mut snapshot.processes {
            p.gpu_engines.clear();
        }
        snapshot.processes[0].gpu_engine = Some("GPU 0 - 3D".into());
        let older = busiest_of(&snapshot, &first, Device::Gpu, 5);
        assert_eq!(older.apps.len(), 1);
        assert_eq!((older.apps[0].pid, older.apps[0].figures), (1, [90., 0.]));
        // Removed: nothing uses it.
        snapshot.hardware.gpus.remove(0);
        assert_eq!(
            busiest_of(&snapshot, &first, Device::Gpu, 5),
            Busiest::default()
        );
    }

    #[test]
    fn an_unplugged_adapters_card_never_tells_of_another() {
        let mut snapshot = Snapshot::default();
        snapshot.hardware.nics = serde_json::from_value(json!([
            {"info": {"id": "example-adapter", "name": "Contoso Wi-Fi", "kind": "wifi",
                      "linkSpeed": 1000000000}, "rx": 1200}
        ]))
        .unwrap();
        let own = Reading::of(Metric::Network, Some("nic:Contoso USB|Ethernet".into()));
        let all = Reading::from(Metric::Network);
        let card = |snapshot: &Snapshot, reading: &Reading| {
            summary(
                snapshot,
                reading,
                Device::Network,
                false,
                &Thresholds::default(),
                None,
            )
        };
        let unplugged = card(&snapshot, &own);
        assert!(unplugged.page.is_empty());
        assert!(unplugged.subtitle.contains("Ethernet"));
        assert!(unplugged.main.parts.iter().all(|part| part.value.is_none()));
        // The same figures as with no adapter at all.
        assert_eq!(unplugged.stats, card(&Snapshot::default(), &own).stats);
        assert_eq!(card(&snapshot, &all).page, "nic:example-adapter");
        snapshot.hardware.nics.push(
            serde_json::from_value(json!({
                "info": {"id": "usb", "name": "Ethernet", "description": "Contoso USB"}
            }))
            .unwrap(),
        );
        assert_eq!(card(&snapshot, &own).page, "nic:usb");
    }
}
