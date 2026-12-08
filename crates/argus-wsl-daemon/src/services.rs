//! Probes Linux services according to the user-selected backend:
//! `systemd`, `sysv`, `openrc`, or `disabled`.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::json;

const SYSV_TIMEOUT: Duration = Duration::from_millis(800);
/// Longest all the SysV status scripts take together: within the 15 s the
/// Windows side waits for a service list.
const SYSV_DEADLINE: Duration = Duration::from_secs(10);

pub struct ServiceRow {
    pub name: String,
    pub display_name: String,
    pub description: Option<String>,
    /// `running` | `stopped` | `failed` | `unknown`
    pub state: &'static str,
    /// `enabled` | `disabled` | `static` | `masked` | `manual` | `unknown`
    pub start_type: &'static str,
    pub pid: u32,
}

pub fn probe_services_json(probe: &str, out: &mut String) {
    let (backend, rows) = match probe {
        "systemd" => ("systemd", probe_systemd()),
        "sysv" => ("sysv", probe_sysv()),
        "openrc" => ("openrc", probe_openrc()),
        "disabled" => ("disabled", Vec::new()),
        _ => ("systemd", probe_systemd()),
    };
    out.push_str("{\"ok\":true,\"probe\":");
    json::push_str(out, backend);
    out.push_str(",\"services\":[");
    // Only what `actions::control_service` accepts is listed, so the list
    // never offers a service whose every action would be refused.
    let rows = rows
        .iter()
        .filter(|row| valid_service_name(backend, &row.name));
    for (idx, row) in rows.enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        json::push_str(out, &row.name);
        out.push_str(",\"displayName\":");
        json::push_str(out, &row.display_name);
        out.push_str(",\"description\":");
        json::push_opt_str(out, row.description.as_deref());
        out.push_str(",\"state\":");
        json::push_str(out, row.state);
        out.push_str(",\"startType\":");
        json::push_str(out, row.start_type);
        let _ = write!(out, ",\"pid\":{}}}", row.pid);
    }
    out.push_str("]}");
}

/// The name a service is listed and controlled by, per backend: the list
/// (`probe_services_json`) and the actions (`actions::control_service`) share
/// this contract.
pub fn valid_service_name(probe: &str, name: &str) -> bool {
    if name.is_empty() || name.len() > 255 || name.starts_with('-') || name.contains("..") {
        return false;
    }
    match probe {
        // A script directly in /etc/init.d, run by its path without a shell:
        // any file name that stays in that directory.
        "sysv" => !name.starts_with('.') && !name.chars().any(|c| c == '/' || c.is_control()),
        // systemd's unit name characters; OpenRC names pass as an argument.
        _ => name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'_' | b'-' | b':' | b'\\')
        }),
    }
}

/// The standard output of `systemctl` with `args`, when it succeeded.
fn systemctl(args: &[&str]) -> Option<String> {
    let output = Command::new("systemctl")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The service units named in the first column of a `systemctl list-units`
/// or `list-unit-files` table. Templates (`name@.service`) are not units.
fn listed_units(table: &str) -> impl Iterator<Item = &str> {
    table
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|unit| unit.ends_with(".service") && !unit.ends_with("@.service"))
}

fn probe_systemd() -> Vec<ServiceRow> {
    if !Path::new("/run/systemd/system").exists() {
        return Vec::new();
    }
    // Installed unit files that systemd has not loaded (disabled services
    // that never ran) are in no unit list, and loaded or transient units may
    // have no unit file: the names of both are queried together.
    const LIST: [&str; 4] = ["--type=service", "--all", "--no-legend", "--no-pager"];
    let loaded = systemctl(&[&["list-units", "--plain"][..], &LIST[..]].concat());
    let installed = systemctl(&[&["list-unit-files"][..], &LIST[..]].concat());
    let mut names: Vec<&str> = [&loaded, &installed]
        .into_iter()
        .flatten()
        .flat_map(|table| listed_units(table))
        .filter(|unit| valid_service_name("systemd", unit))
        .collect();
    names.sort_unstable();
    names.dedup();
    if names.is_empty() {
        return Vec::new();
    }
    // One block per unit, in a single invocation. No shell is involved.
    let mut args = vec![
        "show",
        "--no-pager",
        "--property=Id,LoadState,Description,ActiveState,SubState,UnitFileState,MainPID",
    ];
    args.extend(names);
    let Some(text) = systemctl(&args) else {
        return Vec::new();
    };
    let mut rows = parse_systemd_show(&text);
    rows.sort_by_cached_key(|row| row.name.to_lowercase());
    // An alias among the unit files describes the unit it names.
    rows.dedup_by(|a, b| a.name == b.name);
    rows
}

pub fn parse_systemd_show(text: &str) -> Vec<ServiceRow> {
    let mut out = Vec::new();
    let mut block: BTreeMap<&str, &str> = BTreeMap::new();
    let flush = |block: &mut BTreeMap<&str, &str>, out: &mut Vec<ServiceRow>| {
        let Some(id) = block.get("Id").copied().filter(|s| !s.is_empty()) else {
            block.clear();
            return;
        };
        if let Some(&load) = block.get("LoadState")
            && load != "loaded"
        {
            block.clear();
            return;
        }
        let active = block.get("ActiveState").copied().unwrap_or("");
        let sub = block.get("SubState").copied().unwrap_or("");
        let state = match (active, sub) {
            ("active", "running") | ("active", "exited") | ("reloading", _) => "running",
            ("failed", _) => "failed",
            ("activating", _) => "startPending",
            ("deactivating", _) => "stopPending",
            ("inactive", _) => "stopped",
            _ => "unknown",
        };
        let start_type = match block.get("UnitFileState").copied().unwrap_or("") {
            "enabled" | "enabled-runtime" => "enabled",
            "disabled" => "disabled",
            "static" | "indirect" => "static",
            "masked" | "masked-runtime" => "masked",
            _ => "unknown",
        };
        let pid = block
            .get("MainPID")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let description = block
            .get("Description")
            .copied()
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let display_name = id.strip_suffix(".service").unwrap_or(id).to_owned();
        out.push(ServiceRow {
            name: id.to_owned(),
            display_name,
            description,
            state,
            start_type,
            pid,
        });
        block.clear();
    };

    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut block, &mut out);
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            block.insert(k, v);
        }
    }
    flush(&mut block, &mut out);
    out
}

fn probe_sysv() -> Vec<ServiceRow> {
    let Ok(entries) = fs::read_dir("/etc/init.d") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        // A name no action accepts is not listed: its status script takes
        // none of the time the others share.
        if is_ignored_init_script(&name) || !valid_service_name("sysv", &name) {
            continue;
        }
        names.push(name);
    }
    names.sort_by_cached_key(|name| name.to_lowercase());

    // The scripts are asked one after another, and one that hangs takes its
    // whole timeout. Past the deadline the rest are listed with their state
    // unknown, rather than the caller giving up on the whole list.
    let deadline = Instant::now() + SYSV_DEADLINE;
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let left = deadline.saturating_duration_since(Instant::now());
        let state = if left.is_zero() {
            "unknown"
        } else {
            query_sysv_status(&name, left.min(SYSV_TIMEOUT))
        };
        out.push(ServiceRow {
            display_name: name.clone(),
            name,
            description: None,
            state,
            start_type: "manual",
            pid: 0,
        });
    }
    out
}

fn is_ignored_init_script(name: &str) -> bool {
    matches!(
        name,
        "README"
            | "skeleton"
            | "rc"
            | "rcS"
            | "functions"
            | "halt"
            | "reboot"
            | "single"
            | "killall"
    ) || name.starts_with('.')
        || name.ends_with(".dpkg-old")
        || name.ends_with(".dpkg-dist")
        || name.ends_with(".bak")
        || name.ends_with('~')
}

fn query_sysv_status(name: &str, timeout: Duration) -> &'static str {
    let script = format!("/etc/init.d/{name}");
    let Ok(mut child) = Command::new(&script)
        .arg("status")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return "unknown";
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return match status.code() {
                    Some(0) => "running",
                    // LSB: 1 and 2 mean the program died and left its pid or lock file.
                    Some(1 | 2) => "failed",
                    Some(3) => "stopped",
                    _ => "unknown",
                };
            }
            Ok(None) if start.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(15));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return "unknown";
            }
        }
    }
}

fn probe_openrc() -> Vec<ServiceRow> {
    let Ok(output) = Command::new("rc-status")
        .args(["-a", "--nocolor"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut rows = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Runlevel:") {
            continue;
        }
        let Some((left, right)) = trimmed.split_once('[') else {
            continue;
        };
        let name = left.trim();
        if name.is_empty() {
            continue;
        }
        let status_word = right.trim_end_matches(']').trim();
        let state = match status_word {
            "started" => "running",
            "stopped" => "stopped",
            "crashed" => "failed",
            _ => "unknown",
        };
        rows.push(ServiceRow {
            name: name.to_owned(),
            display_name: name.to_owned(),
            description: None,
            state,
            start_type: "enabled",
            pid: 0,
        });
    }
    rows.sort_by_cached_key(|row| row.name.to_lowercase());
    rows
}

#[cfg(test)]
mod tests {
    use super::{listed_units, parse_systemd_show, valid_service_name};

    #[test]
    fn listed_and_controlled_names_share_one_contract_per_backend() {
        for probe in ["systemd", "sysv", "openrc"] {
            assert!(valid_service_name(probe, "ssh.service"));
            assert!(!valid_service_name(probe, "../etc/passwd"));
            assert!(!valid_service_name(probe, "a/b"));
            assert!(!valid_service_name(probe, "-flag"));
            assert!(!valid_service_name(probe, ""));
        }
        assert!(valid_service_name("systemd", "user@1000.service"));
        assert!(!valid_service_name("systemd", "ssh;rm -rf /"));
        // An init script is run by its path: its file name needs no escaping.
        assert!(valid_service_name("sysv", "agent+helper"));
        assert!(!valid_service_name("openrc", "agent+helper"));
        assert!(!valid_service_name("sysv", ".hidden"));
    }

    #[test]
    fn unit_tables_give_service_units_without_templates() {
        let table = "\
ssh.service        loaded active running OpenBSD Secure Shell server
getty@.service     static   -
getty@tty1.service loaded active running Getty on tty1
dbus.socket        loaded active running D-Bus socket
";
        assert_eq!(
            listed_units(table).collect::<Vec<_>>(),
            ["ssh.service", "getty@tty1.service"]
        );
    }

    #[test]
    fn parses_systemd_show_blocks() {
        let sample = "\
Id=ssh.service
Description=OpenBSD Secure Shell server
ActiveState=active
SubState=running
UnitFileState=enabled
MainPID=412

Id=cron.service
Description=Regular background program processing daemon
ActiveState=inactive
SubState=dead
UnitFileState=disabled
MainPID=0
";
        let rows = parse_systemd_show(sample);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "ssh.service");
        assert_eq!(rows[0].display_name, "ssh");
        assert_eq!(rows[0].state, "running");
        assert_eq!(rows[0].start_type, "enabled");
        assert_eq!(rows[0].pid, 412);
        assert_eq!(rows[1].name, "cron.service");
        assert_eq!(rows[1].state, "stopped");
        assert_eq!(rows[1].start_type, "disabled");
    }

    #[test]
    fn skips_units_that_are_not_loaded() {
        let sample = "\
Id=ghost.service
LoadState=not-found
ActiveState=inactive
SubState=dead
MainPID=0

Id=dbus.service
LoadState=loaded
Description=D-Bus System Message Bus
ActiveState=active
SubState=running
UnitFileState=static
MainPID=88
";
        let rows = parse_systemd_show(sample);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "dbus.service");
        assert_eq!(rows[0].start_type, "static");
        assert_eq!(rows[0].pid, 88);
    }
}
