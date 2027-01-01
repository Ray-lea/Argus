//! What a process holds (handles, files, modules, threads) and which
//! processes hold a file. Both are read when asked, by the helpers the
//! details window and the file lock window use, with Argus's own rights.

use std::collections::BTreeMap;
use std::path::{Component, Path, Prefix};

use argus_core::actions::ActionError;
use argus_core::inspector::{Entry, Kind, Request};
use serde_json::{Value, json};

use super::{Refused, Sources, Times, invalid, latest, unavailable};
use crate::automation::format::{kib, round1};

/// The most files and folders one query names.
pub(crate) const MAX_PATHS: usize = 20;

pub(super) fn inspect(
    sources: &dyn Sources,
    pid: u32,
    kind: Kind,
    name: Option<&str>,
    limit: usize,
) -> Result<Value, Refused> {
    let snapshot = latest(sources)?;
    let Some(process) = snapshot.processes.iter().find(|p| p.pid == pid) else {
        return Err(unavailable(format!(
            "No process {pid} was running at the latest sample."
        )));
    };
    // The helper opens the instance by PID and creation time.
    if !process.create_time.is_known() {
        return Err(unavailable(format!(
            "Process {pid} has only just started. Try again shortly."
        )));
    }
    let report = sources.inspect(Request {
        pid,
        create_time: process.create_time,
        kind,
    });
    if let Some(error) = report.error.filter(|_| report.entries.is_empty()) {
        return Err(unavailable(match error {
            ActionError::AccessDenied => format!(
                "Windows does not let Argus read the {} of process {pid}: it needs administrator rights, or the process is protected.",
                kind.key()
            ),
            ActionError::NotFound => format!("Process {pid} has ended."),
            _ => format!("The {} of process {pid} could not be read.", kind.key()),
        }));
    }
    let wanted = name.map(str::to_lowercase).filter(|n| !n.is_empty());
    let mut chosen: Vec<&Entry> = report
        .entries
        .iter()
        .filter(|entry| wanted.as_deref().is_none_or(|n| mentions(entry, n)))
        .collect();
    chosen.sort_by_key(|entry| {
        std::cmp::Reverse(match entry {
            Entry::Thread { cpu_ms, .. } => *cpu_ms,
            _ => 0,
        })
    });
    let shown: Vec<Value> = chosen.iter().take(limit).map(|e| row(e)).collect();
    let mut out = json!({
        "pid": pid,
        "name": process.name,
        "total": report.entries.len(),
        "matched": chosen.len(),
        "shown": shown.len(),
        "incomplete": report.incomplete,
        kind.key(): shown,
    });
    if kind == Kind::Handles {
        out["types"] = json!(types(&report.entries));
    }
    Ok(out)
}

/// Whether an entry's name, path or type contains `wanted` (in lower case).
fn mentions(entry: &Entry, wanted: &str) -> bool {
    let has = |text: &Option<String>| {
        text.as_deref()
            .is_some_and(|text| text.to_lowercase().contains(wanted))
    };
    match entry {
        Entry::File { path, .. } | Entry::Module { path, .. } => has(path),
        Entry::Handle {
            object_type, name, ..
        } => has(object_type) || has(name),
        Entry::Thread { tid, .. } => tid.to_string().contains(wanted),
    }
}

/// How many handles there are of each type: what a leak is made of.
fn types(entries: &[Entry]) -> BTreeMap<&str, usize> {
    let mut types = BTreeMap::new();
    for entry in entries {
        if let Entry::Handle { object_type, .. } = entry {
            *types
                .entry(object_type.as_deref().unwrap_or("unknown"))
                .or_default() += 1;
        }
    }
    types
}

fn hex(value: impl std::fmt::UpperHex) -> String {
    format!("0x{value:X}")
}

fn row(entry: &Entry) -> Value {
    match entry {
        Entry::File {
            value,
            path,
            access,
        } => json!({"path": path, "handle": hex(*value), "access": access.map(hex)}),
        Entry::Handle {
            value,
            object_type,
            name,
            access,
        } => json!({
            "handle": hex(*value),
            "type": object_type,
            "name": name,
            "access": hex(*access),
        }),
        Entry::Module { base, size, path } => json!({
            "path": path,
            "base": hex(*base),
            "sizeKiB": size.map(|size| kib(size.into())),
        }),
        Entry::Thread {
            tid,
            start,
            priority,
            state,
            wait_reason,
            cpu_ms,
            switches,
        } => json!({
            "tid": tid,
            "startAddress": hex(*start),
            "priority": priority,
            "state": thread_state(*state),
            "waitReason": (*state == WAITING).then(|| wait(*wait_reason)),
            "cpuTimeSeconds": round1(*cpu_ms as f64 / 1000.),
            "contextSwitches": switches,
        }),
    }
}

const WAITING: u32 = 5;

/// `KTHREAD_STATE` by name; a number this does not know stays one.
fn thread_state(state: u32) -> Value {
    const NAMES: [&str; 10] = [
        "initialized",
        "ready",
        "running",
        "standby",
        "terminated",
        "waiting",
        "transition",
        "deferredReady",
        "gateWait",
        "waitingForProcessInSwap",
    ];
    named(&NAMES, state)
}

/// `KWAIT_REASON` (wdm.h) by name. Those a driver waits for have the same
/// names with `Wr` before them.
fn wait(reason: u32) -> Value {
    const NAMES: [&str; 39] = [
        "Executive",
        "FreePage",
        "PageIn",
        "PoolAllocation",
        "DelayExecution",
        "Suspended",
        "UserRequest",
        "WrExecutive",
        "WrFreePage",
        "WrPageIn",
        "WrPoolAllocation",
        "WrDelayExecution",
        "WrSuspended",
        "WrUserRequest",
        "WrEventPair",
        "WrQueue",
        "WrLpcReceive",
        "WrLpcReply",
        "WrVirtualMemory",
        "WrPageOut",
        "WrRendezvous",
        "WrKeyedEvent",
        "WrTerminated",
        "WrProcessInSwap",
        "WrCpuRateControl",
        "WrCalloutStack",
        "WrKernel",
        "WrResource",
        "WrPushLock",
        "WrMutex",
        "WrQuantumEnd",
        "WrDispatchInt",
        "WrPreempted",
        "WrYieldExecution",
        "WrFastMutex",
        "WrGuardedMutex",
        "WrRundown",
        "WrAlertByThreadId",
        "WrDeferredPreempt",
    ];
    named(&NAMES, reason)
}

fn named(names: &[&str], value: u32) -> Value {
    names
        .get(value as usize)
        .map_or_else(|| json!(value), |name| json!(name))
}

/// Why `paths` cannot be looked up, told to the model; the bridge and the
/// instance both ask.
pub(crate) fn check_paths(paths: &[String]) -> Result<(), &'static str> {
    if !(1..=MAX_PATHS).contains(&paths.len()) {
        return Err("Name one to twenty files or folders.");
    }
    let usable = |path: &String| {
        let path = Path::new(path);
        // On a drive alone. Looking at a path on a server signs in there, so
        // that a text the model read could have it contact any computer; and
        // `\\.\` names devices, which hold no files of their own.
        path.is_absolute()
            && matches!(
                path.components().next(),
                Some(Component::Prefix(prefix))
                    if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            )
    };
    if paths.iter().all(usable) {
        Ok(())
    } else {
        Err(
            "Each path is the full path of a file or folder on a drive, e.g. C:\\Data\\report.docx.",
        )
    }
}

pub(super) fn file_users(sources: &dyn Sources, paths: &[String]) -> Result<Value, Refused> {
    check_paths(paths).map_err(invalid)?;
    let report = sources.lockers(paths.to_vec()).map_err(|error| {
        unavailable(match error {
            Some(ActionError::NotFound) => {
                "There is no such file or folder, or Argus may not see it."
            }
            Some(ActionError::AccessDenied) => "Windows does not let Argus read this.",
            _ => "Which processes use it could not be read.",
        })
    })?;
    let snapshot = sources.snapshot();
    let time = Times(sources);
    let users: Vec<Value> = report
        .lockers
        .iter()
        .map(|user| {
            let listed = snapshot.as_ref().and_then(|snapshot| {
                snapshot
                    .processes
                    .iter()
                    .find(|p| p.pid == user.pid && p.create_time == user.create_time)
            });
            json!({
                "pid": user.pid,
                "name": listed.map_or(user.app_name.as_str(), |p| &p.name),
                "description": listed.and_then(|p| p.description.as_deref()),
                "startedAt": (user.create_time.0 > 0).then(|| time.at(user.create_time.0)),
                "service": user.service,
                "openHandles": user.handle_count,
                "examplePath": user.handle_path,
            })
        })
        .collect();
    let handles = report.handles.as_ref();
    Ok(json!({
        "processes": users,
        "filesChecked": report.files_checked,
        "filesNotChecked": report.unchecked,
        // Processes that could not be read may hold it too.
        "incomplete": report.truncated
            || report.unchecked > 0
            || report.restart_error.is_some()
            || handles.is_none_or(|h| h.incomplete()),
        "processesNotReadable": handles.map(|h| h.denied_processes),
    }))
}
