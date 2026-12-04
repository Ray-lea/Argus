//! What the card of a taskbar monitor's reading shows while the pointer
//! rests on the reading: its device's main value with three more figures
//! (`summary`), and the applications that use the device the most
//! (`busiest`), the processes of each together as the processes page groups
//! them (`model::application_key`), the other processes summed up below.

use std::collections::HashMap;
use std::sync::Arc;

use argus_core::monitors::{Metric, Reading, Thresholds};
use argus_core::{ProcessBirthMs, ProcessRow, Snapshot};

use crate::model;
use crate::monitor_projection::{self, Gauge};
use crate::units::{self, ByteUnit, ByteUnitExt, GIGA};

/// The device a card tells about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Memory,
    Gpu,
    Disk,
    Network,
}

impl Device {
    /// The card a reading opens: its device's. A battery's charge and the
    /// time since Windows started have none.
    pub fn of(metric: Metric) -> Option<Self> {
        Some(match metric {
            Metric::Cpu | Metric::CpuTemperature | Metric::CpuClock | Metric::CpuPower => Self::Cpu,
            Metric::Memory | Metric::MemoryUsed => Self::Memory,
            Metric::Gpu
            | Metric::GpuTemperature
            | Metric::GpuMemory
            | Metric::GpuClock
            | Metric::GpuPower
            | Metric::GpuFan => Self::Gpu,
            Metric::Disk | Metric::DiskActive | Metric::DiskTemperature => Self::Disk,
            Metric::Network => Self::Network,
            Metric::Battery | Metric::Uptime => return None,
        })
    }

    /// Its name's key under `common.resource`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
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
            Self::Disk => Metric::DiskActive,
            Self::Network => Metric::Network,
        }
    }

    /// What `p` takes of it: a share of the processors or of its GPU's
    /// busiest engine, bytes of memory, bytes a second; none where the
    /// process cannot tell (a disk's, without the counters for it).
    fn figures(self, p: &ProcessRow) -> Option<[f64; 2]> {
        match self {
            Self::Cpu => Some([f64::from(p.cpu), 0.]),
            Self::Memory => Some([p.private_ws as f64, 0.]),
            Self::Gpu => Some([f64::from(p.gpu), 0.]),
            Self::Disk => match (p.disk_read, p.disk_write) {
                (None, None) => None,
                (read, write) => Some([read.unwrap_or(0) as f64, write.unwrap_or(0) as f64]),
            },
            Self::Network => Some([p.net_received as f64, p.net_sent as f64]),
        }
    }

    /// The most its applications' figures may add up to: a whole
    /// processor, or a whole engine; none for amounts and rates.
    fn most(self) -> Option<f64> {
        matches!(self, Self::Cpu | Self::Gpu).then_some(100.)
    }
}

/// An application among those using the device the most: its processes
/// together.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    /// Its processes' key (`model::application_key`): those that ending it
    /// ends.
    pub key: String,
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
    /// Its busiest process, whose icon it shows and which its actions
    /// take.
    pub pid: u32,
    pub create_time: ProcessBirthMs,
    pub icon: Option<u32>,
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
}

/// The `count` applications among `processes` using `device` the most,
/// busiest first, and how many other processes use it and how much. The
/// idle processor's process counts for none.
pub fn busiest(processes: &[ProcessRow], device: Device, count: usize) -> Busiest {
    struct Group<'a> {
        figures: [f64; 2],
        processes: usize,
        /// Its processes with a figure above nothing.
        using: usize,
        ready: bool,
        top: &'a ProcessRow,
        top_total: f64,
    }
    let mut known = false;
    let mut groups: HashMap<String, Group> = HashMap::new();
    for p in processes.iter().filter(|p| p.pid > 0) {
        let figures = device.figures(p);
        known |= figures.is_some();
        let figures = figures.unwrap_or_default();
        let total = figures[0] + figures[1];
        let group = groups
            .entry(model::application_key(p))
            .or_insert_with(|| Group {
                figures: [0.; 2],
                processes: 0,
                using: 0,
                ready: true,
                top: p,
                top_total: f64::NEG_INFINITY,
            });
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
    if !known {
        return Busiest {
            unknown: true,
            ..Busiest::default()
        };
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
            let figures = match device.most() {
                Some(most) => [group.figures[0].min(most), group.figures[1]],
                None => group.figures,
            };
            App {
                key: key.clone(),
                name: model::title(p),
                count: group.processes,
                ready: group.ready,
                engine: (device == Device::Gpu)
                    .then_some(p.gpu_engine.as_deref())
                    .flatten()
                    .map(|engine| {
                        engine
                            .split_once(" - ")
                            .map_or(engine, |(_, name)| name)
                            .to_owned()
                    }),
                figures,
                share: if first > 0. {
                    (total(group) / first).min(1.)
                } else {
                    0.
                },
                pid: p.pid,
                create_time: p.create_time,
                icon: p.icon,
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
        .map(|rest| match device.most() {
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
    }
}

/// A figure below the main one: its name's key under
/// `components.taskbar.detail.stat`, and its value as written.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub name: &'static str,
    pub value: String,
}

/// What a card shows of its device: what tells the device apart (its
/// model, its size, its adapter), its main reading, and three more figures.
#[derive(Clone, Debug)]
pub struct Summary {
    pub subtitle: String,
    pub main: Gauge,
    pub stats: Vec<Stat>,
    /// The device on the performance page that the card opens: "cpu",
    /// "memory", "gpu:…", "disk:…" or "nic:…"; the processor's for one no
    /// longer there.
    pub page: String,
}

/// What `reading`'s card shows of `device` in `snapshot`: rates in bits
/// when `bits`, levels by `thresholds`. A disk's or a connection's reading
/// without a device of its own tells of the busiest.
pub fn summary(
    snapshot: &Snapshot,
    reading: &Reading,
    device: Device,
    bits: bool,
    thresholds: &Thresholds,
) -> Summary {
    let at = |metric: Metric| Reading {
        metric,
        device: reading.device.clone(),
    };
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
            Device::Network => &[],
        }
        .iter()
        .map(|metric| at(*metric)),
    );
    let mut gauges = monitor_projection::gauges(Some(snapshot), &readings, bits, thresholds);
    let text = |gauge: &Gauge, part: usize| {
        gauge
            .parts
            .get(part)
            .map_or_else(missing, |part| part.text.clone())
    };
    let stat = |name, value| Stat { name, value };
    let hardware = &snapshot.hardware;
    let system = &snapshot.system;
    let page = |id: Option<String>| id.unwrap_or_else(|| "cpu".into());
    let (subtitle, stats, page) = match device {
        Device::Cpu => (
            hardware.cpu.name.trim().to_owned(),
            vec![
                stat("temperature", text(&gauges[1], 0)),
                stat("clock", text(&gauges[2], 0)),
                stat("power", text(&gauges[3], 0)),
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
                    stat("temperature", text(&gauges[1], 0)),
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
    use super::{Busiest, Device, Rest, busiest, figure_parts};
    use argus_core::ProcessRow;
    use argus_core::monitors::Metric;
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
            process(2, r"C:\Apps\chrome.exe", json!({"cpu": 6.})),
            process(3, r"C:\Apps\chrome.exe", json!({"cpu": 0.})),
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
        assert_eq!(names, ["rustc.exe", "chrome.exe"]);
        let chrome = &top.apps[1];
        assert_eq!((chrome.count, chrome.figures), (3, [9., 0.]));
        // Ending it ends all three.
        assert_eq!(chrome.key, crate::model::application_key(&list[3]));
        assert!(chrome.ready);
        // Acting on its busiest process, by which it is named.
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
    fn pairs_add_both_figures_and_gpus_name_their_engine() {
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
            process(
                3,
                r"C:\Apps\c.exe",
                json!({"gpu": 70., "gpuEngine": "GPU 0 - Video Decode"}),
            ),
            process(
                4,
                r"C:\Apps\c.exe",
                json!({"gpu": 50., "gpuEngine": "GPU 0 - 3D"}),
            ),
        ]);
        let network = busiest(&list, Device::Network, 5);
        assert_eq!(network.apps[0].figures, [100., 900.]);
        assert_eq!(network.apps[1].figures, [800., 0.]);
        let gpu = busiest(&list, Device::Gpu, 5);
        assert_eq!(gpu.apps.len(), 1);
        // A whole engine at most; the busiest process's engine.
        assert_eq!(gpu.apps[0].figures, [100., 0.]);
        assert_eq!(gpu.apps[0].engine.as_deref(), Some("Video Decode"));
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
    }
}
