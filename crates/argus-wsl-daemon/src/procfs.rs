//! Reads Linux process metrics directly from `/proc`.

use std::collections::HashMap;
use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::json;

const MAX_CMDLINE_BYTES: usize = 4096;
/// Standard Linux user-space clock ticks per second (`USER_HZ`).
const CLK_TCK: u64 = 100;

pub struct ProcReader {
    page_size: u64,
    cpu_count: u32,
    users: HashMap<u32, String>,
    passwd_mtime: Option<SystemTime>,
}

impl ProcReader {
    pub fn new() -> Self {
        let page_size = detect_page_size();
        let cpu_count = std::thread::available_parallelism()
            .map(|n| n.get() as u32)
            .unwrap_or(1);
        let mut reader = Self {
            page_size,
            cpu_count,
            users: HashMap::new(),
            passwd_mtime: None,
        };
        reader.refresh_users();
        reader
    }

    fn refresh_users(&mut self) {
        let mtime = fs::metadata("/etc/passwd").and_then(|m| m.modified()).ok();
        if mtime.is_some() && mtime == self.passwd_mtime {
            return;
        }
        let Ok(text) = fs::read_to_string("/etc/passwd") else {
            return;
        };
        let mut map = HashMap::new();
        for line in text.lines() {
            let mut parts = line.split(':');
            let Some(name) = parts.next() else { continue };
            let _pw = parts.next();
            let Some(uid_str) = parts.next() else {
                continue;
            };
            if let Ok(uid) = uid_str.parse::<u32>() {
                map.insert(uid, name.to_owned());
            }
        }
        self.users = map;
        self.passwd_mtime = mtime;
    }

    /// Writes a JSON response frame containing all visible processes.
    pub fn sample_json(&mut self, out: &mut String) {
        self.refresh_users();
        let uptime_secs = read_uptime_secs().unwrap_or(0.0);
        let _ = write!(
            out,
            "{{\"ok\":true,\"uptimeSecs\":{uptime_secs:.3},\"clkTck\":{CLK_TCK},\"pageSize\":{},\"cpuCount\":{},\"processes\":[",
            self.page_size, self.cpu_count
        );

        let Ok(entries) = fs::read_dir("/proc") else {
            out.push_str("]}");
            return;
        };
        let mut first = true;
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Some(name_str) = file_name.to_str() else {
                continue;
            };
            let Ok(pid) = name_str.parse::<u32>() else {
                continue;
            };
            let proc_dir = entry.path();
            let Some(stat) = read_stat(&proc_dir) else {
                continue;
            };
            let (rss_bytes, shared_bytes) = read_statm(&proc_dir, self.page_size);
            let uid = read_uid(&proc_dir);
            let user = uid.and_then(|u| self.users.get(&u).map(String::as_str));
            let io = read_io(&proc_dir);
            let cmdline = read_cmdline(&proc_dir);
            let exe = fs::read_link(proc_dir.join("exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned());
            let fd_count = fs::read_dir(proc_dir.join("fd"))
                .ok()
                .map(|rd| rd.count() as u64);
            let unit = read_systemd_unit(&proc_dir);

            if !first {
                out.push(',');
            }
            first = false;

            let _ = write!(
                out,
                "{{\"pid\":{pid},\"ppid\":{},\"starttime\":{},\"state\":",
                stat.ppid, stat.starttime
            );
            let mut state_buf = [0u8; 4];
            let state_str = stat.state.encode_utf8(&mut state_buf);
            json::push_str(out, state_str);
            out.push_str(",\"name\":");
            json::push_str(out, &stat.comm);
            out.push_str(",\"cmdline\":");
            json::push_opt_str(out, cmdline.as_deref());
            out.push_str(",\"exe\":");
            json::push_opt_str(out, exe.as_deref());
            out.push_str(",\"uid\":");
            json::push_opt_u64(out, uid.map(u64::from));
            out.push_str(",\"user\":");
            json::push_opt_str(out, user);
            let _ = write!(
                out,
                ",\"threads\":{},\"utime\":{},\"stime\":{},\"rssBytes\":{rss_bytes},\"sharedBytes\":{shared_bytes},\"ioRchar\":",
                stat.threads, stat.utime, stat.stime
            );
            json::push_opt_u64(out, io.rchar);
            out.push_str(",\"ioWchar\":");
            json::push_opt_u64(out, io.wchar);
            out.push_str(",\"diskReadBytes\":");
            json::push_opt_u64(out, io.read_bytes);
            out.push_str(",\"diskWriteBytes\":");
            json::push_opt_u64(out, io.write_bytes);
            out.push_str(",\"fdCount\":");
            json::push_opt_u64(out, fd_count);
            out.push_str(",\"unit\":");
            json::push_opt_str(out, unit.as_deref());
            out.push('}');
        }
        out.push_str("]}");
    }
}

pub struct StatFields {
    pub comm: String,
    pub state: char,
    pub ppid: u32,
    pub utime: u64,
    pub stime: u64,
    pub threads: u32,
    pub starttime: u64,
}

pub fn read_stat(proc_dir: &Path) -> Option<StatFields> {
    let raw = fs::read_to_string(proc_dir.join("stat")).ok()?;
    parse_stat(&raw)
}

pub fn parse_stat(raw: &str) -> Option<StatFields> {
    let open = raw.find('(')?;
    let close = raw.rfind(')')?;
    if close <= open {
        return None;
    }
    let comm = raw[open + 1..close].to_owned();
    let rest = raw.get(close + 2..)?;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // Fields after ')': index 0 is state (field 3), 1 is ppid (field 4),
    // 11 is utime (field 14), 12 is stime (field 15), 17 is num_threads (field 20),
    // 19 is starttime (field 22).
    if fields.len() < 20 {
        return None;
    }
    let state = fields[0].chars().next().unwrap_or('?');
    let ppid = fields[1].parse().ok()?;
    let utime = fields[11].parse().ok()?;
    let stime = fields[12].parse().ok()?;
    let threads = fields[17].parse().unwrap_or(1);
    let starttime = fields[19].parse().ok()?;
    Some(StatFields {
        comm,
        state,
        ppid,
        utime,
        stime,
        threads,
        starttime,
    })
}

fn read_statm(proc_dir: &Path, page_size: u64) -> (u64, u64) {
    let Ok(raw) = fs::read_to_string(proc_dir.join("statm")) else {
        return (0, 0);
    };
    let mut parts = raw.split_whitespace();
    let _size = parts.next();
    let rss = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    let shared = parts
        .next()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    (
        rss.saturating_mul(page_size),
        shared.saturating_mul(page_size),
    )
}

fn read_uid(proc_dir: &Path) -> Option<u32> {
    let raw = fs::read_to_string(proc_dir.join("status")).ok()?;
    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            return rest.split_whitespace().next()?.parse().ok();
        }
    }
    None
}

#[derive(Default)]
struct IoCounters {
    rchar: Option<u64>,
    wchar: Option<u64>,
    read_bytes: Option<u64>,
    write_bytes: Option<u64>,
}

fn read_io(proc_dir: &Path) -> IoCounters {
    let Ok(raw) = fs::read_to_string(proc_dir.join("io")) else {
        return IoCounters::default();
    };
    let mut out = IoCounters::default();
    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let Ok(val) = v.trim().parse::<u64>() else {
            continue;
        };
        match k {
            "rchar" => out.rchar = Some(val),
            "wchar" => out.wchar = Some(val),
            "read_bytes" => out.read_bytes = Some(val),
            "write_bytes" => out.write_bytes = Some(val),
            _ => {}
        }
    }
    out
}

fn read_cmdline(proc_dir: &Path) -> Option<String> {
    let bytes = fs::read(proc_dir.join("cmdline")).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let slice = &bytes[..bytes.len().min(MAX_CMDLINE_BYTES)];
    let mut out = String::new();
    for part in slice.split(|&b| b == 0) {
        if part.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&String::from_utf8_lossy(part));
    }
    (!out.is_empty()).then_some(out)
}

fn read_systemd_unit(proc_dir: &Path) -> Option<String> {
    let raw = fs::read_to_string(proc_dir.join("cgroup")).ok()?;
    for line in raw.lines() {
        for segment in line.split('/') {
            if segment.ends_with(".service") {
                return Some(segment.to_owned());
            }
        }
    }
    None
}

fn read_uptime_secs() -> Option<f64> {
    let raw = fs::read_to_string("/proc/uptime").ok()?;
    raw.split_whitespace().next()?.parse().ok()
}

fn detect_page_size() -> u64 {
    // Parse AT_PAGESZ (type 6) from /proc/self/auxv without requiring libc.
    if let Ok(bytes) = fs::read("/proc/self/auxv") {
        let word = std::mem::size_of::<usize>();
        let pair = word * 2;
        for chunk in bytes.chunks_exact(pair) {
            let key = if word == 8 {
                u64::from_ne_bytes(chunk[..8].try_into().unwrap())
            } else {
                u32::from_ne_bytes(chunk[..4].try_into().unwrap()) as u64
            };
            let val = if word == 8 {
                u64::from_ne_bytes(chunk[8..16].try_into().unwrap())
            } else {
                u32::from_ne_bytes(chunk[4..8].try_into().unwrap()) as u64
            };
            if key == 6 && val > 0 {
                return val;
            }
            if key == 0 {
                break;
            }
        }
    }
    4096
}

#[cfg(test)]
mod tests {
    use super::parse_stat;

    #[test]
    fn parses_comm_with_spaces_and_parentheses() {
        let sample = "42 (my (app) v2) S 1 42 42 0 -1 4194304 10 0 0 0 120 35 0 0 20 0 4 0 987654 10000 500 18446744073709551615";
        let stat = parse_stat(sample).unwrap();
        assert_eq!(stat.comm, "my (app) v2");
        assert_eq!(stat.state, 'S');
        assert_eq!(stat.ppid, 1);
        assert_eq!(stat.utime, 120);
        assert_eq!(stat.stime, 35);
        assert_eq!(stat.threads, 4);
        assert_eq!(stat.starttime, 987654);
    }
}
