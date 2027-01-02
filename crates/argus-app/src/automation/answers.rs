//! The answers to queries, from what the instance has measured already.
//!
//! The client runs as the user and could read nearly all of this itself, so
//! nothing of what Argus shows is held back or rewritten: the user agrees to
//! that on turning AI access on (`protocol::SCOPE`, to be counted up with
//! every new kind of data). What is asked for seldom or makes an answer long
//! comes only when asked for.
//!
//! Most answers come from the latest sample and the history files. A few are
//! read when asked: connections, services, startup items, what a process
//! holds, who holds a file, and a disk's details. Those last send commands to
//! storage drivers, some of which have crashed Windows on them; the host
//! withholds them as it does on the details page (`Sources::disk`).
//!
//! Quantities carry their unit in their name (`memoryMiB`, `readKiBps`);
//! what is not known is null, never 0.

mod connections;
mod hardware;
pub(super) mod inspect;
mod processes;
mod rules;

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use argus_core::Snapshot;
use argus_core::actions::ActionError;
use argus_core::connections::Connection;
use argus_core::details::ProcessDetails;
use argus_core::filelock::LockReport;
use argus_core::hardware::BoardIdentity;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::history::{self, HistoryEvent, ResourceKind};
use argus_core::inspector;
use argus_core::process::ProcessRow;
use argus_core::rules::{ProcessRule, RuleStats};
use argus_core::services::ServiceInfo;
use argus_core::startup::StartupItem;
use serde_json::{Map, Value, json};

use super::format::{gib, iso, kibps, mib, round1};
use super::protocol::{HistorySort, MAX_POINTS, ProcessMetric, Query, Refusal, SeriesMetrics};

/// What answers are made of. The host gives the instance's own state, and
/// reads the rest with the instance's rights. Several clients ask at once.
pub trait Sources: Sync {
    /// The latest sample.
    fn snapshot(&self) -> Option<Arc<Snapshot>>;
    /// Runs `read` with the history folder, under the lock that keeps it
    /// from moving meanwhile.
    fn history(&self, read: &mut dyn FnMut(&Path));
    /// Whether history is being recorded now.
    fn recording(&self) -> bool;
    fn services(&self) -> Result<Vec<ServiceInfo>, String>;
    fn startup(&self) -> Vec<StartupItem>;
    /// What the sample does not hold of a process: its integrity level and
    /// priority class. Blank where Windows does not let Argus read it.
    fn details(&self, process: &ProcessRow) -> ProcessDetails;
    /// The accounts (`DOMAIN\name`) of those of `processes` whose account can
    /// be told, by process ID.
    fn accounts(&self, processes: &[&ProcessRow]) -> HashMap<u32, String>;
    fn connections(&self) -> Vec<Connection>;
    fn inspect(&self, request: inspector::Request) -> inspector::Report;
    /// Who holds files; None as the error where it is no action's.
    fn lockers(&self, paths: Vec<String>) -> Result<LockReport, Option<ActionError>>;
    fn board(&self) -> BoardIdentity;
    /// A disk's details, or why they are not read now.
    fn disk(&self, index: u32) -> Result<DiskDetails, NotRead>;
    /// The rules for processes, and what each has done by its ID.
    fn rules(&self) -> (Vec<ProcessRule>, HashMap<String, RuleStats>);
    /// Unix milliseconds.
    fn now(&self) -> i64;
    /// Seconds east of UTC in local time at that moment.
    fn offset_at(&self, ms: i64) -> i32;
}

/// Why a disk's details are not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRead {
    /// The last session ended during such a read: it waits for the user.
    Held,
    /// The disk's driver has not answered in time.
    Unanswered,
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
            command_line,
            by_name,
            include,
        } => processes::list(
            sources,
            &processes::Listing {
                sort: *sort,
                limit: *limit,
                name: name.as_deref(),
                command_line: command_line.as_deref(),
                by_name: *by_name,
                include,
            },
        ),
        Query::Process { pid } => processes::one(sources, *pid),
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
        Query::ProcessHistory {
            pid,
            metrics,
            from,
            to,
            points,
        } => process_history(sources, *pid, metrics, *from, *to, *points),
        Query::HistoryMoment { at, limit } => moment(sources, *at, *limit),
        Query::Services {
            state,
            name,
            details,
            limit,
        } => services(sources, state.as_deref(), name.as_deref(), *details, *limit),
        Query::Startup => Ok(startup(sources)),
        Query::Connections { filter, limit } => connections::connections(sources, filter, *limit),
        Query::Inspect {
            pid,
            what,
            name,
            limit,
        } => inspect::inspect(sources, *pid, *what, name.as_deref(), *limit),
        Query::FileUsers { paths } => inspect::file_users(sources, paths),
        Query::Hardware => hardware::hardware(sources),
        Query::DiskHealth { index } => hardware::disk_health(sources, *index),
        Query::Rules => Ok(rules::rules(sources)),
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

fn within_points(points: usize) -> Result<(), Refused> {
    if (1..=MAX_POINTS).contains(&points) {
        Ok(())
    } else {
        Err(invalid(format!("`points` is 1 to {MAX_POINTS}.")))
    }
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
                "sizeGiB": gib(d.info.size),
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
                "macAddress": n.info.mac,
                "ipv4": n.info.ipv4,
                "ipv6": n.info.ipv6,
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
            "index": index,
            "name": n.name,
            "utilizationPercent": round_opt(n.util),
            "watts": round_opt(n.power_watts),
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
    within_points(points)?;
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
    within_points(points)?;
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
    details: bool,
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
    let shown: Vec<_> = chosen
        .iter()
        .take(limit)
        .map(|s| {
            let mut service = json!({
                "name": s.name,
                "displayName": s.display_name,
                "state": s.state,
                "startType": s.start_type,
                "pid": (s.pid != 0).then_some(s.pid),
                "sharedProcess": s.shared,
            });
            if details {
                service["description"] = json!(s.description);
                service["command"] = json!(s.path);
                service["account"] = json!(s.account);
                service["canStop"] = json!(s.can_stop);
                service["startTypeAfterRestart"] = json!(s.pending_start_type);
            }
            service
        })
        .collect();
    Ok(json!({
        "total": all.len(),
        "running": running,
        "matched": chosen.len(),
        "shown": shown.len(),
        "services": shown,
    }))
}

fn startup(sources: &dyn Sources) -> Value {
    let items = sources.startup();
    json!({
        "items": items.iter().map(|i| {
            let mut item = json!({
                "name": i.name,
                "description": i.description,
                "publisher": i.publisher,
                "enabled": i.enabled,
                "blocked": i.blocked,
                "location": i.location,
                "triggers": i.triggers,
                "needsAdmin": i.machine,
                "programExists": i.exists,
                "program": i.path,
                "command": i.command,
            });
            let task = argus_core::startup::is_task_id(&i.id);
            item[if task { "taskPath" } else { "entry" }] = json!(i.entry);
            item
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
