//! The running processes, in a list and one by one, from the latest sample.

use std::collections::HashMap;

use argus_core::power;
use argus_core::process::{CoreLimits, ProcessRow};
use serde_json::{Value, json};

use super::rules::logical_processors;
use super::{Refused, Sources, Times, latest, unavailable};
use crate::automation::format::{kibps, mib, round1};
use crate::automation::protocol::{ProcessField, ProcessSort};

/// The most children one process is told with; their count is always whole.
const MAX_CHILDREN: usize = 200;

/// Which processes are listed, and how.
pub(super) struct Listing<'a> {
    pub sort: ProcessSort,
    pub limit: usize,
    /// Part of the name or description, ignoring case.
    pub name: Option<&'a str>,
    /// Part of the command line, ignoring case.
    pub command_line: Option<&'a str>,
    pub by_name: bool,
    pub include: &'a [ProcessField],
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

/// Whether the process is one a listing asks for; `name` and `command_line`
/// are in lower case.
fn matches(p: &ProcessRow, name: Option<&str>, command_line: Option<&str>) -> bool {
    let has = |text: Option<&str>, wanted: &str| {
        text.is_some_and(|text| text.to_lowercase().contains(wanted))
    };
    name.is_none_or(|n| has(Some(&p.name), n) || has(p.description.as_deref(), n))
        && command_line.is_none_or(|c| has(p.facts.command_line.as_deref(), c))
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

pub(super) fn list(sources: &dyn Sources, wanted: &Listing<'_>) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let network = snapshot.process_network;
    let Listing { sort, limit, .. } = *wanted;
    let lower = |text: Option<&str>| text.map(str::to_lowercase).filter(|t| !t.is_empty());
    let (name, command_line) = (lower(wanted.name), lower(wanted.command_line));
    let mut rows: Vec<&ProcessRow> = snapshot
        .processes
        .iter()
        .filter(|p| matches(p, name.as_deref(), command_line.as_deref()))
        .collect();
    let mut out = json!({
        "sampledAt": time.at(snapshot.timestamp),
        "sortedBy": sort,
        "matched": rows.len(),
    });
    if wanted.by_name {
        let groups = by_name(rows, sort, network);
        let programs: Vec<_> = groups
            .iter()
            .take(limit)
            .map(|(name, members)| program_row(name, members, network))
            .collect();
        out["groups"] = json!(groups.len());
        out["shown"] = json!(programs.len());
        out["programs"] = json!(programs);
    } else {
        let key = |p: &ProcessRow| sort_value(p, sort, network);
        rows.sort_by(|a, b| highest_first(key(a), key(b)));
        rows.truncate(limit);
        let asked = |field| wanted.include.contains(&field);
        let accounts = if asked(ProcessField::Account) {
            sources.accounts(&rows)
        } else {
            HashMap::new()
        };
        let shown: Vec<_> = rows
            .iter()
            .map(|p| {
                let mut row = process_row(p, network, &time);
                if asked(ProcessField::Path) {
                    row["path"] = json!(p.path);
                }
                if asked(ProcessField::CommandLine) {
                    row["commandLine"] = json!(p.facts.command_line);
                }
                if asked(ProcessField::Account) {
                    row["account"] = json!(accounts.get(&p.pid));
                }
                row
            })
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

/// The processes of each program, the programs using the most first.
fn by_name(
    mut rows: Vec<&ProcessRow>,
    sort: ProcessSort,
    network: bool,
) -> Vec<(String, Vec<&ProcessRow>)> {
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
    groups.sort_by(|a, b| {
        let key = |members: &[&ProcessRow]| {
            if sort == ProcessSort::Npu {
                neural(members)
            } else {
                total(members, &|p| sort_value(p, sort, network))
            }
        };
        highest_first(key(&a.1), key(&b.1))
    });
    groups
}

/// Of the members that are measured, or `None` when none is.
fn total(members: &[&ProcessRow], f: &dyn Fn(&ProcessRow) -> Option<f64>) -> Option<f64> {
    members.iter().filter_map(|p| f(p)).reduce(|a, b| a + b)
}

/// The use of the busiest NPU engine by all the members together.
fn neural(members: &[&ProcessRow]) -> Option<f64> {
    let mut nodes = HashMap::<&str, f64>::new();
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
}

fn program_row(name: &str, members: &[&ProcessRow], network: bool) -> Value {
    let sum = |sort| total(members, &|p| sort_value(p, sort, network));
    let sum_opt = |f: &dyn Fn(&ProcessRow) -> Option<u64>| {
        let known: Vec<u64> = members.iter().filter_map(|p| f(p)).collect();
        (!known.is_empty()).then(|| known.iter().sum::<u64>())
    };
    json!({
        "name": name,
        "processes": members.len(),
        "cpuPercent": sum(ProcessSort::Cpu).map(round1),
        "memoryMiB": sum_opt(&|p| (!p.counters_pending).then_some(p.private_ws)).map(mib),
        "diskReadKiBps": sum_opt(&|p| p.disk_read).map(|v| kibps(v as f64)),
        "diskWriteKiBps": sum_opt(&|p| p.disk_write).map(|v| kibps(v as f64)),
        "networkKiBps": sum(ProcessSort::Network).map(kibps),
        "gpuPercent": sum(ProcessSort::Gpu).map(round1),
        "npuPercent": neural(members).map(round1),
        "gpuMemoryMiB": sum_opt(&|p| p.gpu_dedicated.filter(|_| !p.counters_pending)).map(mib),
    })
}

/// The logical processors a process is kept to, as ranges.
fn cores(limits: &CoreLimits) -> Value {
    if limits.is_free() {
        return json!("all");
    }
    let listed = |processors: &argus_core::actions::Processors| {
        (!processors.is_empty()).then(|| logical_processors(processors))
    };
    json!({"cpuSets": listed(&limits.sets), "affinity": listed(&limits.affinity)})
}

pub(super) fn one(sources: &dyn Sources, pid: u32) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let time = Times(sources);
    let Some(p) = snapshot.processes.iter().find(|p| p.pid == pid) else {
        return Err(unavailable(format!(
            "No process {pid} was running at the latest sample."
        )));
    };
    let network = snapshot.process_network;
    let measured = !p.counters_pending;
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
    let details = sources.details(p);
    let account = sources.accounts(&[p]).remove(&p.pid).or(details.user);
    let usage = |estimate: Option<f32>| estimate.map(|v| power::LEVELS[power::level(v.into())]);
    let mut out = json!({
        "sampledAt": time.at(snapshot.timestamp),
        "pid": p.pid,
        "name": p.name,
        "description": p.description,
        "company": p.company,
        "version": p.version,
        "path": p.path,
        "commandLine": p.facts.command_line.as_deref().or(details.command_line.as_deref()),
        "startedAt": (p.create_time.0 > 0).then(|| time.at(p.create_time.0)),
        "parent": parent,
        "children": {
            "count": children.len(),
            "processes": children.iter().take(MAX_CHILDREN).map(|q| json!({"pid": q.pid, "name": q.name})).collect::<Vec<_>>(),
        },
        "account": account,
        "session": measured.then_some(if p.session_id == 0 { "services" } else { "user" }),
        "architecture": p.facts.architecture,
        "elevated": p.facts.elevated,
        "integrity": details.integrity.map(|i| i.as_str()),
        "appId": p.app_id,
        "package": p.package,
        "signature": p.signature.as_deref().map(|s| s.state),
        "signer": p.signature.as_deref().filter(|s| s.state.verified()).and_then(|s| s.signer.as_deref()),
        "ownsWindow": p.app_window,
        "windows": windows,
        // A kernel process is told by its name; others once their file is read.
        "windowsComponent": (p.windows_process || measured).then_some(p.windows_process),
        "suspended": measured.then_some(p.suspended),
        "suspectedLeak": leak,
    });
    let use_of_resources = json!({
        "efficiencyMode": measured.then_some(p.efficiency),
        "priority": details.priority_class.map(|c| c.as_str()),
        "basePriority": measured.then_some(p.base_priority),
        "ioPriority": p.io_priority.map(|v| v.as_str()),
        "memoryPriority": p.memory_priority.map(|v| v.as_str()),
        "logicalProcessors": p.core_limits.as_ref().map(cores),
        "cpuPercent": measured.then(|| round1(f64::from(p.cpu))),
        "cpuTimeSeconds": measured.then(|| round1(p.cpu_time as f64 / 1000.)),
        "powerUsage": usage(p.power),
        "powerUsageTrend": usage(p.power_trend),
        "privateMemoryMiB": measured.then(|| mib(p.private_ws)),
        "workingSetMiB": measured.then(|| mib(p.working_set)),
        "peakWorkingSetMiB": measured.then(|| mib(p.counters.peak_working_set)),
        "commitMiB": measured.then(|| mib(p.commit)),
        "ioReadKiBps": measured.then(|| kibps(p.io_read as f64)),
        "ioWriteKiBps": measured.then(|| kibps(p.io_write as f64)),
        "ioReadTotalMiB": measured.then(|| mib(p.counters.io_read_total)),
        "ioWriteTotalMiB": measured.then(|| mib(p.counters.io_write_total)),
        "diskReadKiBps": read.map(|v| kibps(v as f64)),
        "diskWriteKiBps": write.map(|v| kibps(v as f64)),
        "networkReceiveKiBps": network_rates(p, network).map(|(received, _)| kibps(received as f64)),
        "networkSendKiBps": network_rates(p, network).map(|(_, sent)| kibps(sent as f64)),
        "loopbackReceiveKiBps": p.net_loopback_received.map(|v| kibps(v as f64)),
        "loopbackSendKiBps": p.net_loopback_sent.map(|v| kibps(v as f64)),
        "gpuPercent": measured.then(|| round1(f64::from(p.gpu))),
        "npuPercent": sort_value(p, ProcessSort::Npu, network).map(round1),
        "npuEngine": p.npu.as_ref().filter(|_| measured).and_then(|n| n.engine.as_deref()),
        "gpuEngine": p.gpu_engine,
        "gpuDedicatedMiB": p.gpu_dedicated.filter(|_| measured).map(mib),
        "gpuSharedMiB": p.gpu_shared.filter(|_| measured).map(mib),
        "threads": measured.then_some(p.threads),
        "handles": measured.then_some(p.handles),
    });
    if let (Value::Object(out), Value::Object(more)) = (&mut out, use_of_resources) {
        out.extend(more);
    }
    Ok(out)
}
