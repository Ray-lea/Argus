//! Browser and multi-process subprocess descriptions.
//!
//! Combines two standard-user sources:
//! 1. Windows `Work Unit` performance counters (PerfLib V2, CounterSet
//!    `{DD36A036-C923-4794-B696-70577630B5CF}`), which browsers such as
//!    Microsoft Edge and WebView2 publish with live tab titles, extension
//!    names, subframes, service workers, and utility service names.
//! 2. Command-line role parsing for Chromium- and Gecko-based browsers
//!    when no live Work Unit is published for a subprocess.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// One logical task running inside a host process, as reported by the
/// Windows `Work Unit` performance counter set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkUnit {
    pub kind: u32,
    pub title: Arc<str>,
}

/// Fallback subprocess role inferred from Chromium/Gecko command-line flags
/// when no live Work Unit is published for the process.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SubprocessRole {
    Browser,
    Renderer,
    Extension,
    Gpu,
    Network,
    Storage,
    Audio,
    Media,
    Utility,
    Crashpad,
    Plugin,
    #[default]
    Unknown,
}

impl SubprocessRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Renderer => "renderer",
            Self::Extension => "extension",
            Self::Gpu => "gpu",
            Self::Network => "network",
            Self::Storage => "storage",
            Self::Audio => "audio",
            Self::Media => "media",
            Self::Utility => "utility",
            Self::Crashpad => "crashpad",
            Self::Plugin => "plugin",
            Self::Unknown => "unknown",
        }
    }
}

/// Subprocess description attached to a `ProcessRow`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SubprocessInfo {
    /// Live Work Units running in this process, primary task first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub work_units: Vec<WorkUnit>,
    /// Fallback subprocess role from command-line arguments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<SubprocessRole>,
}

impl SubprocessInfo {
    pub fn is_empty(&self) -> bool {
        self.work_units.is_empty() && matches!(self.role, None | Some(SubprocessRole::Unknown))
    }

    /// True when this process only represents the main browser host process
    /// (as opposed to a tab, extension, utility, GPU, or other child task).
    pub fn is_browser_host(&self) -> bool {
        if !self.work_units.is_empty() {
            return self.work_units.iter().all(|u| u.kind == KIND_BROWSER);
        }
        self.role == Some(SubprocessRole::Browser)
    }
}

/// Browser / WebView2 Work Unit kind range (`EdgeChromiumWorkUnitSubMonitor`
/// and `WebView2WorkUnitSubMonitor` in Windows Task Manager). Non-browser
/// providers such as Defender (`2001`) use values outside this range and emit
/// internal identifiers rather than user-facing task descriptions.
pub const KIND_BROWSER: u32 = 1000;

#[cfg(any(windows, test))]
mod parse {
    use std::collections::HashMap;
    use std::sync::Arc;

    use super::WorkUnit;

    const KIND_MIN_BROWSER: u32 = 1000;
    const KIND_MAX_BROWSER_EXCL: u32 = 2000;

    /// Display priority when multiple Work Units share a single host process:
    /// user-visible tabs and extensions lead over subframes and background workers.
    fn kind_priority(kind: u32) -> u8 {
        match kind {
            1005 => 0, // Tab / WebView2 page
            1001 => 1, // Extension
            1000 => 2, // Browser / WebView2 Manager
            1021 => 3, // GPU Process
            1019 => 4, // Utility
            1017 => 5, // Service Worker
            1015 => 6, // Dedicated Worker
            1012 => 7, // Prerender
            1013 => 8, // Spare Renderer
            1023 => 9, // Subframe
            _ => 10,
        }
    }

    /// One parsed `Work Unit` instance before grouping by host PID.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct ParsedUnit {
        unique_id: u32,
        host_pid: u32,
        owner_pid: u32,
        kind: u32,
        title: String,
    }

    /// Parses a Work Unit performance counter instance name of the form
    /// `WorkUnit|<uniqueId>|<hostPid>|<kind>|<title>`.
    pub(super) fn parse_instance_name(name: &str) -> Option<(u32, u32, u32, String)> {
        let mut parts = name.splitn(5, '|');
        if parts.next()? != "WorkUnit" {
            return None;
        }
        let unique_id = parts.next()?.parse::<u32>().ok()?;
        let instance_pid = parts.next()?.parse::<u32>().ok()?;
        let kind = parts.next()?.parse::<u32>().ok()?;
        if !(KIND_MIN_BROWSER..KIND_MAX_BROWSER_EXCL).contains(&kind) {
            return None;
        }
        let title = sanitize_title(parts.next()?);
        if title.is_empty() {
            return None;
        }
        Some((unique_id, instance_pid, kind, title))
    }

    fn sanitize_title(raw: &str) -> String {
        let mut out = String::with_capacity(raw.len().min(256));
        let mut prev_space = false;
        for ch in raw.chars() {
            let ch = if ch.is_control() { ' ' } else { ch };
            if ch.is_whitespace() {
                if !out.is_empty() && !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(ch);
                prev_space = false;
            }
            if out.len() >= 256 {
                break;
            }
        }
        while out.ends_with(' ') {
            out.pop();
        }
        out
    }

    /// Grouped Work Units for one host PID from a single counter read.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub(crate) struct HostWorkUnits {
        pub(crate) owner_pid: u32,
        pub(crate) units: Vec<WorkUnit>,
    }

    /// Counter IDs defined by the Windows `Work Unit` counter set.
    pub(super) const COUNTER_APP_OWNER_PID: u32 = 1;
    pub(super) const COUNTER_HOST_PID: u32 = 2;
    /// `PerfCounterDataType::PERF_COUNTERSET`.
    pub(super) const PERF_TYPE_COUNTERSET: u32 = 6;
    /// `PERF_DATA_HEADER` fixed byte length (Windows SDK `perflib.h`).
    pub(super) const PERF_DATA_HEADER_SIZE: usize = 48;
    /// `PERF_COUNTER_HEADER` fixed byte length.
    pub(super) const PERF_COUNTER_HEADER_SIZE: usize = 16;

    fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
        let slice = bytes.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_ne_bytes(slice.try_into().ok()?))
    }

    fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
        let slice = bytes.get(offset..offset.checked_add(8)?)?;
        Some(u64::from_ne_bytes(slice.try_into().ok()?))
    }

    /// Decodes a raw `PERF_DATA_HEADER` block returned by `PerfQueryCounterData`
    /// for the `Work Unit` counter set into host-PID groups.
    pub(super) fn parse_perf_block(raw: &[u8]) -> HashMap<u32, HostWorkUnits> {
        let mut grouped: HashMap<u32, Vec<ParsedUnit>> = HashMap::new();
        let Some(total_size) = read_u32(raw, 0).map(|n| n as usize) else {
            return HashMap::new();
        };
        let Some(num_counters) = read_u32(raw, 4) else {
            return HashMap::new();
        };
        let limit = total_size.min(raw.len());
        if limit < PERF_DATA_HEADER_SIZE {
            return HashMap::new();
        }

        let mut offset = PERF_DATA_HEADER_SIZE;
        for _ in 0..num_counters {
            let Some(c_end) = offset.checked_add(PERF_COUNTER_HEADER_SIZE) else {
                break;
            };
            if c_end > limit {
                break;
            }
            let c_status = read_u32(raw, offset).unwrap_or(1);
            let c_type = read_u32(raw, offset + 4).unwrap_or(0);
            let c_size = read_u32(raw, offset + 8).unwrap_or(0) as usize;
            let Some(next_counter) = offset.checked_add(c_size) else {
                break;
            };
            if c_size < PERF_COUNTER_HEADER_SIZE || next_counter > limit {
                break;
            }
            if c_status == 0 && c_type == PERF_TYPE_COUNTERSET {
                parse_counterset_block(&raw[c_end..next_counter], &mut grouped);
            }
            offset = next_counter;
        }

        let mut out = HashMap::with_capacity(grouped.len());
        for (host_pid, mut list) in grouped {
            list.sort_by_key(|u| (kind_priority(u.kind), u.unique_id));
            let owner_pid = list.first().map_or(0, |u| u.owner_pid);
            let mut units: Vec<WorkUnit> = Vec::with_capacity(list.len());
            for item in list {
                if !units
                    .iter()
                    .any(|existing| existing.title.as_ref() == item.title)
                {
                    units.push(WorkUnit {
                        kind: item.kind,
                        title: Arc::from(item.title),
                    });
                }
            }
            if !units.is_empty() {
                out.insert(host_pid, HostWorkUnits { owner_pid, units });
            }
        }
        out
    }

    fn parse_counterset_block(block: &[u8], grouped: &mut HashMap<u32, Vec<ParsedUnit>>) {
        // PERF_MULTI_COUNTERS: dwSize (4), dwCounters (4), CounterIds[dwCounters]
        let Some(mc_size) = read_u32(block, 0).map(|n| n as usize) else {
            return;
        };
        let Some(mc_count) = read_u32(block, 4).map(|n| n as usize) else {
            return;
        };
        let Some(cids_end) = 8usize.checked_add(mc_count.saturating_mul(4)) else {
            return;
        };
        if mc_size < cids_end || mc_size > block.len() {
            return;
        }
        let mut counter_ids = Vec::with_capacity(mc_count.min(16));
        for i in 0..mc_count {
            let Some(cid) = read_u32(block, 8 + i * 4) else {
                return;
            };
            counter_ids.push(cid);
        }

        // PERF_MULTI_INSTANCES: dwTotalSize (4), dwInstances (4)
        let mi_off = mc_size;
        let Some(mi_size) = read_u32(block, mi_off).map(|n| n as usize) else {
            return;
        };
        let Some(mi_count) = read_u32(block, mi_off + 4).map(|n| n as usize) else {
            return;
        };
        let Some(mi_end) = mi_off.checked_add(mi_size) else {
            return;
        };
        if mi_size < 8 || mi_end > block.len() {
            return;
        }

        let mut ioff = mi_off + 8;
        let mut name_buf = String::with_capacity(128);
        for _ in 0..mi_count {
            let Some(ih_size) = read_u32(block, ioff).map(|n| n as usize) else {
                break;
            };
            if ih_size < 8 {
                break;
            }
            let Some(data_off) = ioff.checked_add(ih_size) else {
                break;
            };
            if data_off > mi_end {
                break;
            }
            decode_utf16_nul(&block[ioff + 8..data_off], &mut name_buf);

            let mut doff = data_off;
            let mut host_pid = 0u32;
            let mut owner_pid = 0u32;
            let mut ok = true;
            for &cid in &counter_ids {
                let Some(d_size) = read_u32(block, doff).map(|n| n as usize) else {
                    ok = false;
                    break;
                };
                let Some(b_size) = read_u32(block, doff + 4).map(|n| n as usize) else {
                    ok = false;
                    break;
                };
                let Some(next_doff) = doff.checked_add(b_size) else {
                    ok = false;
                    break;
                };
                if b_size < 8 || next_doff > mi_end || 8usize.saturating_add(d_size) > b_size {
                    ok = false;
                    break;
                }
                let val = match d_size {
                    4 => read_u32(block, doff + 8).unwrap_or(0),
                    8 => read_u64(block, doff + 8).unwrap_or(0) as u32,
                    _ => 0,
                };
                if cid == COUNTER_APP_OWNER_PID {
                    owner_pid = val;
                } else if cid == COUNTER_HOST_PID {
                    host_pid = val;
                }
                doff = next_doff;
            }
            if !ok {
                break;
            }
            ioff = doff;

            if let Some((unique_id, instance_pid, kind, title)) = parse_instance_name(&name_buf) {
                let resolved_host = if host_pid != 0 {
                    host_pid
                } else {
                    instance_pid
                };
                if resolved_host != 0 {
                    grouped.entry(resolved_host).or_default().push(ParsedUnit {
                        unique_id,
                        host_pid: resolved_host,
                        owner_pid,
                        kind,
                        title,
                    });
                }
            }
        }
    }

    fn decode_utf16_nul(bytes: &[u8], out: &mut String) {
        out.clear();
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_ne_bytes(pair))
            .take_while(|&u| u != 0);
        out.extend(char::decode_utf16(units).map(|r| r.unwrap_or('\u{FFFD}')));
    }
}

#[cfg(any(windows, test))]
use parse::{HostWorkUnits, parse_perf_block};

/// Parses a Chromium- or Gecko-based subprocess role from its command line.
/// Returns `None` for non-browser processes and main browser processes
/// (the latter are inferred when they own same-name subprocesses).
pub fn parse_role(command_line: &str) -> Option<SubprocessRole> {
    let args = split_command_line(command_line);
    if args.len() <= 1 {
        return None;
    }

    // Chromium switches appear before `--`.
    let before_sep = args.iter().skip(1).take_while(|a| a.as_str() != "--");
    let mut proc_type: Option<&str> = None;
    let mut utility_sub_type: Option<&str> = None;
    let mut extension_process = false;
    let mut has_contentproc = false;
    let mut duplicate_type = false;

    for arg in before_sep {
        if let Some(value) = arg.strip_prefix("--type=") {
            match proc_type {
                None => proc_type = Some(value),
                Some(prev) if prev != value => duplicate_type = true,
                _ => {}
            }
        } else if let Some(value) = arg.strip_prefix("--utility-sub-type=") {
            utility_sub_type = Some(value);
        } else if arg == "--extension-process" {
            extension_process = true;
        } else if arg == "-contentproc" {
            has_contentproc = true;
        }
    }

    if !duplicate_type && let Some(kind) = proc_type {
        return Some(match kind {
            "renderer" if extension_process => SubprocessRole::Extension,
            "renderer" => SubprocessRole::Renderer,
            "gpu-process" => SubprocessRole::Gpu,
            "crashpad-handler" => SubprocessRole::Crashpad,
            "ppapi" | "ppapi-broker" => SubprocessRole::Plugin,
            "utility" => match utility_sub_type {
                Some("network.mojom.NetworkService") => SubprocessRole::Network,
                Some("storage.mojom.StorageService") => SubprocessRole::Storage,
                Some("audio.mojom.AudioService") => SubprocessRole::Audio,
                Some(sub)
                    if sub.starts_with("media.mojom.")
                        || sub.starts_with("video_capture.mojom.") =>
                {
                    SubprocessRole::Media
                }
                _ => SubprocessRole::Utility,
            },
            _ => return None,
        });
    }

    if has_contentproc {
        // Gecko child processes pass `-contentproc` and place the process type
        // as the final argument (`tab`, `gpu`, `socket`, `rdd`, `utility`, `gmplugin`).
        return match args.last().map(String::as_str) {
            Some("tab") => Some(SubprocessRole::Renderer),
            Some("gpu") => Some(SubprocessRole::Gpu),
            Some("socket") => Some(SubprocessRole::Network),
            Some("rdd") => Some(SubprocessRole::Media),
            Some("utility") => Some(SubprocessRole::Utility),
            Some("gmplugin" | "plugin") => Some(SubprocessRole::Plugin),
            _ => None,
        };
    }

    None
}

/// Splits a Windows command line into arguments (enough to reliably extract
/// switches like `--type=...` and `-contentproc` across quoted paths).
fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut started = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            '\\' if in_quotes => {
                let mut slashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    slashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    for _ in 0..(slashes / 2) {
                        cur.push('\\');
                    }
                    if slashes % 2 == 1 {
                        chars.next();
                        cur.push('"');
                    }
                } else {
                    for _ in 0..slashes {
                        cur.push('\\');
                    }
                }
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if started {
                    args.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            c => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(cur);
    }
    args
}

#[cfg(windows)]
mod native {
    use std::collections::HashMap;
    use std::sync::mpsc::SyncSender;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{ERROR_NOT_ENOUGH_MEMORY, FILETIME, HANDLE};
    use windows::Win32::System::Performance::{
        PERF_COUNTER_IDENTIFIER, PERF_DATA_HEADER, PERF_WILDCARD_COUNTER, PerfAddCounters,
        PerfCloseQueryHandle, PerfOpenQueryHandle, PerfQueryCounterData,
    };
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    use windows::core::{GUID, PCWSTR};

    use super::{HostWorkUnits, parse_perf_block};
    use crate::identity::NtBirthTicks;
    use crate::util::{AlignedBuf, filetime_ticks};

    /// `{DD36A036-C923-4794-B696-70577630B5CF}`: Windows `Work Unit` counter set.
    const WORK_UNIT_GUID: GUID = GUID::from_u128(0xdd36a036_c923_4794_b696_70577630b5cf);

    const MIN_BUFFER_BYTES: usize = 64 * 1024;
    const MAX_BUFFER_BYTES: usize = 16 * 1024 * 1024;
    const SHRINK_WINDOW_READS: u8 = 16;
    /// Refresh cadence on the reader thread: close to the default 1 s tick
    /// while skipping redundant reads during rapid sampling bursts.
    const REFRESH: Duration = Duration::from_millis(950);

    /// Snapshot returned by the background `Work Unit` reader.
    #[derive(Debug, Clone)]
    pub(crate) struct WorkUnitReading {
        /// Wall-clock FILETIME captured right before `PerfQueryCounterData`.
        pub(crate) started_ticks: NtBirthTicks,
        /// Monotonic timestamp captured right before `PerfQueryCounterData`.
        pub(crate) started_at: Instant,
        pub(crate) by_host: HashMap<u32, HostWorkUnits>,
    }

    impl Default for WorkUnitReading {
        fn default() -> Self {
            Self {
                started_ticks: NtBirthTicks(0),
                started_at: Instant::now(),
                by_host: HashMap::new(),
            }
        }
    }

    struct PerfQuery {
        handle: HANDLE,
        buf: AlignedBuf,
    }

    // PerfLib V2 query handles are accessed exclusively from one thread at a time.
    unsafe impl Send for PerfQuery {}

    impl PerfQuery {
        fn open() -> Option<Self> {
            let mut handle = HANDLE::default();
            let status = unsafe { PerfOpenQueryHandle(PCWSTR::null(), &mut handle) };
            if status != 0 || handle.is_invalid() {
                return None;
            }
            // PERF_COUNTER_IDENTIFIER (40 bytes) + L"*\0" (4 bytes) padded to 8-byte alignment = 48 bytes.
            #[repr(C, align(8))]
            struct WildcardIdent {
                header: PERF_COUNTER_IDENTIFIER,
                instance: [u16; 4],
            }
            let mut ident = WildcardIdent {
                header: PERF_COUNTER_IDENTIFIER {
                    CounterSetGuid: WORK_UNIT_GUID,
                    Status: 0,
                    Size: size_of::<WildcardIdent>() as u32,
                    CounterId: PERF_WILDCARD_COUNTER,
                    InstanceId: 0xFFFF_FFFF,
                    Index: 0,
                    Reserved: 0,
                },
                instance: [b'*' as u16, 0, 0, 0],
            };
            let status = unsafe {
                PerfAddCounters(
                    handle,
                    &mut ident.header as *mut PERF_COUNTER_IDENTIFIER,
                    size_of::<WildcardIdent>() as u32,
                )
            };
            if status != 0 || ident.header.Status != 0 {
                unsafe {
                    let _ = PerfCloseQueryHandle(handle);
                }
                return None;
            }
            Some(Self {
                handle,
                buf: AlignedBuf::with_capacity(MIN_BUFFER_BYTES),
            })
        }

        fn read(&mut self) -> Option<WorkUnitReading> {
            let started_at = Instant::now();
            let ft: FILETIME = unsafe { GetSystemTimePreciseAsFileTime() };
            let started_ticks = NtBirthTicks(filetime_ticks(ft));

            for _ in 0..2 {
                let mut needed = 0u32;
                let cap = self.buf.len().min(u32::MAX as usize) as u32;
                let status = unsafe {
                    PerfQueryCounterData(
                        self.handle,
                        Some(self.buf.as_mut_ptr().cast::<PERF_DATA_HEADER>()),
                        cap,
                        &mut needed,
                    )
                };
                if status == 0 {
                    let actual = (needed as usize).min(self.buf.len());
                    let raw = unsafe { std::slice::from_raw_parts(self.buf.as_ptr(), actual) };
                    let by_host = parse_perf_block(raw);
                    // Allow sustained small reads to shrink a post-peak buffer.
                    if actual <= MAX_BUFFER_BYTES {
                        let _ = self.buf.try_fit_windowed(
                            actual.max(1),
                            MIN_BUFFER_BYTES,
                            SHRINK_WINDOW_READS,
                        );
                    }
                    return Some(WorkUnitReading {
                        started_ticks,
                        started_at,
                        by_host,
                    });
                }
                if status == ERROR_NOT_ENOUGH_MEMORY.0 {
                    let want = needed as usize;
                    if want == 0 || want > MAX_BUFFER_BYTES {
                        return None;
                    }
                    self.buf
                        .try_fit_windowed(want, MIN_BUFFER_BYTES, SHRINK_WINDOW_READS)?;
                    continue;
                }
                crate::diagnostics::warn("work unit perf query", status);
                return None;
            }
            None
        }
    }

    impl Drop for PerfQuery {
        fn drop(&mut self) {
            unsafe {
                let _ = PerfCloseQueryHandle(self.handle);
            }
        }
    }

    /// Non-blocking reader for Windows `Work Unit` performance counters.
    ///
    /// PerfLib V2 queries talk to registered user-mode providers and have no
    /// caller-controlled timeout, so after an initial startup read every
    /// refresh runs on a dedicated thread; sampling takes the latest snapshot
    /// without waiting.
    pub(crate) struct WorkUnitTracker {
        latest: Arc<Mutex<Arc<WorkUnitReading>>>,
        ask: Option<SyncSender<()>>,
        asked: Instant,
    }

    impl WorkUnitTracker {
        pub(crate) fn new() -> Self {
            let Some(mut query) = PerfQuery::open() else {
                return Self {
                    latest: Arc::new(Mutex::new(Arc::new(WorkUnitReading::default()))),
                    ask: None,
                    asked: Instant::now(),
                };
            };
            let first = query.read().unwrap_or_default();
            let latest = Arc::new(Mutex::new(Arc::new(first)));
            let (ask, asks) = std::sync::mpsc::sync_channel::<()>(1);
            let shared = latest.clone();
            let ask = std::thread::Builder::new()
                .name("argus-work-units".into())
                .spawn(move || {
                    for () in asks {
                        if let Some(reading) = query.read() {
                            let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            // Reuse unchanged `Arc<str>` titles when host units match.
                            let mut reading = reading;
                            for (pid, next) in &mut reading.by_host {
                                if let Some(prev) = guard.by_host.get(pid)
                                    && prev.units == next.units
                                {
                                    next.units = prev.units.clone();
                                }
                            }
                            *guard = Arc::new(reading);
                        }
                    }
                })
                .ok()
                .map(|_| ask);
            Self {
                latest,
                ask,
                asked: Instant::now(),
            }
        }

        /// Returns the latest reading and schedules a background refresh when
        /// `REFRESH` has elapsed and the window is not hidden in the background.
        pub(crate) fn sample(&mut self, background: bool) -> Arc<WorkUnitReading> {
            if !background && let Some(ask) = &self.ask {
                let now = Instant::now();
                if now.saturating_duration_since(self.asked) >= REFRESH {
                    let _ = ask.try_send(());
                    self.asked = now;
                }
            }
            self.latest
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }
}

#[cfg(windows)]
pub(crate) use native::WorkUnitTracker;

#[cfg(test)]
mod tests {
    use super::parse::{
        COUNTER_APP_OWNER_PID, COUNTER_HOST_PID, PERF_COUNTER_HEADER_SIZE, PERF_DATA_HEADER_SIZE,
        PERF_TYPE_COUNTERSET, parse_instance_name, parse_perf_block,
    };
    use super::*;

    #[test]
    fn parses_work_unit_instance_names_including_pipes_in_titles() {
        let parsed =
            parse_instance_name("WorkUnit|42|1234|1005|Tab: Issues | Ray-lea/Argus").unwrap();
        assert_eq!(parsed.0, 42);
        assert_eq!(parsed.1, 1234);
        assert_eq!(parsed.2, 1005);
        assert_eq!(parsed.3, "Tab: Issues | Ray-lea/Argus");

        // Control characters are collapsed to single spaces and trimmed.
        let cleaned = parse_instance_name("WorkUnit|7|99|1001|  Extension:\tMy\nAddon  ").unwrap();
        assert_eq!(cleaned.3, "Extension: My Addon");

        // Non-browser providers (e.g. Defender kind 2001) are excluded.
        assert!(parse_instance_name("WorkUnit|1|500|2001|Contoso.Internal.500").is_none());
        assert!(parse_instance_name("WorkUnit|1|500|1005|   ").is_none());
        assert!(parse_instance_name("Other|1|500|1005|Tab: Example").is_none());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_ne_bytes());
    }

    fn build_counterset_block(instances: &[(&str, u32, u32)]) -> Vec<u8> {
        let mut inst_bytes = Vec::new();
        for &(name, owner_pid, host_pid) in instances {
            let mut utf16: Vec<u16> = name.encode_utf16().collect();
            utf16.push(0);
            let mut name_bytes = Vec::with_capacity(utf16.len() * 2);
            for u in utf16 {
                name_bytes.extend_from_slice(&u.to_ne_bytes());
            }
            while (8 + name_bytes.len()) % 8 != 0 {
                name_bytes.push(0);
            }
            let ih_size = (8 + name_bytes.len()) as u32;
            push_u32(&mut inst_bytes, ih_size);
            push_u32(&mut inst_bytes, 1); // InstanceId
            inst_bytes.extend_from_slice(&name_bytes);

            // Counter 1: App Owner PID (PERF_COUNTER_DATA: dwDataSize=4, dwSize=16, val, pad)
            push_u32(&mut inst_bytes, 4);
            push_u32(&mut inst_bytes, 16);
            push_u32(&mut inst_bytes, owner_pid);
            push_u32(&mut inst_bytes, 0);

            // Counter 2: Host PID
            push_u32(&mut inst_bytes, 4);
            push_u32(&mut inst_bytes, 16);
            push_u32(&mut inst_bytes, host_pid);
            push_u32(&mut inst_bytes, 0);
        }

        // PERF_MULTI_COUNTERS: dwSize=16, dwCounters=2, ids=[1, 2]
        let mut cs = Vec::new();
        push_u32(&mut cs, 16);
        push_u32(&mut cs, 2);
        push_u32(&mut cs, COUNTER_APP_OWNER_PID);
        push_u32(&mut cs, COUNTER_HOST_PID);

        // PERF_MULTI_INSTANCES
        push_u32(&mut cs, (8 + inst_bytes.len()) as u32);
        push_u32(&mut cs, instances.len() as u32);
        cs.extend_from_slice(&inst_bytes);

        // PERF_COUNTER_HEADER
        let c_size = (PERF_COUNTER_HEADER_SIZE + cs.len()) as u32;
        let total_size = (PERF_DATA_HEADER_SIZE + c_size as usize) as u32;
        let mut raw = Vec::with_capacity(total_size as usize);
        push_u32(&mut raw, total_size);
        push_u32(&mut raw, 1); // dwNumCounters
        raw.resize(PERF_DATA_HEADER_SIZE, 0);
        push_u32(&mut raw, 0); // dwStatus
        push_u32(&mut raw, PERF_TYPE_COUNTERSET);
        push_u32(&mut raw, c_size);
        push_u32(&mut raw, 0);
        raw.extend_from_slice(&cs);
        raw
    }

    #[test]
    fn parses_perf_block_orders_primary_tasks_and_deduplicates() {
        let raw = build_counterset_block(&[
            (
                "WorkUnit|9|200|1023|Subframe: https://cdn.example/",
                100,
                200,
            ),
            ("WorkUnit|4|200|1005|Tab: Second Tab", 100, 200),
            ("WorkUnit|2|200|1005|Tab: First Tab", 100, 200),
            ("WorkUnit|5|200|1005|Tab: First Tab", 100, 200),
            ("WorkUnit|1|300|1019|Utility: Network Service", 100, 300),
            ("WorkUnit|1|400|2001|Contoso.Defender.400", 400, 400),
        ]);
        let parsed = parse_perf_block(&raw);
        assert_eq!(parsed.len(), 2);

        let renderer = &parsed[&200];
        assert_eq!(renderer.owner_pid, 100);
        let titles: Vec<&str> = renderer.units.iter().map(|u| u.title.as_ref()).collect();
        assert_eq!(
            titles,
            vec![
                "Tab: First Tab",
                "Tab: Second Tab",
                "Subframe: https://cdn.example/",
            ]
        );

        let utility = &parsed[&300];
        assert_eq!(utility.units.len(), 1);
        assert_eq!(utility.units[0].title.as_ref(), "Utility: Network Service");
        assert!(!parsed.contains_key(&400));
    }

    #[test]
    fn truncated_perf_block_returns_empty_without_panicking() {
        let raw = build_counterset_block(&[("WorkUnit|1|200|1005|Tab: Example", 100, 200)]);
        for len in 0..raw.len() {
            let _ = parse_perf_block(&raw[..len]);
        }
    }

    #[test]
    fn parses_chromium_and_gecko_subprocess_roles() {
        assert_eq!(
            parse_role(
                r#""C:\Program Files\Browser\chrome.exe" --type=renderer --extension-process --lang=en-US"#
            ),
            Some(SubprocessRole::Extension)
        );
        assert_eq!(
            parse_role(r#""C:\Program Files\Browser\chrome.exe" --type=renderer --lang=en-US"#),
            Some(SubprocessRole::Renderer)
        );
        assert_eq!(
            parse_role(r#"chrome.exe --type=gpu-process --gpu-preferences=abc"#),
            Some(SubprocessRole::Gpu)
        );
        assert_eq!(
            parse_role(
                r#"chrome.exe --type=utility --utility-sub-type=network.mojom.NetworkService"#
            ),
            Some(SubprocessRole::Network)
        );
        assert_eq!(
            parse_role(r#"chrome.exe --type=utility --utility-sub-type=audio.mojom.AudioService"#),
            Some(SubprocessRole::Audio)
        );
        assert_eq!(
            parse_role(
                r#"chrome.exe --type=utility --utility-sub-type=storage.mojom.StorageService"#
            ),
            Some(SubprocessRole::Storage)
        );
        assert_eq!(
            parse_role(
                r#"chrome.exe --type=utility --utility-sub-type=video_capture.mojom.VideoCaptureService"#
            ),
            Some(SubprocessRole::Media)
        );
        assert_eq!(
            parse_role(
                r#"chrome.exe --type=utility --utility-sub-type=data_decoder.mojom.DataDecoderService"#
            ),
            Some(SubprocessRole::Utility)
        );
        assert_eq!(
            parse_role(r#"msedge.exe --type=crashpad-handler /prefetch:4"#),
            Some(SubprocessRole::Crashpad)
        );
        // Switches after `--` are ignored.
        assert_eq!(parse_role(r#"app.exe -- --type=renderer"#), None);
        // Main browser process without `--type=` returns None here.
        assert_eq!(
            parse_role(r#""C:\Program Files\Browser\chrome.exe" --profile-directory=Default"#),
            None
        );

        // Gecko / Firefox subprocesses.
        assert_eq!(
            parse_role(
                r#""C:\Program Files\Mozilla Firefox\firefox.exe" -contentproc -parentBuildID 123 -ipcHandle 456 tab"#
            ),
            Some(SubprocessRole::Renderer)
        );
        assert_eq!(
            parse_role(r#"firefox.exe -contentproc -parentBuildID 123 gpu"#),
            Some(SubprocessRole::Gpu)
        );
        assert_eq!(
            parse_role(r#"firefox.exe -contentproc -parentBuildID 123 socket"#),
            Some(SubprocessRole::Network)
        );
        assert_eq!(
            parse_role(r#"firefox.exe -contentproc -parentBuildID 123 rdd"#),
            Some(SubprocessRole::Media)
        );
    }
}
