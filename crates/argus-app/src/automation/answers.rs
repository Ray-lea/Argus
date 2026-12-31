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
use argus_core::history::{self, HistoryEvent, ResourceKind};
use argus_core::process::ProcessRow;
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use serde_json::{Map, Value, json};

use super::format::{iso, kibps, mib, path, round1};
use super::protocol::{HistorySort, ProcessMetric, ProcessSort, Query, Refusal, SeriesMetrics};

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
        Query::CompareHistoryProcesses { from, to, limit } => {
            compare_history_processes(sources, *from, *to, *limit)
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
        Query::ProcessHistory {
            pid,
            metrics,
            from,
            to,
            points,
        } => process_history(sources, *pid, metrics, *from, *to, *points),
        Query::HistoryMoment { at, limit } => moment(sources, *at, *limit),
        Query::Services { state, name, limit } => {
            services(sources, state.as_deref(), name.as_deref(), *limit)
        }
        Query::Startup => Ok(startup(sources)),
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
        "npus": hardware.npus.iter().enumerate().map(|(index, n)| json!({
            "index": index, "name": n.name, "utilizationPercent": round_opt(n.util)
        })).collect::<Vec<_>>(),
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

/// Network bytes per second, received and sent. They are attributed by process
/// ID and creation time, so they do not wait for the process's counters, but
/// there are none before its creation time is known.
fn network_rates(p: &ProcessRow, network: bool) -> Option<(u64, u64)> {
    (network && p.create_time.is_known()).then_some((p.net_received, p.net_sent))
}

/// What `sort` ranks a process by, or `None` when it is not measured.
fn sort_value(p: &ProcessRow, sort: ProcessSort, network: bool) -> Option<f64> {
    match sort {
        ProcessSort::Cpu => (!p.counters_pending).then(|| f64::from(p.cpu)),
        ProcessSort::Memory => (!p.counters_pending).then_some(p.private_ws as f64),
        ProcessSort::Disk => match disk_rates(p) {
            (None, None) => None,
            (read, write) => Some((read.unwrap_or(0) + write.unwrap_or(0)) as f64),
        },
        ProcessSort::Network => network_rates(p, network).map(|(r, s)| (r + s) as f64),
        ProcessSort::Gpu => (!p.counters_pending).then(|| f64::from(p.gpu)),
        ProcessSort::Npu => p
            .npu
            .as_ref()
            .filter(|_| !p.counters_pending)
            .map(|n| f64::from(n.util)),
    }
}

/// Highest first, and whatever is not measured after everything that is, a
/// measured 0 included.
fn highest_first(a: Option<f64>, b: Option<f64>) -> std::cmp::Ordering {
    b.is_some()
        .cmp(&a.is_some())
        .then_with(|| b.unwrap_or_default().total_cmp(&a.unwrap_or_default()))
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
        "cpuPercent": (!p.counters_pending).then(|| round1(f64::from(p.cpu))),
        "memoryMiB": (!p.counters_pending).then(|| mib(p.private_ws)),
        "diskReadKiBps": read.map(|v| kibps(v as f64)),
        "diskWriteKiBps": write.map(|v| kibps(v as f64)),
        "networkKiBps": network_rates(p, network).map(|(r, s)| kibps((r + s) as f64)),
        "gpuPercent": (!p.counters_pending).then(|| round1(f64::from(p.gpu))),
        "npuPercent": sort_value(p, ProcessSort::Npu, network).map(round1),
        "npuEngine": p.npu.as_ref().filter(|_| !p.counters_pending).and_then(|n| n.engine.as_deref()),
        "gpuMemoryMiB": p.gpu_dedicated.filter(|_| !p.counters_pending).map(mib),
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
        // Keep the first spelling for display and group by the same key as search.
        let mut groups: Vec<(String, Vec<&ProcessRow>)> = Vec::new();
        rows.sort_by_cached_key(|p| p.name.to_lowercase());
        let mut previous = None;
        for p in rows {
            let key = p.name.to_lowercase();
            if let Some((_, members)) = groups.last_mut()
                && previous.as_ref() == Some(&key)
            {
                members.push(p);
            } else {
                previous = Some(key);
                groups.push((p.name.to_string(), vec![p]));
            }
        }
        // Of the members that are measured, or `None` when none is.
        let total = |members: &[&ProcessRow], f: &dyn Fn(&ProcessRow) -> Option<f64>| {
            members.iter().filter_map(|p| f(p)).reduce(|a, b| a + b)
        };
        let neural = |members: &[&ProcessRow]| {
            let mut nodes = std::collections::HashMap::<&str, f64>::new();
            let mut peak: Option<f64> = None;
            for p in members.iter().filter(|p| !p.counters_pending) {
                if let Some(n) = &p.npu {
                    peak = Some(peak.unwrap_or_default().max(f64::from(n.util)));
                    for e in &n.engines {
                        *nodes.entry(&e.id).or_default() += f64::from(e.util);
                    }
                }
            }
            peak.map(|v| nodes.into_values().fold(v, f64::max).min(100.))
        };
        groups.sort_by(|a, b| {
            let key = |m: &[&ProcessRow]| {
                if sort == ProcessSort::Npu {
                    neural(m)
                } else {
                    total(m, &|p| sort_value(p, sort, network))
                }
            };
            highest_first(key(&a.1), key(&b.1))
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
                    "cpuPercent": total(members, &|p| sort_value(p, ProcessSort::Cpu, network)).map(round1),
                    "memoryMiB": sum_opt(&|p| (!p.counters_pending).then_some(p.private_ws)).map(mib),
                    "diskReadKiBps": sum_opt(&|p| p.disk_read).map(|v| kibps(v as f64)),
                    "diskWriteKiBps": sum_opt(&|p| p.disk_write).map(|v| kibps(v as f64)),
                    "networkKiBps": total(members, &|p| sort_value(p, ProcessSort::Network, network)).map(kibps),
                    "gpuPercent": total(members, &|p| sort_value(p, ProcessSort::Gpu, network)).map(round1),
                    "npuPercent": neural(members).map(round1),
                    "gpuMemoryMiB": sum_opt(&|p| p.gpu_dedicated.filter(|_| !p.counters_pending)).map(mib),
                })
            })
            .collect();
        out["groups"] = json!(groups.len());
        out["shown"] = json!(programs.len());
        out["programs"] = json!(programs);
    } else {
        let key = |p: &ProcessRow| sort_value(p, sort, network);
        rows.sort_by(|a, b| highest_first(key(a), key(b)));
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
    child_names.sort_by_cached_key(|n| n.to_lowercase());
    child_names.dedup_by(|a, b| a.to_lowercase() == b.to_lowercase());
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
        "session": (!p.counters_pending).then_some(if p.session_id == 0 { "services" } else { "user" }),
        "architecture": p.facts.architecture,
        "elevated": p.facts.elevated,
        "signature": p.signature.as_deref().map(|s| s.state),
        "signer": p.signature.as_deref().filter(|s| s.state.verified()).and_then(|s| s.signer.as_deref()),
        "ownsWindow": p.app_window,
        "windows": windows,
        // A kernel process is told by its name; others once their file is read.
        "windowsComponent": (p.windows_process || !p.counters_pending).then_some(p.windows_process),
        "suspended": (!p.counters_pending).then_some(p.suspended),
        "efficiencyMode": (!p.counters_pending).then_some(p.efficiency),
        "basePriority": (!p.counters_pending).then_some(p.base_priority),
        "cpuPercent": (!p.counters_pending).then(|| round1(f64::from(p.cpu))),
        "cpuTimeSeconds": (!p.counters_pending).then(|| round1(p.cpu_time as f64 / 1000.)),
        "privateMemoryMiB": (!p.counters_pending).then(|| mib(p.private_ws)),
        "workingSetMiB": (!p.counters_pending).then(|| mib(p.working_set)),
        "commitMiB": (!p.counters_pending).then(|| mib(p.commit)),
        "ioReadKiBps": (!p.counters_pending).then(|| kibps(p.io_read as f64)),
        "ioWriteKiBps": (!p.counters_pending).then(|| kibps(p.io_write as f64)),
        "diskReadKiBps": read.map(|v| kibps(v as f64)),
        "diskWriteKiBps": write.map(|v| kibps(v as f64)),
        "networkReceiveKiBps": network_rates(p, network).map(|(received, _)| kibps(received as f64)),
        "networkSendKiBps": network_rates(p, network).map(|(_, sent)| kibps(sent as f64)),
        "gpuPercent": (!p.counters_pending).then(|| round1(f64::from(p.gpu))),
        "npuPercent": sort_value(p, ProcessSort::Npu, network).map(round1),
        "npuEngine": p.npu.as_ref().filter(|_| !p.counters_pending).and_then(|n| n.engine.as_deref()),
        "gpuEngine": p.gpu_engine,
        "gpuDedicatedMiB": p.gpu_dedicated.filter(|_| !p.counters_pending).map(mib),
        "gpuSharedMiB": p.gpu_shared.filter(|_| !p.counters_pending).map(mib),
        "threads": (!p.counters_pending).then_some(p.threads),
        "handles": (!p.counters_pending).then_some(p.handles),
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
        ResourceKind::Npu => ("npu", "%"),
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

fn compare_history_processes(
    sources: &dyn Sources,
    from: i64,
    to: i64,
    limit: usize,
) -> Result<Value, Refused> {
    range(from, to)?;
    if !(1..=100).contains(&limit) {
        return Err(invalid("`limit` must be between 1 and 100."));
    }
    let (before, after) = with_history(sources, |dir| {
        (history::frame(dir, from), history::frame(dir, to))
    })?;
    let before = before.ok_or_else(|| unavailable("Nothing was recorded near `from`."))?;
    let after = after.ok_or_else(|| unavailable("Nothing was recorded near `to`."))?;
    let time = |ms| super::format::iso_millis(ms, sources.offset_at(ms));
    let difference = |frame: &history::HistoryFrame, other: &history::HistoryFrame| {
        // Use the recorder's identity, including the birth time when a PID was reused.
        let keys: std::collections::HashSet<_> = other
            .processes
            .iter()
            .map(|p| (p.pid, p.create_time, p.name.as_str()))
            .collect();
        let mut rows: Vec<_> = frame
            .processes
            .iter()
            .filter(|p| !keys.contains(&(p.pid, p.create_time, p.name.as_str())))
            .collect();
        let count = rows.len();
        let order = |a: &&history::FrameProcess, b: &&history::FrameProcess| {
            b.cpu
                .total_cmp(&a.cpu)
                .then_with(|| a.pid.cmp(&b.pid))
                .then_with(|| a.create_time.cmp(&b.create_time))
                .then_with(|| a.name.cmp(&b.name))
        };
        if count > limit {
            rows.select_nth_unstable_by(limit, order);
            rows.truncate(limit);
        }
        rows.sort_unstable_by(order);
        json!({
            "at": time(frame.ts),
            "spanSeconds": round1(frame.span as f64 / 1000.),
            "recorded": frame.processes.len(),
            "count": count,
            "processes": rows.into_iter().map(|p| json!({
                "name": p.name,
                "pid": p.pid,
                "startedAt": p.create_time.map(time),
                "cpuPercent": round1(f64::from(p.cpu)),
                "memoryMiB": mib(p.mem),
            })).collect::<Vec<_>>(),
        })
    };
    Ok(json!({
        "onlyAtFrom": difference(&before, &after),
        "onlyAtTo": difference(&after, &before),
        "note": "Compares the nearest recorded frames by name, PID and start time. Older frames can summarize an entire minute. Argus may record only busy processes. Missing rows do not prove starts or exits. Without a start time, PID reuse can go undetected.",
    }))
}

fn history_row(p: &history::TableProcess, time: &Times<'_>) -> Value {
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
        "npuAveragePercent": p.npu.map(round1),
        "gpuMemoryPeakMiB": p.gpu_mem.map(mib),
        "firstSeen": time.at(p.first),
        "lastSeen": time.at(p.last),
    })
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
        .map(|p| history_row(p, &time))
        .collect();
    Ok(json!({
        "recordedSeconds": table.recorded / 1000,
        "sortedBy": sort,
        "listed": table.processes.len(),
        "processes": shown,
        "note": "CPU and GPU are averaged over the recorded time; disk and network are totals over the range; memory is the peak.",
    }))
}

/// The most processes that shared an ID an answer lists.
const MAX_REUSED: usize = 5;

fn process_history(
    sources: &dyn Sources,
    pid: u32,
    metrics: &[ProcessMetric],
    from: i64,
    to: i64,
    points: usize,
) -> Result<Value, Refused> {
    range(from, to)?;
    if !(1..=6).contains(&metrics.len()) {
        return Err(invalid("Ask for one to six metrics."));
    }
    if !(1..=200).contains(&points) {
        return Err(invalid("`points` is 1 to 200."));
    }
    // Whole seconds, so that the buckets' times say where they start. The
    // last one can be shorter: like the totals, it ends at `to`.
    let bucket = to
        .abs_diff(from)
        .div_ceil(points as u64)
        .next_multiple_of(1000);
    let points = to.abs_diff(from).div_ceil(bucket);
    let keys: Vec<_> = metrics
        .iter()
        .map(|metric| match metric {
            ProcessMetric::Cpu => "cpu",
            ProcessMetric::Memory => "mem",
            ProcessMetric::Disk => "disk",
            ProcessMetric::Network => "net",
            ProcessMetric::Gpu => "gpu",
            ProcessMetric::Npu => "npu",
        })
        .collect();
    let tables = with_history(sources, |dir| {
        history::tables_of_pid(dir, from, to, &keys, bucket, pid)
    })?;
    let recorded = tables[0].recorded;
    if recorded == 0 {
        return Err(unavailable("Nothing was recorded in this range."));
    }
    // Every metric's table has the same rows in the same order.
    let mut instances: Vec<_> = tables[0].processes.iter().enumerate().collect();
    if instances.is_empty() {
        return Err(unavailable(format!(
            "Process {pid} is not in the history of this range: it was not running, or used too little to be recorded. get_history_processes lists the recorded processes."
        )));
    }
    instances.sort_by_key(|(_, p)| std::cmp::Reverse((p.last, p.create_time)));
    let time = Times(sources);
    let shown: Vec<_> = instances
        .iter()
        .take(MAX_REUSED)
        .map(|&(row, p)| {
            let mut series = Map::new();
            for (metric, table) in metrics.iter().zip(&tables) {
                let (name, scale): (_, fn(f64) -> f64) = match metric {
                    ProcessMetric::Cpu => ("cpuPercent", round1),
                    ProcessMetric::Memory => ("memoryMiB", |v| mib(v as u64)),
                    ProcessMetric::Disk => ("diskKiBps", kibps),
                    ProcessMetric::Network => ("networkKiBps", kibps),
                    ProcessMetric::Gpu => ("gpuPercent", round1),
                    ProcessMetric::Npu => ("npuPercent", round1),
                };
                let trend = &table.processes[row].trend;
                let means: Vec<_> = trend.iter().map(|mean| mean.map(scale)).collect();
                series.insert(name.to_owned(), json!(means));
            }
            let mut row = history_row(p, &time);
            row["series"] = Value::Object(series);
            row
        })
        .collect();
    Ok(json!({
        "recordedSeconds": recorded / 1000,
        "bucketSeconds": bucket / 1000,
        "at": (0..points as i64).map(|i| time.at(from + i * bucket as i64)).collect::<Vec<_>>(),
        "found": instances.len(),
        "processes": shown,
        "note": "Series values are averages over the part of each bucket the process was recorded in; cpuAveragePercent and gpuAveragePercent are over all the recorded time of the range, so they are far lower for a process that ran for a short part of it. null means it was not recorded then: not running, Argus not recording, or using too little to be among the processes history keeps. Disk and network are also null while recording them for processes is turned off in Argus's settings. Network use that Argus could not measure is recorded as 0.",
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
            "npuPercent": p.npu.map(round1),
            "diskReadKiBps": p.disk_read.map(kibps),
            "diskWriteKiBps": p.disk_write.map(kibps),
            "networkKiBps": p.net.is_finite().then(|| kibps(p.net)),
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
        "items": items.iter().map(|i| {
            let mut item = json!({
                "name": i.name,
                "publisher": i.publisher,
                "enabled": i.enabled,
                "location": i.location,
                "triggers": i.triggers,
                "needsAdmin": i.machine,
                "programExists": i.exists,
                "program": i.path.as_deref().map(|p| path(p, folders)),
            });
            // Keep the scheduler folder and command private.
            if argus_core::startup::is_task_id(&i.id)
                && let Some((_, name)) = i.entry.rsplit_once('\\')
                && !name.is_empty()
            {
                item["taskName"] = json!(name);
            }
            item
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
