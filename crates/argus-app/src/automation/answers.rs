//! The answers to queries, from what the instance has measured already.
//!
//! Left out whatever the query: command lines and environments, account and
//! domain names, network connections and their addresses, adapters' MAC and
//! IP addresses, serial numbers, a service's command line and a startup
//! item's arguments. Paths write the user's folders as variables
//! (`format::path`). Disk details (SMART) and file handle scans are no
//! queries at all: the first sends commands to storage drivers, some of
//! which (Intel RST) have hung or crashed on them, and the second reads
//! which files every process holds.
//!
//! Quantities carry their unit in their name (`memoryMiB`, `readKiBps`);
//! what is not known is null, never 0.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use argus_core::Snapshot;
use argus_core::apps::InstalledApp;
use argus_core::cleanup::CleanupCategory;
use argus_core::device_drivers::DriverPackage;
use argus_core::devices::{DeviceDetails, DeviceState, DeviceTree};
use argus_core::firewall_center::FirewallProduct;
use argus_core::history::{self, HistoryEvent, ResourceKind};
use argus_core::network_analysis::WiresharkInstall;
use argus_core::process::ProcessRow;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use serde_json::{Map, Value, json};

use crate::tasks_timeline::{TaskResourceSample, TaskSeriesView};

use super::format::{iso, kibps, mib, path, round1};
use super::protocol::{HistorySort, ProcessSort, Query, Refusal, SeriesMetrics};

/// What answers are made of. The host gives the instance's own state.
pub trait Sources {
    /// The latest sample.
    fn snapshot(&self) -> Option<Arc<Snapshot>>;
    /// Runs `read` with the history folder, under the lock that keeps it
    /// from moving meanwhile.
    fn history(&self, read: &mut dyn FnMut(&Path));
    /// Whether history is being recorded now.
    fn recording(&self) -> bool;
    fn services(&self) -> Result<Vec<ServiceInfo>, String>;
    fn startup(&self) -> Vec<StartupItem>;
    /// Task records are optional for non-window hosts and test sources.
    fn tasks(&self) -> Option<crate::tasks_timeline::TaskOverview> {
        None
    }
    fn task_series(&self, _from: i64, _to: i64) -> Option<TaskSeriesView> {
        None
    }
    fn devices(&self, _include_hidden: bool) -> Option<DeviceTree> {
        None
    }
    fn device_details(&self, _id: &str) -> Option<DeviceDetails> {
        None
    }
    fn installed_apps(&self) -> Option<Vec<InstalledApp>> {
        None
    }
    fn cleanup_categories(&self) -> Option<Vec<CleanupCategory>> {
        None
    }
    fn driver_packages(&self) -> Option<Vec<DriverPackage>> {
        None
    }
    fn firewall_products(&self) -> Option<Vec<FirewallProduct>> {
        None
    }
    fn wireshark(&self) -> Option<WiresharkInstall> {
        None
    }
    /// Unix milliseconds.
    fn now(&self) -> i64;
    /// Seconds east of UTC in local time at that moment.
    fn offset_at(&self, ms: i64) -> i32;
    /// Folders written as their variables in paths, longest first.
    fn folders(&self) -> &[(String, &'static str)];
}

pub type Refused = (Refusal, String);

/// The programs that start a bridge for another without being the client.
const LAUNCHERS: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "conhost.exe",
    "bash.exe",
    "sh.exe",
];

/// The AI client that started the bridge `bridge`, as the settings page names
/// it: its parent, past shells that only launched it, by its description or
/// else its name. None while the bridge is not in the sample yet.
pub fn client_of(snapshot: &Snapshot, bridge: u32) -> Option<String> {
    let find = |pid: u32| snapshot.processes.iter().find(|p| p.pid == pid);
    let mut child = find(bridge)?;
    for _ in 0..4 {
        // A parent started after its child is another process with a reused ID.
        let parent = find(child.ppid)
            .filter(|p| p.pid != child.pid && p.create_time.0 <= child.create_time.0)?;
        if !LAUNCHERS
            .iter()
            .any(|l| l.eq_ignore_ascii_case(&parent.name))
        {
            return parent
                .description
                .as_deref()
                .and_then(client_name)
                .or_else(|| client_name(&parent.name));
        }
        child = parent;
    }
    None
}

fn client_name(value: &str) -> Option<String> {
    let clean: String = value.chars().filter(|c| {
        !c.is_control() && !matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let mut name: String = chars.by_ref().take(64).collect();
    if chars.next().is_some() {
        name.pop();
        name.push('…');
    }
    (!name.is_empty()).then_some(name)
}

/// The longest range a history query reads, as the history page allows.
const MAX_RANGE_MS: i64 = 400 * 24 * 3600 * 1000;

pub fn answer(query: &Query, sources: &dyn Sources) -> Result<Value, Refused> {
    match query {
        Query::Overview => overview(sources),
        Query::Processes {
            sort,
            limit,
            name,
            by_name,
        } => processes(sources, *sort, *limit, name.as_deref(), *by_name),
        Query::Process { pid } => process(sources, *pid),
        Query::HistoryMetrics { from, to } => {
            range(*from, *to)?;
            let channels = with_history(sources, |dir| history::channels(dir, *from, *to))?;
            let time = Times(sources);
            Ok(json!({
                "metrics": channels.iter().map(|c| json!({
                    "key": c.key,
                    "label": c.label,
                    "unit": c.unit,
                    "group": c.group,
                    "device": c.device,
                    "first": time.at(c.first),
                    "last": time.at(c.last),
                })).collect::<Vec<_>>(),
            }))
        }
        Query::HistorySeries {
            metrics,
            from,
            to,
            points,
        } => series(sources, metrics, *from, *to, *points),
        Query::HistoryEvents { from, to, limit } => events(sources, *from, *to, *limit),
        Query::HistoryProcesses {
            from,
            to,
            sort,
            limit,
        } => history_processes(sources, *from, *to, *sort, *limit),
        Query::HistoryMoment { at, limit } => moment(sources, *at, *limit),
        Query::Services { state, name, limit } => {
            services(sources, state.as_deref(), name.as_deref(), *limit)
        }
        Query::Startup => Ok(startup(sources)),
        Query::Tasks => {
            let mut overview = sources
                .tasks()
                .ok_or_else(|| unavailable("Task recording is not available."))?;
            // Keep the stdio reply below the host's 1 MiB bound even after
            // long tasks with hundreds of descendants.
            overview.tasks.truncate(30);
            for task in &mut overview.tasks {
                task.processes.truncate(100);
                task.phases.truncate(100);
            }
            serde_json::to_value(overview).map_err(|_| unavailable("Task records cannot be read."))
        }
        Query::Hardware => hardware(sources),
        Query::Devices {
            class,
            state,
            name,
            include_hidden,
            details,
            limit,
        } => devices(
            sources,
            class.as_deref(),
            state.as_deref(),
            name.as_deref(),
            *include_hidden,
            *details,
            *limit,
        ),
        Query::InstalledApps { name, limit } => installed_apps(sources, name.as_deref(), *limit),
        Query::DriverPackages => driver_packages(sources),
        Query::Cleanup => cleanup(sources),
        Query::FirewallProducts => firewall_products(sources),
        Query::TaskSeries {
            task_id,
            from,
            to,
            points,
            include_processes,
        } => task_series(sources, *task_id, *from, *to, *points, *include_processes),
        Query::NetworkTopology => network_topology(sources),
    }
}

fn invalid(message: impl Into<String>) -> Refused {
    (Refusal::Invalid, message.into())
}

fn unavailable(message: impl Into<String>) -> Refused {
    (Refusal::Unavailable, message.into())
}

fn range(from: i64, to: i64) -> Result<(), Refused> {
    if from >= to {
        return Err(invalid("`from` must be before `to`."));
    }
    if to.abs_diff(from) > MAX_RANGE_MS as u64 {
        return Err(invalid("A range is at most 400 days."));
    }
    Ok(())
}

fn with_history<R>(sources: &dyn Sources, read: impl FnOnce(&Path) -> R) -> Result<R, Refused> {
    let mut read = Some(read);
    let mut out = None;
    sources.history(&mut |dir| {
        if let Some(read) = read.take() {
            out = Some(read(dir));
        }
    });
    out.ok_or_else(|| unavailable("History is not available."))
}

fn latest(sources: &dyn Sources) -> Result<Arc<Snapshot>, Refused> {
    sources
        .snapshot()
        .ok_or_else(|| unavailable("Argus has not taken its first sample yet. Try again shortly."))
}

struct Times<'a>(&'a dyn Sources);

impl Times<'_> {
    fn at(&self, ms: i64) -> String {
        iso(ms, self.0.offset_at(ms))
    }
}

fn round_opt(value: Option<f32>) -> Option<f64> {
    value.map(|v| round1(f64::from(v)))
}

fn overview(sources: &dyn Sources) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let now = sources.now();
    let system = &snapshot.system;
    let hardware = &snapshot.hardware;
    let sensors = hardware.cpu_sensors.as_ref();
    let busiest = system
        .cores
        .iter()
        .flatten()
        .copied()
        .reduce(f32::max)
        .map(|v| round1(f64::from(v)));
    let used_percent = round1(system.mem_used as f64 / system.mem_total.max(1) as f64 * 100.);
    let disks: Vec<_> = hardware
        .disks
        .iter()
        .map(|d| {
            json!({
                "index": d.info.index,
                "model": d.info.model,
                "volumes": d.info.volumes,
                "ssd": d.info.ssd,
                "sizeGiB": round1(d.info.size as f64 / (1u64 << 30) as f64),
                "activePercent": round_opt(d.active),
                "readKiBps": d.read.map(|v| kibps(v as f64)),
                "writeKiBps": d.write.map(|v| kibps(v as f64)),
                "responseMs": round_opt(d.response_ms),
                "celsius": round_opt(d.temperature),
            })
        })
        .collect();
    let adapters: Vec<_> = hardware
        .nics
        .iter()
        .map(|n| {
            json!({
                "name": n.info.name,
                "description": n.info.description,
                "kind": n.info.kind,
                "linkMbps": n.info.link_speed / 1_000_000,
                "receiveKiBps": kibps(n.rx as f64),
                "sendKiBps": kibps(n.tx as f64),
            })
        })
        .collect();
    let gpus: Vec<_> = hardware
        .gpus
        .iter()
        .map(|g| {
            json!({
                "name": g.info.name,
                "usagePercent": round1(f64::from(g.util)),
                "dedicatedUsedMiB": mib(g.dedicated_used),
                "dedicatedTotalMiB": mib(g.info.dedicated_total),
                "sharedUsedMiB": mib(g.shared_used),
                "celsius": round_opt(g.temperature),
                "hotspotCelsius": round_opt(g.details.as_deref().and_then(|d| d.hotspot_c)),
                "memoryCelsius": round_opt(g.details.as_deref().and_then(|d| d.memory_c)),
                "watts": round_opt(g.board_power.or(g.power)),
            })
        })
        .collect();
    let batteries: Vec<_> = hardware
        .batteries
        .iter()
        .map(|b| {
            json!({
                "percent": round1(f64::from(b.percent)),
                "state": b.state,
                "pluggedIn": b.plugged_in,
            })
        })
        .collect();
    let leaks: Vec<_> = snapshot
        .leaks
        .iter()
        .map(|l| {
            json!({
                "pid": l.pid,
                "name": l.name,
                "kind": l.kind,
                "count": l.count,
                "growth": l.growth,
                "since": time.at(l.since),
            })
        })
        .collect();
    let recording = sources.recording();
    let recorded = with_history(sources, history::range).ok().flatten();
    Ok(json!({
        "now": time.at(now),
        "sampledAt": time.at(snapshot.timestamp),
        "sampleAgeSeconds": round1((now - snapshot.timestamp).max(0) as f64 / 1000.),
        "uptimeHours": round1(system.uptime_ms as f64 / 3_600_000.),
        "cpu": {
            "name": hardware.cpu.name,
            "cores": hardware.cpu.cores,
            "logicalProcessors": system.logical_cpus,
            "usagePercent": round1(f64::from(system.cpu)),
            "kernelPercent": round1(f64::from(system.cpu_kernel)),
            "busiestLogicalProcessorPercent": busiest,
            "clockMHz": hardware.cpu_mhz,
            "packageCelsius": round_opt(sensors.and_then(|s| s.package_celsius)),
            "packageWatts": round_opt(hardware.power.package.or(sensors.and_then(|s| s.package_watts))),
            "thermalThrottling": sensors.and_then(|s| s.thermal_throttling),
        },
        "memory": {
            "totalMiB": mib(system.mem_total),
            "usedMiB": mib(system.mem_used),
            "availableMiB": mib(system.mem_available),
            "usedPercent": used_percent,
            "committedMiB": mib(system.commit_used),
            "commitLimitMiB": mib(system.commit_limit),
            "cachedMiB": mib(system.cached),
            "hottestModuleCelsius": round_opt(
                hardware.memory_sensors.as_deref().and_then(|m| m.hottest_celsius()),
            ),
        },
        "disks": disks,
        "networkAdapters": adapters,
        "gpus": gpus,
        "batteries": batteries,
        "processes": {
            "count": system.process_count,
            "threads": system.thread_count,
            "handles": system.handle_count,
        },
        "perProcessNetwork": snapshot.process_network,
        "suspectedLeaks": leaks,
        "history": {
            "recording": recording,
            "from": recorded.map(|(from, _)| time.at(from)),
            "to": recorded.map(|(_, to)| time.at(to)),
        },
    }))
}

/// Disk bytes per second, read and written; the process's I/O where disk
/// traffic is not measured.
fn disk_rates(p: &ProcessRow) -> (Option<u64>, Option<u64>) {
    (p.disk_read, p.disk_write)
}

fn sort_value(p: &ProcessRow, sort: ProcessSort, network: bool) -> f64 {
    match sort {
        ProcessSort::Cpu => f64::from(p.cpu),
        ProcessSort::Memory => p.private_ws as f64,
        ProcessSort::Disk => {
            let (read, write) = disk_rates(p);
            (read.unwrap_or(0) + write.unwrap_or(0)) as f64
        }
        ProcessSort::Network if network => (p.net_received + p.net_sent) as f64,
        ProcessSort::Network => 0.,
        ProcessSort::Gpu => f64::from(p.gpu),
    }
}

fn matches(p: &ProcessRow, name: Option<&str>) -> bool {
    let Some(name) = name.map(str::to_lowercase).filter(|n| !n.is_empty()) else {
        return true;
    };
    p.name.to_lowercase().contains(&name)
        || p.description
            .as_deref()
            .is_some_and(|d| d.to_lowercase().contains(&name))
}

fn process_row(p: &ProcessRow, network: bool, time: &Times<'_>) -> Value {
    let (read, write) = disk_rates(p);
    let mut flags = Vec::new();
    if p.suspended {
        flags.push("suspended");
    }
    if p.efficiency {
        flags.push("efficiencyMode");
    }
    if p.facts.elevated == Some(true) {
        flags.push("elevated");
    }
    let mut row = json!({
        "pid": p.pid,
        "name": p.name,
        "description": p.description,
        "startedAt": (p.create_time.0 > 0).then(|| time.at(p.create_time.0)),
        "cpuPercent": round1(f64::from(p.cpu)),
        "memoryMiB": mib(p.private_ws),
        "diskReadKiBps": read.map(|v| kibps(v as f64)),
        "diskWriteKiBps": write.map(|v| kibps(v as f64)),
        "networkKiBps": network.then(|| kibps((p.net_received + p.net_sent) as f64)),
        "gpuPercent": round1(f64::from(p.gpu)),
        "gpuMemoryMiB": p.gpu_dedicated.map(mib),
    });
    if !flags.is_empty() {
        row["flags"] = json!(flags);
    }
    row
}

fn processes(
    sources: &dyn Sources,
    sort: ProcessSort,
    limit: usize,
    name: Option<&str>,
    by_name: bool,
) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let network = snapshot.process_network;
    let mut rows: Vec<&ProcessRow> = snapshot
        .processes
        .iter()
        .filter(|p| matches(p, name))
        .collect();
    let matched = rows.len();
    let mut out = json!({
        "sampledAt": time.at(snapshot.timestamp),
        "sortedBy": sort,
        "matched": matched,
    });
    if by_name {
        // name (lower case) → (shown name, processes, sums)
        let mut groups: Vec<(String, Vec<&ProcessRow>)> = Vec::new();
        rows.sort_by_key(|p| p.name.to_lowercase());
        for p in rows {
            match groups.last_mut() {
                Some((key, members)) if key.eq_ignore_ascii_case(&p.name) => members.push(p),
                _ => groups.push((p.name.to_string(), vec![p])),
            }
        }
        let total = |members: &[&ProcessRow], f: &dyn Fn(&ProcessRow) -> f64| {
            members.iter().map(|p| f(p)).sum::<f64>()
        };
        groups.sort_by(|a, b| {
            let key = |m: &[&ProcessRow]| total(m, &|p| sort_value(p, sort, network));
            key(&b.1).total_cmp(&key(&a.1))
        });
        let programs: Vec<_> = groups
            .iter()
            .take(limit)
            .map(|(name, members)| {
                let sum_opt = |f: &dyn Fn(&ProcessRow) -> Option<u64>| {
                    let known: Vec<u64> = members.iter().filter_map(|p| f(p)).collect();
                    (!known.is_empty()).then(|| known.iter().sum::<u64>())
                };
                json!({
                    "name": name,
                    "processes": members.len(),
                    "cpuPercent": round1(total(members, &|p| f64::from(p.cpu))),
                    "memoryMiB": mib(members.iter().map(|p| p.private_ws).sum()),
                    "diskReadKiBps": sum_opt(&|p| p.disk_read).map(|v| kibps(v as f64)),
                    "diskWriteKiBps": sum_opt(&|p| p.disk_write).map(|v| kibps(v as f64)),
                    "networkKiBps": network.then(|| kibps(total(members, &|p| (p.net_received + p.net_sent) as f64))),
                    "gpuPercent": round1(total(members, &|p| f64::from(p.gpu))),
                    "gpuMemoryMiB": sum_opt(&|p| p.gpu_dedicated).map(mib),
                })
            })
            .collect();
        out["groups"] = json!(groups.len());
        out["shown"] = json!(programs.len());
        out["programs"] = json!(programs);
    } else {
        rows.sort_by(|a, b| sort_value(b, sort, network).total_cmp(&sort_value(a, sort, network)));
        let shown: Vec<_> = rows
            .iter()
            .take(limit)
            .map(|p| process_row(p, network, &time))
            .collect();
        out["shown"] = json!(shown.len());
        out["processes"] = json!(shown);
    }
    if !network {
        out["note"] = json!(
            "Per-process network traffic is not measured: it needs administrator rights or the Argus privileged service."
        );
    }
    Ok(out)
}

fn process(sources: &dyn Sources, pid: u32) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let folders = sources.folders();
    let Some(p) = snapshot.processes.iter().find(|p| p.pid == pid) else {
        return Err(unavailable(format!(
            "No process {pid} was running at the latest sample."
        )));
    };
    let network = snapshot.process_network;
    let parent = snapshot
        .processes
        .iter()
        .find(|q| q.pid == p.ppid && q.create_time.0 <= p.create_time.0)
        .map(|q| json!({"pid": q.pid, "name": q.name}));
    let children: Vec<&ProcessRow> = snapshot
        .processes
        .iter()
        .filter(|q| q.ppid == p.pid && q.create_time.0 >= p.create_time.0 && q.pid != p.pid)
        .collect();
    let mut child_names: Vec<&str> = children.iter().map(|q| &*q.name).collect();
    child_names.sort_unstable_by_key(|n| n.to_lowercase());
    child_names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    child_names.truncate(10);
    let windows: Vec<&str> = snapshot
        .windows
        .iter()
        .filter(|w| w.pid == p.pid && !w.title.is_empty())
        .map(|w| &*w.title)
        .collect();
    let (read, write) = disk_rates(p);
    let leak = snapshot
        .leaks
        .iter()
        .find(|l| l.pid == p.pid)
        .map(|l| json!({"kind": l.kind, "count": l.count, "growth": l.growth, "since": time.at(l.since)}));
    Ok(json!({
        "sampledAt": time.at(snapshot.timestamp),
        "pid": p.pid,
        "name": p.name,
        "description": p.description,
        "company": p.company,
        "version": p.version,
        "path": p.path.as_deref().map(|v| path(v, folders)),
        "startedAt": (p.create_time.0 > 0).then(|| time.at(p.create_time.0)),
        "parent": parent,
        "children": {"count": children.len(), "names": child_names},
        "session": if p.session_id == 0 { "services" } else { "user" },
        "architecture": p.facts.architecture,
        "elevated": p.facts.elevated,
        "signature": p.signature.as_deref().map(|s| s.state),
        "signer": p.signature.as_deref().filter(|s| s.state.verified()).and_then(|s| s.signer.as_deref()),
        "ownsWindow": p.app_window,
        "windows": windows,
        "windowsComponent": p.windows_process,
        "suspended": p.suspended,
        "efficiencyMode": p.efficiency,
        "basePriority": p.base_priority,
        "cpuPercent": round1(f64::from(p.cpu)),
        "cpuTimeSeconds": round1(p.cpu_time as f64 / 1000.),
        "privateMemoryMiB": mib(p.private_ws),
        "workingSetMiB": mib(p.working_set),
        "commitMiB": mib(p.commit),
        "ioReadKiBps": kibps(p.io_read as f64),
        "ioWriteKiBps": kibps(p.io_write as f64),
        "diskReadKiBps": read.map(|v| kibps(v as f64)),
        "diskWriteKiBps": write.map(|v| kibps(v as f64)),
        "networkReceiveKiBps": network.then(|| kibps(p.net_received as f64)),
        "networkSendKiBps": network.then(|| kibps(p.net_sent as f64)),
        "gpuPercent": round1(f64::from(p.gpu)),
        "gpuEngine": p.gpu_engine,
        "gpuDedicatedMiB": p.gpu_dedicated.map(mib),
        "gpuSharedMiB": p.gpu_shared.map(mib),
        "threads": p.threads,
        "handles": p.handles,
        "suspectedLeak": leak,
    }))
}

/// The catalog gives the last recorded label in the requested range. Two
/// directions for one device are expected, but never combine different IDs.
fn adapter_keys(channels: &[history::HistoryChannel], name: &str) -> Result<[String; 2], Refused> {
    let mut ids = channels
        .iter()
        .filter(|c| c.group == "network" && c.label == name)
        .filter_map(|c| c.device.as_deref());
    let Some(id) = ids.next() else {
        return Err(invalid(
            "No adapter with this label was recorded in this range. Check list_history_metrics.",
        ));
    };
    if ids.any(|other| other != id) {
        return Err(invalid(
            "Several adapters share this label. Use the keys from list_history_metrics.",
        ));
    }
    let keys = [format!("nic.{id}.receive"), format!("nic.{id}.send")];
    if keys
        .iter()
        .any(|key| !channels.iter().any(|c| &c.key == key))
    {
        return Err(unavailable(
            "Both directions are needed. Use the available key from list_history_metrics.",
        ));
    }
    Ok(keys)
}

fn series(
    sources: &dyn Sources,
    metrics: &SeriesMetrics,
    from: i64,
    to: i64,
    points: usize,
) -> Result<Value, Refused> {
    range(from, to)?;
    metrics.validate().map_err(invalid)?;
    if !(1..=200).contains(&points) {
        return Err(invalid("`points` is 1 to 200."));
    }
    let wanted = to.abs_diff(from).div_ceil(points as u64);
    let widths = &history::SERIES_BUCKETS_MS;
    let index = widths.partition_point(|&ms| ms < wanted as i64);
    let bucket = widths[index.min(widths.len() - 1)];
    let (series, channels, unknown) = with_history(sources, |dir| {
        let read = |keys: &[String]| history::series(dir, from, to, bucket, from, keys);
        let catalog = || {
            let channels = history::channels(dir, from, to);
            if channels.is_empty() {
                return Err(unavailable("Nothing was recorded in this range."));
            }
            Ok(channels)
        };
        match metrics {
            SeriesMetrics::Keys(keys) => {
                // Check the catalog after reading so expired keys count as unrecorded.
                let series = read(keys);
                let mut channels = catalog()?;
                // A new adapter can appear in the catalog after the sample read.
                // Unlike optional sensors, a recorded adapter always has numeric rates.
                channels.retain(|c| {
                    c.group != "network" || c.device.is_none() || has_rate(&series, &c.key)
                });
                let unknown: Vec<_> = keys
                    .iter()
                    .filter(|k| !channels.iter().any(|c| &c.key == *k))
                    .cloned()
                    .collect();
                if unknown.len() == keys.len() {
                    return Err(invalid(format!(
                        "No such metrics in this range: {}. list_history_metrics names them.",
                        unknown.join(", ")
                    )));
                }
                Ok((series, channels, unknown))
            }
            SeriesMetrics::Adapter(name) => {
                let channels = catalog()?;
                let keys = adapter_keys(&channels, name)?;
                let series = read(&keys);
                // Retention can remove the adapter's day while unrelated timestamps survive.
                if !keys.iter().all(|key| has_rate(&series, key)) {
                    return Err(unavailable(
                        "This range does not contain both adapter rates. Check list_history_metrics.",
                    ));
                }
                Ok((series, channels, Vec::new()))
            }
        }
    })??;
    if series.ts.is_empty() {
        return Err(unavailable("Nothing was recorded in this range."));
    }
    let time = Times(sources);
    // The reader can return individual samples or cap its width at six hours.
    // Keep whole source buckets together. The last group includes the endpoint.
    let merge = series.ts.len() > points;
    let width = if merge {
        wanted.div_ceil(bucket as u64) as i64 * bucket
    } else {
        bucket
    };
    let mut groups: Vec<(i64, Range<usize>)> = Vec::new();
    for (i, &ts) in series.ts.iter().enumerate() {
        let at = if merge {
            let group = ts.max(from).abs_diff(from) / width as u64;
            from + (group.min(points as u64 - 1) as i64) * width
        } else {
            ts
        };
        if merge
            && let Some((last, range)) = groups.last_mut()
            && *last == at
        {
            range.end = i + 1;
        } else {
            groups.push((at, i..i + 1));
        }
    }
    let mut columns = Map::new();
    for (key, column) in &series.series {
        let Some(channel) = channels.iter().find(|c| &c.key == key) else {
            continue;
        };
        let (means, peaks): (Vec<_>, Vec<_>) = groups
            .iter()
            .map(|(_, range)| mean_and_peak(column, range.clone()))
            .unzip();
        columns.insert(
            key.clone(),
            json!({"unit": channel.unit, "mean": means, "max": peaks}),
        );
    }
    let mut out = json!({
        "bucketSeconds": width / 1000,
        "at": groups.iter().map(|(ts, _)| time.at(*ts)).collect::<Vec<_>>(),
        "series": columns,
        "gaps": series.gaps.iter().map(|g| json!({"from": time.at(g.from), "to": time.at(g.to), "reason": g.reason})).collect::<Vec<_>>(),
    });
    if let SeriesMetrics::Adapter(name) = metrics {
        out["adapter"] = json!(name);
    }
    if !unknown.is_empty() {
        out["notRecorded"] = json!(unknown);
    }
    Ok(out)
}

fn has_rate(series: &history::HistorySeries, key: &str) -> bool {
    series
        .series
        .get(key)
        .is_some_and(|column| column.mean.iter().any(Option::is_some))
}

fn mean_and_peak(column: &history::Column, range: Range<usize>) -> (Option<f64>, Option<f64>) {
    let mut sum = 0.;
    let mut count = 0;
    let mut peak: Option<f64> = None;
    for i in range {
        let mean = column.mean[i];
        if let Some(value) = mean {
            sum += value;
            count += 1;
        }
        if let Some(high) = column.high.get(i).copied().flatten().or(mean) {
            peak = Some(peak.map_or(high, |p| p.max(high)));
        }
    }
    (
        (count > 0).then(|| round1(sum / f64::from(count))),
        peak.map(round1),
    )
}

fn resource(kind: ResourceKind) -> (&'static str, &'static str) {
    match kind {
        ResourceKind::Cpu => ("cpu", "%"),
        ResourceKind::Temp => ("cpuTemperature", "°C"),
        ResourceKind::Mem => ("memory", "%"),
        ResourceKind::Gpu => ("gpu", "%"),
        ResourceKind::Net => ("network", "KiB/s"),
        ResourceKind::Disk => ("disk", "KiB/s"),
    }
}

fn events(sources: &dyn Sources, from: i64, to: i64, limit: usize) -> Result<Value, Refused> {
    range(from, to)?;
    let told = with_history(sources, |dir| history::events(dir, from, to))?
        .ok_or_else(|| invalid("The range could not be read."))?;
    let time = Times(sources);
    let shown: Vec<_> = told
        .events
        .iter()
        .take(limit)
        .map(|event| match event {
            HistoryEvent::Resource {
                kind,
                from,
                to,
                peak,
                peak_at,
                top,
            } => {
                let (name, unit) = resource(*kind);
                let scale = |v: f64| match kind {
                    ResourceKind::Net | ResourceKind::Disk => kibps(v),
                    _ => round1(v),
                };
                json!({
                    "kind": "highUsage",
                    "resource": name,
                    "from": time.at(*from),
                    "to": time.at(*to),
                    "peak": scale(*peak),
                    "unit": unit,
                    "peakAt": time.at(*peak_at),
                    "topProgram": top.as_ref().map(|t| json!({
                        "name": t.name,
                        "sharePercent": round1(t.share * 100.),
                    })),
                })
            }
            HistoryEvent::Gap { gap, .. } => json!({
                "kind": "notRecorded",
                "from": time.at(gap.from),
                "to": time.at(gap.to),
                "reason": gap.reason,
            }),
        })
        .collect();
    Ok(json!({
        "found": told.events.len(),
        "truncated": told.truncated || told.events.len() > shown.len(),
        "events": shown,
    }))
}

fn history_processes(
    sources: &dyn Sources,
    from: i64,
    to: i64,
    sort: HistorySort,
    limit: usize,
) -> Result<Value, Refused> {
    range(from, to)?;
    let table = with_history(sources, |dir| {
        history::table_sorted(dir, from, to, "cpu", 0, sort)
    })?;
    let time = Times(sources);
    let shown: Vec<_> = table
        .processes
        .iter()
        .take(limit)
        .map(|p| {
            json!({
                "name": p.name,
                "pid": p.pid,
                "startedAt": p.create_time.map(|t| time.at(t)),
                "cpuAveragePercent": round1(p.cpu),
                "cpuPeakPercent": round1(p.cpu_max),
                "memoryPeakMiB": mib(p.mem),
                "diskReadMiB": p.disk_read.map(mib),
                "diskWriteMiB": p.disk_write.map(mib),
                "networkMiB": p.net.map(mib),
                "gpuAveragePercent": round1(p.gpu),
                "gpuMemoryPeakMiB": p.gpu_mem.map(mib),
                "firstSeen": time.at(p.first),
                "lastSeen": time.at(p.last),
            })
        })
        .collect();
    Ok(json!({
        "recordedSeconds": table.recorded / 1000,
        "sortedBy": sort,
        "listed": table.processes.len(),
        "processes": shown,
        "note": "CPU and GPU are averaged over the recorded time; disk and network are totals over the range; memory is the peak.",
    }))
}

fn moment(sources: &dyn Sources, at: i64, limit: usize) -> Result<Value, Refused> {
    let frame = with_history(sources, |dir| history::frame(dir, at))?
        .ok_or_else(|| unavailable("Nothing was recorded at that time."))?;
    let time = Times(sources);
    let mut processes: Vec<_> = frame.processes.iter().collect();
    processes.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let system: Map<String, Value> = frame
        .system
        .iter()
        .map(|(k, v)| (k.clone(), json!(v.map(round1))))
        .collect();
    Ok(json!({
        "at": time.at(frame.ts),
        "spanSeconds": round1(frame.span as f64 / 1000.),
        "system": system,
        "processes": processes.iter().take(limit).map(|p| json!({
            "name": p.name,
            "pid": p.pid,
            "cpuPercent": round1(f64::from(p.cpu)),
            "memoryMiB": mib(p.mem),
            "gpuPercent": round1(f64::from(p.gpu)),
            "diskReadKiBps": p.disk_read.map(kibps),
            "diskWriteKiBps": p.disk_write.map(kibps),
            "networkKiBps": kibps(p.net),
        })).collect::<Vec<_>>(),
        "mostProcesses": frame.programs.iter().take(10).map(|p| json!({"name": p.name, "processes": p.count})).collect::<Vec<_>>(),
        "programCount": frame.program_count,
    }))
}

fn services(
    sources: &dyn Sources,
    state: Option<&str>,
    name: Option<&str>,
    limit: usize,
) -> Result<Value, Refused> {
    let all = sources.services().map_err(unavailable)?;
    let name = name.map(str::to_lowercase).filter(|n| !n.is_empty());
    let chosen: Vec<&ServiceInfo> = all
        .iter()
        .filter(|s| match state {
            Some("running") => s.state == "running",
            Some("stopped") => s.state == "stopped",
            _ => true,
        })
        .filter(|s| {
            name.as_ref().is_none_or(|n| {
                s.name.to_lowercase().contains(n) || s.display_name.to_lowercase().contains(n)
            })
        })
        .collect();
    let running = all.iter().filter(|s| s.state == "running").count();
    Ok(json!({
        "total": all.len(),
        "running": running,
        "matched": chosen.len(),
        "services": chosen.iter().take(limit).map(|s| json!({
            "name": s.name,
            "displayName": s.display_name,
            "state": s.state,
            "startType": s.start_type,
            "pid": (s.pid != 0).then_some(s.pid),
            "sharedProcess": s.shared,
        })).collect::<Vec<_>>(),
    }))
}

fn startup(sources: &dyn Sources) -> Value {
    let folders = sources.folders();
    let items = sources.startup();
    json!({
        "items": items.iter().map(|i| json!({
            "name": i.name,
            "publisher": i.publisher,
            "enabled": i.enabled,
            "location": i.location,
            "triggers": i.triggers,
            "needsAdmin": i.machine,
            "programExists": i.exists,
            "program": i.path.as_deref().map(|p| path(p, folders)),
        })).collect::<Vec<_>>(),
    })
}

fn hardware(sources: &dyn Sources) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let hardware = &snapshot.hardware;
    let cpu = &hardware.cpu;
    let sensors = hardware.cpu_sensors.as_ref();
    let memory_sensors = hardware.memory_sensors.as_deref();
    let slots: Vec<_> = hardware
        .memory
        .slots
        .iter()
        .map(|slot| {
            json!({
                "locator": slot.locator,
                "populated": slot.populated,
                "capacityMiB": slot.capacity.map(mib),
                "speedMTps": slot.speed,
                "configuredSpeedMTps": slot.configured_speed,
                "ranks": slot.ranks,
                "dataWidth": slot.data_width,
                "totalWidth": slot.total_width,
                "configuredMv": slot.configured_mv,
            })
        })
        .collect();
    let core_temperatures: Vec<_> = sensors
        .map(|s| {
            s.core_temperatures
                .iter()
                .map(|t| {
                    json!({
                        "group": t.group,
                        "processor": t.processor,
                        "celsius": round1(f64::from(t.celsius)),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let board_fans: Vec<_> = sensors
        .map(|s| {
            s.board_fans
                .iter()
                .map(|fan| {
                    json!({
                        "channel": fan.channel,
                        "rpm": round1(f64::from(fan.rpm)),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let board_metrics: Vec<_> = sensors
        .map(|s| {
            s.board_metrics
                .iter()
                .map(|metric| {
                    json!({
                        "kind": metric.kind.as_str(),
                        "value": round1(f64::from(metric.value)),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let limits: Vec<_> = sensors
        .map(|s| {
            s.limits
                .iter()
                .filter(|limit| limit.active || limit.occurred)
                .map(|limit| {
                    json!({
                        "reason": limit.reason.as_str(),
                        "active": limit.active,
                        "occurred": limit.occurred,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let disks: Vec<_> = hardware
        .disks
        .iter()
        .map(|d| {
            json!({
                "index": d.info.index,
                "model": d.info.model,
                "volumes": d.info.volumes,
                "bus": d.info.bus,
                "ssd": d.info.ssd,
                "removable": d.info.removable,
                "sizeGiB": round1(d.info.size as f64 / (1u64 << 30) as f64),
                "activePercent": round_opt(d.active),
                "readKiBps": d.read.map(|v| kibps(v as f64)),
                "writeKiBps": d.write.map(|v| kibps(v as f64)),
                "responseMs": round_opt(d.response_ms),
                "celsius": round_opt(d.temperature),
            })
        })
        .collect();
    let gpus: Vec<_> = hardware
        .gpus
        .iter()
        .map(|g| {
            json!({
                "name": g.info.name,
                "dedicatedTotalMiB": mib(g.info.dedicated_total),
                "sharedTotalMiB": mib(g.info.shared_total),
                "engines": g.info.engines,
                "driverVersion": g.info.driver_version,
                "driverDate": g.info.driver_date,
                "usagePercent": round1(f64::from(g.util)),
                "enginePercent": g.info.engines.iter().zip(g.engines.iter()).map(|(name, percent)| {
                    json!({"name": name, "percent": round1(f64::from(*percent))})
                }).collect::<Vec<_>>(),
                "dedicatedUsedMiB": mib(g.dedicated_used),
                "sharedUsedMiB": mib(g.shared_used),
                "celsius": round_opt(g.temperature),
                "hotspotCelsius": round_opt(g.details.as_deref().and_then(|d| d.hotspot_c)),
                "memoryCelsius": round_opt(g.details.as_deref().and_then(|d| d.memory_c)),
                "fanRpm": g.fan_rpm,
                "watts": round_opt(g.board_power.or(g.power)),
                "powerLimitWatts": round_opt(g.board_power_limit),
                "clockMHz": round_opt(g.clock_mhz),
                "clockMaxMHz": round_opt(g.clock_max_mhz),
                "voltageMv": g.voltage_mv,
                "memoryClockMHz": round_opt(g.memory_clock_mhz),
                "lowPower": g.low_power,
            })
        })
        .collect();
    let npus: Vec<_> = hardware
        .npus
        .iter()
        .map(|n| json!({"name": n.name, "usagePercent": round_opt(n.util)}))
        .collect();
    let adapters: Vec<_> = hardware
        .nics
        .iter()
        .map(|n| {
            json!({
                "name": n.info.name,
                "description": n.info.description,
                "kind": n.info.kind,
                "linkMbps": n.info.link_speed / 1_000_000,
                "receiveLinkMbps": n.info.receive_link_speed / 1_000_000,
                "transmitLinkMbps": n.info.transmit_link_speed / 1_000_000,
                "receiveKiBps": kibps(n.rx as f64),
                "sendKiBps": kibps(n.tx as f64),
            })
        })
        .collect();
    let batteries: Vec<_> = hardware
        .batteries
        .iter()
        .map(|b| {
            json!({
                "name": b.info.name,
                "manufacturer": b.info.manufacturer,
                "chemistry": b.info.chemistry,
                "designedCapacityMWh": b.info.designed_capacity,
                "fullCapacityMWh": b.info.full_capacity,
                "cycleCount": b.info.cycle_count,
                "manufactured": b.info.manufactured,
                "percent": round1(f64::from(b.percent)),
                "capacityMWh": b.capacity,
                "rateMw": b.rate,
                "voltageMv": b.voltage,
                "state": b.state,
                "pluggedIn": b.plugged_in,
                "critical": b.critical,
                "remainingSeconds": b.remaining,
                "temperatureCelsius": round_opt(b.temperature),
            })
        })
        .collect();
    Ok(json!({
        "sampledAt": time.at(snapshot.timestamp),
        "cpu": {
            "name": cpu.name,
            "vendor": cpu.vendor,
            "family": cpu.family,
            "model": cpu.model,
            "stepping": cpu.stepping,
            "microcode": cpu.microcode,
            "sockets": cpu.sockets,
            "cores": cpu.cores,
            "performanceCores": cpu.performance_cores,
            "efficiencyCores": cpu.efficiency_cores,
            "lowPowerCores": cpu.low_power_cores,
            "logicalProcessors": cpu.logical,
            "baseMHz": cpu.base_mhz,
            "activeMHz": hardware.cpu_mhz,
            "l1KiB": cpu.l1 / 1024,
            "l2KiB": cpu.l2 / 1024,
            "l3KiB": cpu.l3 / 1024,
            "virtualization": cpu.virtualization,
            "instructions": cpu.instructions,
            "coreTemperatures": core_temperatures,
        },
        "memory": {
            "installedMiB": mib(hardware.memory.installed),
            "speedMTps": hardware.memory.speed,
            "slotsUsed": hardware.memory.slots_used,
            "slotsTotal": hardware.memory.slots_total,
            "formFactor": hardware.memory.form_factor,
            "kind": hardware.memory.kind,
            "slots": slots,
            "temperatures": memory_sensors.map(|s| s.temperatures.iter().map(|t| json!({
                "address": t.address,
                "celsius": round1(f64::from(t.celsius)),
            })).collect::<Vec<_>>()),
            "timings": memory_sensors.map(|s| s.timings.iter().map(|t| json!({
                "controller": t.controller,
                "channel": t.channel,
                "cl": t.cl,
                "rcd": t.rcd,
                "rp": t.rp,
                "ras": t.ras,
            })).collect::<Vec<_>>()),
        },
        "power": {
            "packageWatts": round_opt(hardware.power.package),
            "coresWatts": round_opt(hardware.power.cores),
            "graphicsWatts": round_opt(hardware.power.graphics),
            "memoryWatts": round_opt(hardware.power.memory),
        },
        "sensors": {
            "state": sensors.map(|s| s.state.as_str()),
            "packageCelsius": round_opt(sensors.and_then(|s| s.package_celsius)),
            "controlCelsius": round_opt(sensors.and_then(|s| s.control_celsius)),
            "hottestCoreCelsius": round_opt(sensors.and_then(|s| s.core_temperatures.iter()
                .map(|t| t.celsius)
                .filter(|v| v.is_finite())
                .reduce(f32::max))),
            "coreVoltage": round_opt(sensors.and_then(|s| s.core_voltage)),
            "packageWatts": round_opt(sensors.and_then(|s| s.package_watts)),
            "thermalThrottling": sensors.and_then(|s| s.thermal_throttling),
            "boardSensor": sensors.and_then(|s| s.board_sensor.clone()),
            "boardFans": board_fans,
            "boardMetrics": board_metrics,
            "limits": limits,
        },
        "disks": disks,
        "gpus": gpus,
        "npus": npus,
        "networkAdapters": adapters,
        "batteries": batteries,
    }))
}

fn devices(
    sources: &dyn Sources,
    class: Option<&str>,
    state: Option<&str>,
    name: Option<&str>,
    include_hidden: bool,
    details: bool,
    limit: usize,
) -> Result<Value, Refused> {
    let tree = sources
        .devices(include_hidden)
        .ok_or_else(|| unavailable("The device list could not be read."))?;
    let class = class.map(str::to_lowercase).filter(|v| !v.is_empty());
    let name = name.map(str::to_lowercase).filter(|v| !v.is_empty());
    let chosen: Vec<_> = tree
        .devices
        .iter()
        .filter(|d| {
            class
                .as_ref()
                .is_none_or(|c| d.class_key.to_lowercase() == *c)
        })
        .filter(|d| match state {
            Some("present") => d.present,
            Some("disabled") => d.status == DeviceState::Disabled,
            Some("problem") => d.status == DeviceState::Problem || d.problem_code != 0,
            Some("notPresent") => !d.present || d.status == DeviceState::NotPresent,
            _ => true,
        })
        .filter(|d| {
            name.as_ref().is_none_or(|n| {
                d.name.to_lowercase().contains(n) || d.description.to_lowercase().contains(n)
            })
        })
        .collect();
    let mut rows = Vec::new();
    for node in chosen.iter().take(limit) {
        let mut row = json!({
            "name": node.name,
            "description": node.description,
            "class": node.class_key,
            "manufacturer": node.manufacturer,
            "status": node.status,
            "problemCode": node.problem_code,
            "present": node.present,
            "driver": node.driver.as_ref().map(|driver| json!({
                "version": driver.version,
                "date": driver.date,
                "provider": driver.provider,
                "description": driver.description,
                "inf": driver.inf,
            })),
            "service": node.service,
        });
        if details && let Some(found) = sources.device_details(&node.id) {
            let events: Vec<_> = if found.events_unavailable {
                Vec::new()
            } else {
                found
                    .events
                    .iter()
                    .take(10)
                    .map(|event| {
                        let mut message = event.message.replace(&node.id, "<device>");
                        for id in &node.hardware_ids {
                            message = message.replace(id, "<device>");
                        }
                        for (folder, variable) in sources.folders() {
                            message = message.replace(folder, variable);
                        }
                        json!({
                            "time": event.time,
                            "level": event.level,
                            "source": event.source,
                            "eventId": event.event_id,
                            "message": message,
                        })
                    })
                    .collect()
            };
            row["resources"] = serde_json::to_value(&found.resources).unwrap_or(Value::Null);
            row["power"] = json!({
                "canWake": found.power.can_wake,
                "wakeArmed": found.power.wake_armed,
            });
            row["events"] = json!(events);
            row["eventsUnavailable"] = json!(found.events_unavailable);
        }
        rows.push(row);
    }
    Ok(json!({
        "total": tree.devices.len(),
        "matched": chosen.len(),
        "truncated": tree.truncated || chosen.len() > limit,
        "devices": rows,
    }))
}

fn installed_apps(
    sources: &dyn Sources,
    name: Option<&str>,
    limit: usize,
) -> Result<Value, Refused> {
    let all = sources
        .installed_apps()
        .ok_or_else(|| unavailable("The list of installed programs could not be read."))?;
    let name = name.map(str::to_lowercase).filter(|n| !n.is_empty());
    let chosen: Vec<&InstalledApp> = all
        .iter()
        .filter(|app| {
            name.as_ref().is_none_or(|n| {
                app.name.to_lowercase().contains(n) || app.publisher.to_lowercase().contains(n)
            })
        })
        .collect();
    Ok(json!({
        "total": all.len(),
        "matched": chosen.len(),
        "truncated": chosen.len() > limit,
        "apps": chosen.iter().take(limit).map(|app| {
            let size = (app.size_bytes > 0).then(|| mib(app.size_bytes));
            json!({
                "name": app.name,
                "version": app.version,
                "publisher": app.publisher,
                "sizeMiB": size,
                "installDate": app.install_date,
                "machineWide": app.machine_wide,
                "scope": app.hive,
            })
        }).collect::<Vec<_>>(),
    }))
}

fn driver_packages(sources: &dyn Sources) -> Result<Value, Refused> {
    let packages = sources
        .driver_packages()
        .ok_or_else(|| unavailable("The list of driver packages could not be read."))?;
    Ok(json!({
        "count": packages.len(),
        "packages": packages.iter().map(|p| json!({
            "infName": p.inf_name,
            "provider": p.provider,
            "class": p.class,
            "version": p.version,
            "date": p.date,
            "signer": p.signer,
            "signed": !p.signer.is_empty(),
            "sizeMiB": mib(p.size_bytes),
        })).collect::<Vec<_>>(),
    }))
}

fn firewall_products(sources: &dyn Sources) -> Result<Value, Refused> {
    let products = sources
        .firewall_products()
        .ok_or_else(|| unavailable("The firewall product list could not be read."))?;
    Ok(json!({
        "products": products.iter().map(|p| json!({
            "id": p.id,
            "name": p.display_name,
            "installed": p.installed,
            "version": p.version,
            "running": p.running,
            "serviceRunning": p.service_running,
            "builtin": p.builtin,
        })).collect::<Vec<_>>(),
    }))
}

fn cleanup(sources: &dyn Sources) -> Result<Value, Refused> {
    let categories = sources
        .cleanup_categories()
        .ok_or_else(|| unavailable("The cleanup scan could not be read."))?;
    let total: u64 = categories.iter().map(|c| c.bytes).sum();
    let items: u64 = categories.iter().map(|c| c.item_count).sum();
    Ok(json!({
        "totalBytes": total,
        "totalMiB": mib(total),
        "totalItems": items,
        "categories": categories.iter().map(|c| json!({
            "id": c.id,
            "titleKey": c.title_key,
            "bytes": c.bytes,
            "sizeMiB": mib(c.bytes),
            "itemCount": c.item_count,
            "risk": c.risk,
            "needsAdmin": c.needs_admin,
        })).collect::<Vec<_>>(),
    }))
}

fn task_sample(sample: &TaskResourceSample, time: &Times<'_>) -> Value {
    json!({
        "at": time.at(sample.at),
        "cpuPercent": round_opt(sample.cpu_percent),
        "memoryMiB": sample.memory_bytes.map(mib),
        "gpuPercent": round_opt(sample.gpu_percent),
        "gpuMemoryMiB": sample.gpu_memory_bytes.map(mib),
        "diskKiBps": sample.disk_bytes_per_second.map(kibps),
        "networkKiBps": sample.network_bytes_per_second.map(kibps),
        "cpuWatts": sample.cpu_watts.map(round1),
        "gpuWatts": sample.gpu_watts.map(round1),
        "cpuCelsius": sample.cpu_celsius.map(round1),
        "gpuCelsius": sample.gpu_celsius.map(round1),
        "gapBefore": sample.gap_before,
    })
}

fn thin(samples: &[TaskResourceSample], max: usize, time: &Times<'_>) -> Vec<Value> {
    let max = max.max(1);
    if samples.len() <= max {
        return samples.iter().map(|s| task_sample(s, time)).collect();
    }
    let last = samples.len() - 1;
    (0..max)
        .map(|i| {
            let index = if max == 1 { last } else { i * last / (max - 1) };
            task_sample(&samples[index], time)
        })
        .collect()
}

fn task_series(
    sources: &dyn Sources,
    task_id: Option<u64>,
    from: i64,
    to: i64,
    points: usize,
    include_processes: bool,
) -> Result<Value, Refused> {
    range(from, to)?;
    let view = sources
        .task_series(from, to)
        .ok_or_else(|| unavailable("Task recording is not available."))?;
    let time = Times(sources);
    let machine = thin(&view.machine, points, &time);
    let mut task_ids: Vec<u64> = match task_id {
        Some(id) => view
            .tasks
            .contains_key(&id)
            .then_some(id)
            .into_iter()
            .collect(),
        None => {
            let mut ids: Vec<u64> = view.tasks.keys().copied().collect();
            ids.sort_unstable();
            ids
        }
    };
    let tasks_omitted = task_ids.len().saturating_sub(20);
    task_ids.truncate(20);
    let per_task = if task_id.is_some() {
        points
    } else {
        (points / task_ids.len().max(1)).max(4)
    };
    let tasks: Vec<Value> = task_ids
        .iter()
        .filter_map(|id| {
            let samples = view.tasks.get(id)?;
            Some(json!({
                "taskId": id,
                "samples": thin(samples, per_task, &time),
            }))
        })
        .collect();
    let mut processes = Vec::new();
    let mut processes_omitted = 0;
    if let Some(id) = task_id
        && include_processes
    {
        let mut entries: Vec<_> = view.processes.get(&id).into_iter().flatten().collect();
        entries.sort_by_key(|p| p.pid);
        processes_omitted = entries.len().saturating_sub(20);
        for process in entries.iter().take(20) {
            processes.push(json!({
                "taskId": id,
                "pid": process.pid,
                "startedAt": (process.create_time > 0).then(|| time.at(process.create_time)),
                "samples": thin(&process.samples, points.min(60), &time),
            }));
        }
    }
    Ok(json!({
        "from": time.at(from),
        "to": time.at(to),
        "requestedPoints": points,
        "taskId": task_id,
        "machine": machine,
        "tasks": tasks,
        "processes": processes,
        "tasksOmitted": tasks_omitted,
        "processesOmitted": processes_omitted,
        "processesIncluded": include_processes && task_id.is_some(),
    }))
}

fn network_topology(sources: &dyn Sources) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let topology = &snapshot.hardware.topology;
    let firewall = &topology.firewall;
    let folders = sources.folders();
    let wireshark = sources.wireshark();
    let ports: Vec<_> = topology
        .ports
        .iter()
        .map(|port| {
            json!({
                "name": port.name,
                "kind": port.kind,
                "domain": port.domain,
                "online": port.online,
                "linkMbps": port.link_speed.map(|speed| speed / 1_000_000),
                "receiveKiBps": port.rx_rate.map(kibps),
                "sendKiBps": port.tx_rate.map(kibps),
                "receiveBytes": port.rx_octets,
                "sendBytes": port.tx_octets,
            })
        })
        .collect();
    Ok(json!({
        "sampledAt": time.at(topology.ts.max(snapshot.timestamp)),
        "stale": topology.stale,
        "windowMs": topology.window_ms,
        "onlinePorts": topology.ports.iter().filter(|p| p.online).count(),
        "physicalPorts": topology.ports.iter().filter(|p| p.contributes_to_physical()).count(),
        "ports": ports,
        "edgeCount": topology.edges.len(),
        "pathCount": topology.paths.len(),
        "flowCount": topology.flows.len(),
        "flowTruncated": topology.flow_truncated,
        "firewall": {
            "available": firewall.has_data(),
            "admittedBytes": firewall.admitted_octets,
            "blockedBytes": firewall.blocked_octets,
            "admittedKiBps": firewall.admitted_rate.map(kibps),
            "blockedKiBps": firewall.blocked_rate.map(kibps),
            "admittedEvents": firewall.admitted_hits,
            "blockedEvents": firewall.blocked_hits,
            "admittedEventsPerSecond": firewall.admitted_hits_rate.map(round1),
            "blockedEventsPerSecond": firewall.blocked_hits_rate.map(round1),
            "hits": firewall.hits,
        },
        "wireshark": wireshark.map(|w| json!({
            "installed": w.gui_available() || w.tshark_available(),
            "version": w.version,
            "guiAvailable": w.gui_available(),
            "tsharkAvailable": w.tshark_available(),
            "source": w.source,
            "wiresharkExe": w.wireshark_exe.as_deref().map(|p| path(p, folders)),
            "tsharkExe": w.tshark_exe.as_deref().map(|p| path(p, folders)),
        })),
    }))
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
