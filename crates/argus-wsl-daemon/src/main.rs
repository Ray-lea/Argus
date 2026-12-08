//! Argus WSL daemon: line-delimited JSON probe over stdin/stdout.

mod actions;
mod json;
mod procfs;
mod services;

use std::io::{self, BufRead, Write};

/// The Argus version this daemon shipped with, set by `scripts/build.mjs`.
const VERSION: &str = match option_env!("ARGUS_WSL_DAEMON_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("{VERSION}");
        return;
    }
    if args.iter().any(|a| a == "--once-processes") {
        let mut reader = procfs::ProcReader::new();
        let mut out = String::with_capacity(16 * 1024);
        reader.sample_json(&mut out);
        println!("{out}");
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "--once-services") {
        let probe = args.get(pos + 1).map(String::as_str).unwrap_or("systemd");
        let mut out = String::with_capacity(8 * 1024);
        services::probe_services_json(probe, &mut out);
        println!("{out}");
        return;
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut writer = io::BufWriter::new(stdout.lock());
    let mut reader = procfs::ProcReader::new();
    let mut response = String::with_capacity(16 * 1024);

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        response.clear();
        let cmd = json::get_str(trimmed, "cmd");
        match cmd.as_deref() {
            Some("ping") => {
                response.push_str("{\"ok\":true,\"version\":");
                json::push_str(&mut response, VERSION);
                response.push('}');
            }
            Some("processes") => {
                reader.sample_json(&mut response);
            }
            Some("services") => {
                let probe = json::get_str(trimmed, "probe");
                services::probe_services_json(probe.as_deref().unwrap_or("systemd"), &mut response);
            }
            Some("signal") => {
                let res = match (
                    json::get_u64(trimmed, "pid"),
                    json::get_u64(trimmed, "starttime"),
                    json::get_str(trimmed, "sig"),
                ) {
                    (Some(pid), Some(start), Some(sig)) => {
                        actions::signal_process(pid as u32, start, &sig).map_err(str::to_owned)
                    }
                    _ => Err("invalidRequest".into()),
                };
                write_action_result(&mut response, res);
            }
            Some("service_action") => {
                let res = match (
                    json::get_str(trimmed, "probe"),
                    json::get_str(trimmed, "name"),
                    json::get_str(trimmed, "action"),
                ) {
                    (Some(probe), Some(name), Some(action)) => {
                        actions::control_service(&probe, &name, &action)
                    }
                    _ => Err("invalidRequest".into()),
                };
                write_action_result(&mut response, res);
            }
            Some("quit") => {
                let _ = writeln!(writer, "{{\"ok\":true}}");
                let _ = writer.flush();
                break;
            }
            _ => {
                response.push_str("{\"ok\":false,\"error\":\"unknownCommand\"}");
            }
        }
        if writeln!(writer, "{response}").is_err() || writer.flush().is_err() {
            break;
        }
    }
}

fn write_action_result(out: &mut String, res: Result<(), String>) {
    match res {
        Ok(()) => out.push_str("{\"ok\":true}"),
        Err(code) => {
            out.push_str("{\"ok\":false,\"error\":");
            json::push_str(out, &code);
            out.push('}');
        }
    }
}
