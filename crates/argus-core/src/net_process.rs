//! Per-process traffic from a private system network ETW session, with the
//! Microsoft-Windows-Kernel-Network manifest provider as a compatibility fallback.
//! Starting a session needs the corresponding ETW rights; ordinary hosts can
//! obtain the same counters from the existing privileged service.
//!
//! ETW sessions outlive the process that started them, so a session left by an
//! earlier run is stopped before a new one starts, and `stop_session` lets the
//! host stop it on exit. Each build of the host passes its own session name, so
//! a development build never stops an installed one's session.

mod flush;
mod traffic;

pub use traffic::NetworkBytes;

use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND,
    ERROR_INVALID_PARAMETER, ERROR_NO_SYSTEM_RESOURCES, ERROR_NOT_ENOUGH_QUOTA, ERROR_SUCCESS,
    GetLastError, WIN32_ERROR,
};
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_QUERY, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE, EnableTraceEx2,
    EnumerateTraceGuidsEx, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, QueryAllTracesW, StartTraceW,
    TRACE_ENABLE_INFO, TRACE_GUID_INFO, TRACE_LEVEL_INFORMATION, TRACE_PROVIDER_INSTANCE_INFO,
    TraceGuidQueryInfo, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount};
use windows::core::{GUID, PCWSTR, PWSTR, w};

use crate::identity::ProcessBirthMs;
use crate::util::{AlignedBuf, wide};

const KERNEL_NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const TCP_IP: GUID = GUID::from_u128(0x9a280ac0_c8e0_11d1_84e2_00c04fb998a2);
const UDP_IP: GUID = GUID::from_u128(0xbf3a50c5_a9c9_4988_a005_2df0b7c80f80);
const KEYWORD_IPV4: u64 = 0x10;
const KEYWORD_IPV6: u64 = 0x20;
/// OpenTraceW's failure value.
const INVALID_TRACE: u64 = u64::MAX;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    System,
    Manifest,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::System => "system-network",
            Self::Manifest => "manifest-network",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkFailure {
    AccessDenied,
    SystemLoggersFull,
    SessionsFull,
    ProviderLimit,
    Other(u32),
}

impl NetworkFailure {
    pub fn is_quota(self) -> bool {
        matches!(
            self,
            Self::SystemLoggersFull | Self::SessionsFull | Self::ProviderLimit
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Identity,
    StartSystem,
    StartManifest,
    EnableProvider,
    OpenTrace,
    FlushWorker,
    Consumer,
}

impl Stage {
    fn classify(self, code: u32) -> NetworkFailure {
        match code {
            c if c == ERROR_ACCESS_DENIED.0 => NetworkFailure::AccessDenied,
            c if c == ERROR_NO_SYSTEM_RESOURCES.0 => match self {
                Self::StartSystem => NetworkFailure::SystemLoggersFull,
                Self::StartManifest => NetworkFailure::SessionsFull,
                Self::EnableProvider => NetworkFailure::ProviderLimit,
                _ => NetworkFailure::Other(code),
            },
            _ => NetworkFailure::Other(code),
        }
    }
}

/// Keep both calls for the first diagnostic. A failed ordinary StartTraceW
/// narrows a system logger's ambiguous 1450 to the shared session limit.
#[derive(Clone, Copy, Debug)]
pub struct StartError {
    pub system: (Stage, u32),
    pub manifest: (Stage, u32),
}

impl StartError {
    pub fn reason(self) -> NetworkFailure {
        let (stage, code) = self.manifest;
        // A specific manifest limit takes precedence. Only an unspecific quota
        // failure at session creation or enablement can inherit a known limit.
        if matches!(stage, Stage::StartManifest | Stage::EnableProvider)
            && code == ERROR_NOT_ENOUGH_QUOTA.0
        {
            let first = self.system.0.classify(self.system.1);
            if first.is_quota() {
                return first;
            }
        }
        stage.classify(code)
    }
}

fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(match failures {
        0 | 1 => 30,
        2 => 60,
        3 => 120,
        4 => 300,
        _ => 600,
    })
}

struct Outage {
    started: Instant,
    reported: Instant,
    attempts: u32,
}

#[derive(Default)]
pub struct NetworkRetry {
    outage: Option<Outage>,
    next: Option<Instant>,
}

#[derive(Debug, PartialEq, Eq)]
enum Report {
    First,
    Summary,
    Quiet,
}

pub(crate) trait LocalTrace {
    fn source_name(&self) -> &'static str;
    /// False once the consumer has stopped.
    fn sample(&mut self, processes: &mut [crate::process::ProcessRow]) -> bool;
}

impl LocalTrace for NetworkTracker {
    fn source_name(&self) -> &'static str {
        self.source.name()
    }

    fn sample(&mut self, processes: &mut [crate::process::ProcessRow]) -> bool {
        if !self.is_active() {
            return false;
        }
        self.apply_rates(processes);
        self.is_active()
    }
}

impl NetworkRetry {
    pub fn start_local(&mut self, name: &str) -> Result<NetworkTracker, NetworkFailure> {
        self.start_local_with(name, Instant::now(), NetworkTracker::try_start)
    }

    pub(crate) fn start_local_with<T: LocalTrace>(
        &mut self,
        name: &str,
        now: Instant,
        start: impl FnOnce(&str) -> Result<T, StartError>,
    ) -> Result<T, NetworkFailure> {
        let tracker = start(name).map_err(|e| self.failed(name, e, now))?;
        let source = tracker.source_name();
        if let Some(summary) = self.recovered(now) {
            log::info!("network ETW source ready: {source}; recovered; {summary}");
        } else {
            log::info!("network ETW source ready: {source}");
        }
        Ok(tracker)
    }

    pub fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|at| now >= at)
    }

    /// A new lease can probe immediately without starting a new outage.
    pub fn retry_on_next_request(&mut self) {
        self.next = None;
    }

    fn failure(&mut self, now: Instant, quota: bool) -> Report {
        let outage = self.outage.get_or_insert(Outage {
            started: now,
            reported: now,
            attempts: 0,
        });
        outage.attempts = outage.attempts.saturating_add(1);
        // Keep the service's original delay for non-quota failures.
        self.next = Some(now + retry_delay(if quota { outage.attempts } else { 1 }));
        if outage.attempts == 1 {
            Report::First
        } else if now.duration_since(outage.reported) >= Duration::from_secs(3600) {
            outage.reported = now;
            Report::Summary
        } else {
            Report::Quiet
        }
    }

    pub fn failed(&mut self, name: &str, error: StartError, now: Instant) -> NetworkFailure {
        let reason = error.reason();
        match self.failure(now, reason.is_quota()) {
            Report::First => {
                let elevated = crate::privilege::is_elevated();
                let mut detail = format!(
                    "reason={reason:?}; system={:?}; manifest={:?}; elevated={elevated}",
                    error.system, error.manifest,
                );
                if elevated {
                    detail.push_str(&quota_counts(
                        name,
                        error.manifest.0 == Stage::EnableProvider,
                    ));
                }
                if !elevated && reason == NetworkFailure::AccessDenied {
                    log::info!(target: "argus_diagnostics", "network ETW local trace unavailable: {detail}");
                } else {
                    crate::diagnostics::warn("network ETW unavailable", detail);
                }
            }
            Report::Summary => {
                let outage = self.outage.as_ref().unwrap();
                crate::diagnostics::warn(
                    "network ETW still unavailable",
                    format!(
                        "reason={reason:?}; attempts={}; duration_s={}",
                        outage.attempts,
                        now.duration_since(outage.started).as_secs()
                    ),
                );
            }
            Report::Quiet => {}
        }
        reason
    }

    /// The service captures warnings for its diagnostic ring, the GUI logs
    /// recoveries at info level alongside its normal source-ready message.
    pub fn recovered(&mut self, now: Instant) -> Option<String> {
        self.next = None;
        let outage = self.outage.take()?;
        Some(format!(
            "attempts={}; duration_s={}",
            outage.attempts.saturating_add(1),
            now.duration_since(outage.started).as_secs()
        ))
    }
}

fn session_counts(name: &str) -> Option<(usize, usize, usize)> {
    session_counts_with(name, |pointers, count| unsafe {
        QueryAllTracesW(pointers, count)
    })
}

// Both UTF-16 strings stay in the temporary buffer. Only counts leave it.
fn session_counts_with(
    name: &str,
    mut query: impl FnMut(&mut [*mut EVENT_TRACE_PROPERTIES], &mut u32) -> WIN32_ERROR,
) -> Option<(usize, usize, usize)> {
    #[repr(C)]
    struct Slot {
        props: EVENT_TRACE_PROPERTIES,
        logger: [u16; 1025],
        file: [u16; 1025],
    }
    // Some systems accept the full EtwMaxLoggers range, others enforce 64.
    // Rebuild the slots on retry in case the first call changed their headers.
    for capacity in [256, 64] {
        let mut slots = Vec::new();
        slots.try_reserve_exact(capacity).ok()?;
        slots.resize_with(capacity, || {
            let mut props = EVENT_TRACE_PROPERTIES::default();
            props.Wnode.BufferSize = size_of::<Slot>() as u32;
            props.LoggerNameOffset = std::mem::offset_of!(Slot, logger) as u32;
            props.LogFileNameOffset = std::mem::offset_of!(Slot, file) as u32;
            Slot {
                props,
                logger: [0; 1025],
                file: [0; 1025],
            }
        });
        let mut pointers: Vec<_> = slots
            .iter_mut()
            .map(|slot| (&raw mut *slot).cast::<EVENT_TRACE_PROPERTIES>())
            .collect();
        let mut count = 0;
        match query(&mut pointers, &mut count) {
            ERROR_INVALID_PARAMETER if capacity == 256 => continue,
            ERROR_SUCCESS => {}
            _ => return None,
        }
        let entries = slots.get(..count as usize)?;
        let mut system = 0;
        let mut own = 0;
        for s in entries {
            system += usize::from(s.props.LogFileMode & EVENT_TRACE_SYSTEM_LOGGER_MODE != 0);
            own += usize::from(
                s.logger
                    .iter()
                    .copied()
                    .take_while(|&c| c != 0)
                    .eq(name.encode_utf16()),
            );
        }
        return Some((entries.len(), system, own));
    }
    None
}

fn provider_count() -> Option<usize> {
    let mut buf = AlignedBuf::try_with_capacity(64 * 1024)?;
    let mut used = 0;
    let provider = KERNEL_NETWORK;
    let status = unsafe {
        EnumerateTraceGuidsEx(
            TraceGuidQueryInfo,
            Some((&raw const provider).cast()),
            size_of::<GUID>() as u32,
            Some(buf.as_mut_ptr()),
            buf.len() as u32,
            &mut used,
        )
    };
    if status != ERROR_SUCCESS || used as usize > buf.len() {
        return None;
    }
    // The output is a variable-length list of provider instances. The same
    // session can occur on more than one instance.
    enabled_sessions(unsafe { std::slice::from_raw_parts(buf.as_ptr(), used as usize) })
}

fn enabled_sessions(bytes: &[u8]) -> Option<usize> {
    use std::mem::offset_of;

    fn integer(bytes: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    }
    let count = integer(bytes, offset_of!(TRACE_GUID_INFO, InstanceCount))?;
    let mut rest = bytes.get(size_of::<TRACE_GUID_INFO>()..)?;
    let mut ids = std::collections::HashSet::new();
    for i in 0..count {
        let n = integer(rest, offset_of!(TRACE_PROVIDER_INSTANCE_INFO, EnableCount))?;
        let end = if i + 1 == count {
            rest.len()
        } else {
            integer(rest, offset_of!(TRACE_PROVIDER_INSTANCE_INFO, NextOffset))? as usize
        };
        let entries = rest.get(size_of::<TRACE_PROVIDER_INSTANCE_INFO>()..end)?;
        let (records, _) = entries.as_chunks::<{ size_of::<TRACE_ENABLE_INFO>() }>();
        for entry in records.get(..n as usize)? {
            if integer(entry, offset_of!(TRACE_ENABLE_INFO, IsEnabled))? != 0 {
                let at = offset_of!(TRACE_ENABLE_INFO, LoggerId);
                ids.insert(u16::from_ne_bytes(entry[at..at + 2].try_into().ok()?));
            }
        }
        rest = &rest[end..];
    }
    Some(ids.len())
}

fn max_loggers() -> String {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\WMI"),
            w!("EtwMaxLoggers"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    match status {
        ERROR_SUCCESS => value.to_string(),
        ERROR_FILE_NOT_FOUND => "default".into(),
        _ => "unknown".into(),
    }
}

fn quota_counts(name: &str, provider: bool) -> String {
    let (total, system, own) = session_counts(name).map_or_else(
        || ("unknown".into(), "unknown".into(), "unknown".into()),
        |(t, s, o)| (t.to_string(), s.to_string(), o.to_string()),
    );
    let mut detail = format!(
        "; sessions={total}; system_loggers={system}; own={own}; EtwMaxLoggers={}",
        max_loggers()
    );
    if provider {
        detail.push_str("; kernel_network=");
        detail.push_str(&provider_count().map_or_else(|| "unknown".into(), |n| n.to_string()));
    }
    detail
}

/// Bytes since the last read, by PID.
type Totals = Mutex<HashMap<u32, NetworkBytes>>;

/// Per-consumer-thread context owned exclusively by `argus-etw` while
/// `ProcessTrace` runs. Accumulating events locally and flushing in batches or
/// on ETW `BufferCallback` eliminates per-packet mutex contention on high-PPS
/// 10-100GbE links.
struct ConsumerContext {
    shared: Arc<Totals>,
    local: UnsafeCell<HashMap<u32, NetworkBytes>>,
    pending_events: Cell<u32>,
}

struct SendPtr(*mut ConsumerContext);

// Ownership of the boxed ConsumerContext is transferred once to the single
// ProcessTrace consumer thread and freed there when ProcessTrace returns.
unsafe impl Send for SendPtr {}

impl SendPtr {
    fn into_raw(self) -> *mut ConsumerContext {
        self.0
    }
}

const LOCAL_FLUSH_BATCH: u32 = 256;

impl ConsumerContext {
    fn new(shared: Arc<Totals>) -> Self {
        Self {
            shared,
            local: UnsafeCell::new(HashMap::new()),
            pending_events: Cell::new(0),
        }
    }

    /// SAFETY: Must only be called on the single `ProcessTrace` consumer thread.
    unsafe fn flush_local(&self) {
        use crate::diagnostics::memory::{ETW_BATCH, ETW_TOTALS, Estimate};
        let local = unsafe { &mut *self.local.get() };
        if local.is_empty() {
            self.pending_events.set(0);
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            ETW_BATCH.publish(Estimate::map(local));
            for (pid, bytes) in local.drain() {
                shared.entry(pid).or_default().merge(bytes);
            }
            ETW_TOTALS.publish(Estimate::map(&shared));
        } else {
            local.clear();
        }
        self.pending_events.set(0);
    }
}

/// Fast readers explicitly flush ETW buffers below the shortest UI cadence.
/// Accept scheduling/IPC jitter around a half-second measurement window.
pub fn rate_window_ready(elapsed: Duration) -> bool {
    elapsed >= Duration::from_millis(450)
}

const MAX_RATE_INTERVAL: Duration = Duration::from_secs(35);

#[derive(Default)]
struct RateWindow {
    last: Option<Instant>,
    identities: HashMap<u32, ProcessBirthMs>,
    values: HashMap<u32, (ProcessBirthMs, NetworkBytes)>,
}

impl RateWindow {
    fn sample(
        &mut self,
        now: Instant,
        identities: impl Iterator<Item = (u32, ProcessBirthMs)>,
        take: impl FnOnce() -> HashMap<u32, NetworkBytes>,
    ) {
        let Some(last) = self.last else {
            take();
            self.last = Some(now);
            self.identities = identities.collect();
            return;
        };
        let elapsed = now.saturating_duration_since(last);
        if !rate_window_ready(elapsed) {
            return;
        }
        if elapsed > MAX_RATE_INTERVAL {
            // System sleep/hibernate or prolonged stall: drop stale counters
            // instead of diluting rates over hours of inactivity.
            take();
            self.values.clear();
            self.identities = identities.collect();
            self.last = Some(now);
            return;
        }
        let current: HashMap<_, _> = identities.collect();
        self.values = take()
            .into_iter()
            .filter_map(|(pid, bytes)| {
                let &created = current
                    .get(&pid)
                    .filter(|created| self.identities.get(&pid) == Some(*created))?;
                Some((pid, (created, bytes.per_second(elapsed.as_micros()))))
            })
            .collect();
        self.identities = current;
        self.last = Some(now);
    }

    fn value(&self, pid: u32, created: ProcessBirthMs) -> NetworkBytes {
        self.values
            .get(&pid)
            .filter(|value| value.0 == created)
            .map_or_else(NetworkBytes::default, |value| value.1)
    }
}

/// An active consumer can keep running long after a lossy provider has
/// stopped delivering usable transfers. A quiet link or a single burst of
/// loss is not a reason to restart a session.
#[derive(Default)]
struct LossWatch {
    lost: (u32, u32),
    received: bool,
    empty_intervals: u8,
}

impl LossWatch {
    fn observe(&mut self, deltas: &HashMap<u32, NetworkBytes>) {
        if !self.received {
            self.received = deltas
                .values()
                .any(|bytes| *bytes != NetworkBytes::default());
        }
    }

    fn check_with_pending(&mut self, lost: (u32, u32), pending: &Totals) -> bool {
        // ControlTraceW can take long enough for the consumer to publish
        // transfers after the last drain. Leave them for the next sample.
        if self.empty_intervals > 0 && !self.received {
            self.observe(&pending.lock().unwrap());
        }
        self.check(lost)
    }

    fn check(&mut self, lost: (u32, u32)) -> bool {
        let grew = lost.0 > self.lost.0 || lost.1 > self.lost.1;
        if grew && !self.received {
            self.empty_intervals = self.empty_intervals.saturating_add(1);
        } else {
            self.empty_intervals = 0;
        }
        self.received = false;
        self.lost = lost;
        grew
    }

    fn stalled(&self) -> bool {
        self.empty_intervals >= 2
    }
}

pub struct NetworkTracker {
    session: CONTROLTRACE_HANDLE,
    trace: PROCESSTRACE_HANDLE,
    totals: Arc<Totals>,
    consumer: Option<JoinHandle<()>>,
    rates: RateWindow,
    source: Source,
    next_health: Instant,
    loss: LossWatch,
    flusher: flush::Flush,
}

impl NetworkTracker {
    /// One-shot entry point for standalone probes.
    pub fn start(session_name: &str) -> Option<Self> {
        NetworkRetry::default().start_local(session_name).ok()
    }

    pub fn try_start(session_name: &str) -> Result<Self, StartError> {
        Self::start_source(session_name, Source::System).or_else(|system| {
            Self::start_source(session_name, Source::Manifest)
                .map_err(|manifest| StartError { system, manifest })
        })
    }

    fn start_source(session_name: &str, source: Source) -> Result<Self, (Stage, u32)> {
        let mut props = Properties::for_source(session_name, source)?;
        let name = wide(session_name);
        let mut session = CONTROLTRACE_HANDLE::default();
        let mut status =
            unsafe { StartTraceW(&mut session, PCWSTR(name.as_ptr()), props.as_mut()) };
        if status == ERROR_ALREADY_EXISTS {
            // Left by a run that did not exit cleanly.
            stop_session(session_name);
            props = Properties::for_source(session_name, source)?;
            status = unsafe { StartTraceW(&mut session, PCWSTR(name.as_ptr()), props.as_mut()) };
        }
        if status != ERROR_SUCCESS {
            return Err((
                match source {
                    Source::System => Stage::StartSystem,
                    Source::Manifest => Stage::StartManifest,
                },
                status.0,
            ));
        }
        let enabled = if source == Source::Manifest {
            unsafe {
                EnableTraceEx2(
                    session,
                    &KERNEL_NETWORK,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                    TRACE_LEVEL_INFORMATION as u8,
                    KEYWORD_IPV4 | KEYWORD_IPV6,
                    0,
                    0,
                    None,
                )
            }
        } else {
            ERROR_SUCCESS
        };
        if enabled != ERROR_SUCCESS {
            stop_session(session_name);
            return Err((Stage::EnableProvider, enabled.0));
        }

        let totals: Arc<Totals> = Arc::default();
        let ctx_raw = Box::into_raw(Box::new(ConsumerContext::new(totals.clone())));
        let mut logger = name.clone();
        let mut logfile = EVENT_TRACE_LOGFILEW {
            LoggerName: PWSTR(logger.as_mut_ptr()),
            Context: ctx_raw.cast::<c_void>(),
            BufferCallback: Some(on_buffer),
            ..Default::default()
        };
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        let trace = unsafe { OpenTraceW(&mut logfile) };
        if trace.Value == INVALID_TRACE {
            let error = unsafe { GetLastError() };
            unsafe {
                drop(Box::from_raw(ctx_raw));
            }
            stop_session(session_name);
            return Err((Stage::OpenTrace, error.0));
        }
        let mut flusher = match flush::Flush::new(session.Value) {
            Ok(flusher) => flusher,
            Err(error) => {
                unsafe {
                    let _ = CloseTrace(trace);
                    drop(Box::from_raw(ctx_raw));
                }
                stop_session(session_name);
                return Err((
                    Stage::FlushWorker,
                    error.raw_os_error().unwrap_or_default() as u32,
                ));
            }
        };
        // ProcessTrace delivers events on this thread until the session stops.
        let handle = trace.Value;
        let ctx_ptr = SendPtr(ctx_raw);
        let consumer =
            match std::thread::Builder::new()
                .name("argus-etw".into())
                .spawn(move || unsafe {
                    crate::privilege::lower_current_thread_priority();
                    let result = ProcessTrace(&[PROCESSTRACE_HANDLE { Value: handle }], None, None);
                    let ctx = Box::from_raw(ctx_ptr.into_raw());
                    ctx.flush_local();
                    drop(ctx);
                    if result != ERROR_SUCCESS && result != ERROR_CANCELLED {
                        crate::diagnostics::warn(
                            "network ETW ProcessTrace",
                            crate::diagnostics::code(result.0),
                        );
                    }
                }) {
                Ok(thread) => thread,
                Err(error) => {
                    flusher.shutdown();
                    unsafe {
                        let _ = CloseTrace(trace);
                        drop(Box::from_raw(ctx_raw));
                    }
                    stop_session(session_name);
                    return Err((
                        Stage::Consumer,
                        error.raw_os_error().unwrap_or_default() as u32,
                    ));
                }
            };
        Ok(Self {
            session,
            trace,
            totals,
            consumer: Some(consumer),
            rates: RateWindow::default(),
            source,
            next_health: Instant::now() + Duration::from_secs(5),
            loss: LossWatch::default(),
            flusher,
        })
    }

    /// Apply a complete network measurement, retaining it between faster UI
    /// samples. Process identity prevents reuse of a previous PID's reading.
    pub fn apply_rates(&mut self, processes: &mut [crate::process::ProcessRow]) {
        use crate::diagnostics::memory::{ETW_IDS, ETW_RATES, Estimate};
        self.flusher.observe_read();
        let totals = &self.totals;
        let loss = &mut self.loss;
        self.rates.sample(
            Instant::now(),
            processes.iter().map(|p| (p.pid, p.create_time)),
            || {
                let bytes = std::mem::take(&mut *totals.lock().unwrap());
                loss.observe(&bytes);
                bytes
            },
        );
        self.report_health();
        if self.loss.stalled() {
            return;
        }
        ETW_IDS.publish(Estimate::map(&self.rates.identities));
        ETW_RATES.publish(Estimate::map(&self.rates.values));
        for process in processes {
            let rate = self.rates.value(process.pid, process.create_time);
            process.net_sent = rate.sent;
            process.net_received = rate.received;
            process.net_loopback_sent = Some(rate.loopback_sent);
            process.net_loopback_received = Some(rate.loopback_received);
        }
    }

    /// Raw deltas for a service that maintains non-destructive cumulative
    /// counters for multiple readers. Only the tracker owner drains these.
    pub fn take_bytes(&mut self) -> HashMap<u32, NetworkBytes> {
        self.flusher.observe_read();
        let bytes = std::mem::take(&mut *self.totals.lock().unwrap());
        self.loss.observe(&bytes);
        self.report_health();
        bytes
    }

    fn report_health(&mut self) {
        let now = Instant::now();
        if now < self.next_health {
            return;
        }
        self.next_health = now + Duration::from_secs(30);
        let mut properties = Properties::new("");
        let status = unsafe {
            ControlTraceW(
                self.session,
                PCWSTR::null(),
                properties.as_mut(),
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        if status != ERROR_SUCCESS {
            crate::diagnostics::warn(
                "network ETW session query",
                crate::diagnostics::code(status.0),
            );
            return;
        }
        let properties = unsafe { &*properties.as_mut() };
        let lost = (properties.EventsLost, properties.RealTimeBuffersLost);
        if self.loss.check_with_pending(lost, &self.totals) {
            crate::diagnostics::warn(
                "network ETW event loss",
                format!(
                    "source={}; events_lost={}; realtime_buffers_lost={}",
                    self.source.name(),
                    lost.0,
                    lost.1,
                ),
            );
            if self.loss.stalled() {
                crate::diagnostics::warn(
                    "network ETW stalled",
                    "event loss without transfers; discarding session",
                );
            }
        }
    }

    pub fn is_active(&self) -> bool {
        !self.loss.stalled()
            && self
                .consumer
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for NetworkTracker {
    fn drop(&mut self) {
        self.flusher.shutdown();
        let mut props = Properties::new("");
        unsafe {
            let _ = ControlTraceW(
                self.session,
                PCWSTR::null(),
                props.as_mut(),
                EVENT_TRACE_CONTROL_STOP,
            );
            let _ = CloseTrace(self.trace);
        }
        if let Some(consumer) = self.consumer.take() {
            let _ = consumer.join();
        }
        use crate::diagnostics::memory::{ETW_BATCH, ETW_IDS, ETW_RATES, ETW_TOTALS};
        for gauge in [&ETW_BATCH, &ETW_TOTALS, &ETW_IDS, &ETW_RATES] {
            gauge.clear();
        }
    }
}

/// Stops the session by name, whoever started it (an earlier run, or this
/// one on exit, when threads do not get to run destructors).
pub fn stop_session(session_name: &str) {
    let mut props = Properties::new(session_name);
    let name = wide(session_name);
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            props.as_mut(),
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

/// EVENT_TRACE_PROPERTIES followed by room for the session name, which ETW
/// copies in.
struct Properties(AlignedBuf);

impl Properties {
    fn for_source(session_name: &str, source: Source) -> Result<Self, (Stage, u32)> {
        let mut properties = Self::new(session_name);
        if source == Source::System {
            let guid = unsafe { CoCreateGuid() }
                .map_err(|error| (Stage::Identity, error.code().0 as u32))?;
            let value = unsafe { &mut *properties.as_mut() };
            // A private system logger has its own GUID, separate from the
            // reserved NT Kernel Logger and other profiling sessions.
            value.Wnode.Guid = guid;
            value.LogFileMode |= EVENT_TRACE_SYSTEM_LOGGER_MODE;
            value.EnableFlags = EVENT_TRACE_FLAG_NETWORK_TCPIP;
        }
        Ok(properties)
    }

    fn new(session_name: &str) -> Self {
        // Room for the longest name ETW may copy back (1024 characters).
        let name_room = (session_name.encode_utf16().count() + 1).max(1024) * 2;
        let size = size_of::<EVENT_TRACE_PROPERTIES>() + name_room;
        let mut buf = AlignedBuf::with_capacity(size);
        let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
        props.Wnode.BufferSize = size as u32;
        props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        // QueryPerformanceCounter timestamps.
        props.Wnode.ClientContext = 1;
        props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        // Slow readers use the native timer; fast readers also flush asynchronously.
        props.FlushTimer = 1;
        // Scale buffer pool with logical CPU count so 10-100GbE links and
        // >32-core machines do not drop events in a tiny 2 MiB ceiling.
        let cpus = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) }.clamp(1, 256);
        props.BufferSize = 64;
        props.MinimumBuffers = (cpus / 2).clamp(8, 32);
        props.MaximumBuffers = cpus.saturating_mul(2).clamp(64, 256);
        props.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        Self(buf)
    }

    fn as_mut(&mut self) -> *mut EVENT_TRACE_PROPERTIES {
        self.0.as_mut_ptr().cast()
    }
}

/// Flushes accumulated local counts into the shared map after each ETW buffer.
unsafe extern "system" fn on_buffer(logfile: *mut EVENT_TRACE_LOGFILEW) -> u32 {
    if !logfile.is_null() {
        let ctx_ptr = unsafe { (*logfile).Context } as *const ConsumerContext;
        if !ctx_ptr.is_null() {
            unsafe { (&*ctx_ptr).flush_local() };
        }
    }
    1
}

/// TCP and UDP, IPv4 and IPv6 data events all start with the process ID and
/// the byte count (UInt32 each), then the two addresses (`traffic`).
unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let r = unsafe { &*record };
    if r.UserDataLength < 8 || r.UserData.is_null() || r.UserContext.is_null() {
        return;
    }
    let Some(Transfer { sent, v6 }) = transfer(
        r.EventHeader.ProviderId,
        r.EventHeader.EventDescriptor.Id,
        r.EventHeader.EventDescriptor.Opcode,
        r.EventHeader.EventDescriptor.Version,
    ) else {
        return;
    };
    let data = unsafe {
        std::slice::from_raw_parts(r.UserData as *const u8, usize::from(r.UserDataLength))
    };
    let pid = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as u64;
    let ctx = unsafe { &*(r.UserContext as *const ConsumerContext) };
    {
        let local = unsafe { &mut *ctx.local.get() };
        let loopback = traffic::is_loopback(data, v6);
        local.entry(pid).or_default().count(sent, loopback, size);
    }
    let pending = ctx.pending_events.get().saturating_add(1);
    if pending >= LOCAL_FLUSH_BATCH {
        unsafe { ctx.flush_local() };
    } else {
        ctx.pending_events.set(pending);
    }
}

/// What a data event moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Transfer {
    sent: bool,
    /// Its addresses are IPv6.
    v6: bool,
}

/// None for events that are not data moved, or in an unknown layout.
fn transfer(provider: GUID, id: u16, opcode: u8, version: u8) -> Option<Transfer> {
    let (sent, v6) = if provider == KERNEL_NETWORK {
        match id {
            10 | 42 => (true, false),
            26 | 58 => (true, true),
            11 | 43 => (false, false),
            27 | 59 => (false, true),
            _ => return None,
        }
    } else if (provider == TCP_IP || provider == UDP_IP) && version >= 2 {
        match opcode {
            10 => (true, false),
            26 => (true, true),
            11 => (false, false),
            27 => (false, true),
            _ => return None,
        }
    } else {
        return None;
    };
    Some(Transfer { sent, v6 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(sent: u64, received: u64) -> NetworkBytes {
        NetworkBytes {
            sent,
            received,
            ..Default::default()
        }
    }

    #[test]
    fn transfers_arriving_during_the_health_query_prevent_a_false_restart() {
        let mut health = LossWatch::default();
        let pending = Totals::default();
        assert!(health.check_with_pending((1, 0), &pending));
        pending.lock().unwrap().insert(42, moved(123, 0));
        assert!(health.check_with_pending((2, 0), &pending));
        assert!(!health.stalled());
        assert_eq!(pending.lock().unwrap().remove(&42), Some(moved(123, 0)));
        assert!(health.check_with_pending((3, 0), &pending));
        assert!(!health.stalled());
        pending.lock().unwrap().insert(42, NetworkBytes::default());
        assert!(health.check_with_pending((4, 0), &pending));
        assert!(health.stalled());
    }

    #[test]
    fn sustained_loss_without_transfers_stops_a_trace_but_idle_or_busy_links_survive() {
        let mut health = LossWatch::default();
        let empty = HashMap::new();
        let traffic = HashMap::from([(42, moved(100, 20))]);
        for _ in 0..3 {
            health.observe(&empty);
            assert!(!health.check((0, 0)));
            assert!(!health.stalled());
        }
        assert!(health.check((15, 0)));
        assert!(!health.stalled());
        assert!(!health.check((15, 0)));
        assert!(health.check((16, 0)));
        assert!(!health.stalled());
        health.observe(&traffic);
        health.observe(&empty);
        assert!(health.check((19, 0)));
        assert!(health.check((9_883, 0)));
        assert!(!health.stalled());
        assert!(health.check((697_976, 0)));
        assert!(health.stalled());
        let mut replacement = LossWatch::default();
        assert!(replacement.check((0, 1)));
        replacement.observe(&HashMap::from([(42, NetworkBytes::default())]));
        assert!(replacement.check((0, 2)));
        assert!(replacement.stalled());
        let mut local = LossWatch::default();
        for count in 1..=3 {
            local.observe(&HashMap::from([(
                42,
                NetworkBytes {
                    loopback_received: 1,
                    ..Default::default()
                },
            )]));
            assert!(local.check((count, 0)));
            assert!(!local.stalled());
        }
    }

    #[test]
    fn start_errors_distinguish_the_two_session_limits_and_provider_slots() {
        for (stage, expected) in [
            (Stage::StartSystem, NetworkFailure::SystemLoggersFull),
            (Stage::StartManifest, NetworkFailure::SessionsFull),
            (Stage::EnableProvider, NetworkFailure::ProviderLimit),
            (Stage::OpenTrace, NetworkFailure::Other(1450)),
        ] {
            assert_eq!(stage.classify(1450), expected);
            assert_eq!(stage.classify(5), NetworkFailure::AccessDenied);
            assert_eq!(stage.classify(87), NetworkFailure::Other(87));
        }
        let failure = |stage, code| {
            StartError {
                system: (Stage::StartSystem, 1450),
                manifest: (stage, code),
            }
            .reason()
        };
        assert_eq!(
            failure(Stage::StartManifest, 1450),
            NetworkFailure::SessionsFull
        );
        assert_eq!(
            failure(Stage::EnableProvider, 1450),
            NetworkFailure::ProviderLimit
        );
        assert_eq!(
            failure(Stage::EnableProvider, 5),
            NetworkFailure::AccessDenied
        );
        for stage in [Stage::StartManifest, Stage::EnableProvider] {
            assert_eq!(failure(stage, 87), NetworkFailure::Other(87));
            assert_eq!(
                failure(stage, ERROR_NOT_ENOUGH_QUOTA.0),
                NetworkFailure::SystemLoggersFull
            );
        }
        for stage in [Stage::OpenTrace, Stage::FlushWorker, Stage::Consumer] {
            for code in [87, 1450, ERROR_NOT_ENOUGH_QUOTA.0] {
                assert_eq!(failure(stage, code), NetworkFailure::Other(code));
            }
        }
    }

    #[test]
    fn session_query_retries_invalid_capacity_with_fresh_full_slots() {
        let mut sizes = Vec::new();
        let counts = session_counts_with("own", |slots, count| {
            sizes.push(slots.len());
            let first = slots[0];
            if slots.len() == 256 {
                unsafe { (*first).Wnode.BufferSize = 0 };
                *count = 257;
                return ERROR_INVALID_PARAMETER;
            }
            assert_eq!(*count, 0);
            // Model the two trailing strings ETW writes beyond the header.
            unsafe {
                let size = (*first).Wnode.BufferSize;
                let logger = (*first).LoggerNameOffset;
                let file = (*first).LogFileNameOffset;
                assert!(logger >= size_of::<EVENT_TRACE_PROPERTIES>() as u32);
                assert!(file >= logger + 1025 * 2 && size >= file + 1025 * 2);
                for (offset, text) in [(logger, "own"), (file, "file")] {
                    let dest = first.cast::<u8>().add(offset as usize).cast::<u16>();
                    let value = wide(text);
                    dest.copy_from_nonoverlapping(value.as_ptr(), value.len());
                }
                (*slots[1]).LogFileMode = EVENT_TRACE_SYSTEM_LOGGER_MODE;
            }
            *count = 2;
            ERROR_SUCCESS
        });
        assert_eq!(sizes, [256, 64]);
        assert_eq!(counts, Some((2, 1, 1)));
    }

    #[test]
    fn session_query_retries_only_once_and_rejects_invalid_counts() {
        for (status, calls) in [
            (ERROR_ACCESS_DENIED, 1),
            (ERROR_INVALID_PARAMETER, 2),
            (ERROR_SUCCESS, 1),
        ] {
            let mut attempts = 0;
            let counts = session_counts_with("own", |slots, count| {
                attempts += 1;
                *count = slots.len() as u32 + 1;
                status
            });
            assert_eq!(attempts, calls);
            assert_eq!(counts, None);
        }
    }

    #[test]
    fn retry_delay_caps_at_ten_minutes() {
        assert_eq!(
            [1, 2, 3, 4, 5, 6, u32::MAX].map(|n| retry_delay(n).as_secs()),
            [30, 60, 120, 300, 600, 600, 600]
        );
    }

    #[test]
    fn diagnostics_are_once_per_outage_then_hourly_and_once_on_recovery() {
        let t = Instant::now();
        let mut retry = NetworkRetry::default();
        assert!(retry.due(t));
        assert_eq!(retry.failure(t, true), Report::First);
        assert!(!retry.due(t + Duration::from_secs(29)));
        assert!(retry.due(t + Duration::from_secs(30)));
        for seconds in [30, 90, 210, 510, 1110, 1710, 2310, 2910, 3510] {
            assert_eq!(
                retry.failure(t + Duration::from_secs(seconds), true),
                Report::Quiet
            );
        }
        assert_eq!(
            retry.failure(t + Duration::from_secs(4110), true),
            Report::Summary
        );
        assert_eq!(
            retry.failure(t + Duration::from_secs(4710), true),
            Report::Quiet
        );
        let now = t + Duration::from_secs(5310);
        assert!(retry.recovered(now).is_some());
        assert!(retry.recovered(now).is_none());
        assert_eq!(retry.failure(now, true), Report::First);
        assert!(retry.due(now + Duration::from_secs(30)));
    }

    #[test]
    fn idle_waives_the_deadline_but_preserves_the_outage() {
        let mut retry = NetworkRetry::default();
        let t = Instant::now();
        assert_eq!(retry.failure(t, true), Report::First);
        let next = t + Duration::from_secs(16);
        assert!(!retry.due(next));
        retry.retry_on_next_request();
        assert!(retry.due(next));
        assert_eq!(retry.failure(next, true), Report::Quiet);
        assert!(!retry.due(next + Duration::from_secs(59)));
        assert!(retry.due(next + Duration::from_secs(60)));
        assert_eq!(
            retry.failure(t + Duration::from_secs(3600), true),
            Report::Summary
        );
    }

    #[test]
    fn provider_records_are_bounded_and_duplicate_logger_ids_count_once() {
        let header = size_of::<TRACE_GUID_INFO>();
        let instance = size_of::<TRACE_PROVIDER_INSTANCE_INFO>();
        let entry = size_of::<TRACE_ENABLE_INFO>();
        let step = instance + 2 * entry;
        let mut bytes = vec![0u8; header + 2 * step];
        bytes[..4].copy_from_slice(&2u32.to_ne_bytes());
        bytes[header..header + 4].copy_from_slice(&(step as u32).to_ne_bytes());
        for offset in [header, header + step] {
            bytes[offset + 4..offset + 8].copy_from_slice(&2u32.to_ne_bytes());
            for i in 0..2 {
                let start = offset + instance + i * entry;
                bytes[start..start + 4].copy_from_slice(&1u32.to_ne_bytes());
                bytes[start + 6..start + 8].copy_from_slice(&(i as u16).to_ne_bytes());
            }
        }
        assert_eq!(enabled_sessions(&bytes), Some(2));
        for end in 0..bytes.len() {
            assert_eq!(enabled_sessions(&bytes[..end]), None);
        }
        bytes[header..header + 4].fill(0xff);
        assert_eq!(enabled_sessions(&bytes), None);
    }

    #[test]
    fn system_session_uses_an_independent_identity_and_only_network_flags() {
        let mut a = Properties::for_source("Argus test a", Source::System).unwrap();
        let mut b = Properties::for_source("Argus test b", Source::System).unwrap();
        let a = unsafe { &*a.as_mut() };
        let b = unsafe { &*b.as_mut() };
        assert_ne!(a.Wnode.Guid, GUID::default());
        assert_ne!(a.Wnode.Guid, b.Wnode.Guid);
        assert_ne!(
            a.Wnode.Guid,
            GUID::from_u128(0x9e814aad_3204_11d2_9a82_006008a86939)
        );
        assert_eq!(
            a.LogFileMode,
            EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE
        );
        assert_eq!(a.EnableFlags, EVENT_TRACE_FLAG_NETWORK_TCPIP);
        let mut fallback = Properties::for_source("Argus fallback", Source::Manifest).unwrap();
        let fallback = unsafe { &*fallback.as_mut() };
        assert_eq!(fallback.LogFileMode, EVENT_TRACE_REAL_TIME_MODE);
        assert_eq!(fallback.EnableFlags.0, 0);
    }

    #[test]
    fn both_sources_decode_tcp_udp_ipv4_ipv6_without_counting_retransmits() {
        let totals: Arc<Totals> = Arc::default();
        let ctx = ConsumerContext::new(totals.clone());
        let mut record = EVENT_RECORD {
            UserContext: (&ctx as *const ConsumerContext).cast_mut().cast(),
            ..Default::default()
        };
        // The destination is the loopback address, the source is another one.
        let payload = |size: u32, v6: bool, loopback: bool| {
            let mut data = [42u32.to_le_bytes(), size.to_le_bytes()].concat();
            let mut destination = if v6 { vec![0; 16] } else { vec![127, 0, 0, 1] };
            if v6 {
                destination[15] = 1;
            }
            let source = vec![2; destination.len()];
            if !loopback {
                destination.fill(3);
            }
            data.extend(destination);
            data.extend(source);
            data
        };
        for (provider, version, ids) in [
            (KERNEL_NETWORK, 0, vec![10, 11, 26, 27, 42, 43, 58, 59]),
            (TCP_IP, 2, vec![10, 11, 26, 27]),
            (UDP_IP, 2, vec![10, 11, 26, 27]),
        ] {
            totals.lock().unwrap().clear();
            for id in &ids {
                record.EventHeader.ProviderId = provider;
                record.EventHeader.EventDescriptor.Version = version;
                record.EventHeader.EventDescriptor.Id =
                    if provider == KERNEL_NETWORK { *id } else { 0 };
                record.EventHeader.EventDescriptor.Opcode = *id as u8;
                let v6 = matches!(id, 26 | 27 | 58 | 59);
                for (size, loopback) in [(512, false), (64, true)] {
                    let mut data = payload(size, v6, loopback);
                    record.UserData = data.as_mut_ptr().cast();
                    record.UserDataLength = data.len() as u16;
                    unsafe { on_event(&mut record) };
                }
            }
            unsafe { ctx.flush_local() };
            let events = (ids.len() / 2) as u64;
            let expected = NetworkBytes {
                sent: events * 512,
                received: events * 512,
                loopback_sent: events * 64,
                loopback_received: events * 64,
            };
            assert_eq!(totals.lock().unwrap().get(&42), Some(&expected));
            let mut data = payload(512, false, false);
            record.UserData = data.as_mut_ptr().cast();
            record.UserDataLength = data.len() as u16;
            for opcode in [12, 13, 14, 15, 18, 28, 29, 30, 34] {
                record.EventHeader.EventDescriptor.Id = opcode;
                record.EventHeader.EventDescriptor.Opcode = opcode as u8;
                unsafe { on_event(&mut record) };
            }
            unsafe { ctx.flush_local() };
            assert_eq!(totals.lock().unwrap().get(&42), Some(&expected));
        }
    }

    #[test]
    fn unrelated_and_incomplete_events_do_not_create_process_counters() {
        assert_eq!(transfer(GUID::default(), 10, 10, 2), None);
        assert_eq!(transfer(TCP_IP, 0, 10, 1), None);
        let totals: Arc<Totals> = Arc::default();
        let ctx = ConsumerContext::new(totals.clone());
        let mut payload = [42u32.to_le_bytes(), 512u32.to_le_bytes()].concat();
        let mut record = EVENT_RECORD {
            UserContext: (&ctx as *const ConsumerContext).cast_mut().cast(),
            UserData: payload.as_mut_ptr().cast(),
            UserDataLength: 7,
            ..Default::default()
        };
        record.EventHeader.ProviderId = TCP_IP;
        record.EventHeader.EventDescriptor.Version = 2;
        record.EventHeader.EventDescriptor.Opcode = 10;
        unsafe { on_event(&mut record) };
        record.UserDataLength = 8;
        record.UserData = std::ptr::null_mut();
        unsafe { on_event(&mut record) };
        record.UserData = payload.as_mut_ptr().cast();
        record.UserContext = std::ptr::null_mut();
        unsafe {
            on_event(&mut record);
            on_event(std::ptr::null_mut());
            ctx.flush_local();
        }
        assert!(totals.lock().unwrap().is_empty());
    }

    #[test]
    fn fast_reads_keep_bytes_until_the_network_window_and_idle_returns_zero() {
        let mut rates = RateWindow::default();
        let at = Instant::now();
        let b10 = ProcessBirthMs::from_raw(10);
        let ids = [(42, b10)];
        rates.sample(at, ids.into_iter(), HashMap::new);
        rates.sample(at + Duration::from_millis(250), ids.into_iter(), || {
            panic!("early read drained the ETW buffer")
        });
        rates.sample(at + Duration::from_millis(500), ids.into_iter(), || {
            HashMap::from([(42, moved(1000, 2000))])
        });
        assert_eq!(rates.value(42, b10), moved(2000, 4000));
        rates.sample(at + Duration::from_millis(750), ids.into_iter(), || {
            panic!("early read drained the ETW buffer")
        });
        assert_eq!(rates.value(42, b10), moved(2000, 4000));
        rates.sample(at + Duration::from_secs(1), ids.into_iter(), || {
            HashMap::from([(42, moved(2000, 4000))])
        });
        assert_eq!(rates.value(42, b10), moved(4000, 8000));
        rates.sample(
            at + Duration::from_millis(1500),
            ids.into_iter(),
            HashMap::new,
        );
        assert_eq!(rates.value(42, b10), moved(0, 0));
    }

    #[test]
    fn jitter_and_longer_sampling_use_the_actual_elapsed_time() {
        let mut rates = RateWindow::default();
        let at = Instant::now();
        let b10 = ProcessBirthMs::from_raw(10);
        let ids = [(42, b10)];
        rates.sample(at, ids.into_iter(), HashMap::new);
        rates.sample(at + Duration::from_millis(999), ids.into_iter(), || {
            HashMap::from([(42, moved(999_000, 1_998_000))])
        });
        assert_eq!(rates.value(42, b10), moved(1_000_000, 2_000_000));
        rates.sample(at + Duration::from_millis(5999), ids.into_iter(), || {
            HashMap::from([(42, moved(5000, 10000))])
        });
        assert_eq!(rates.value(42, b10), moved(1000, 2000));
    }

    #[test]
    fn retained_rates_do_not_cross_process_instances() {
        let mut rates = RateWindow::default();
        let at = Instant::now();
        let b10 = ProcessBirthMs::from_raw(10);
        let b20 = ProcessBirthMs::from_raw(20);
        rates.sample(at, [(42, b10)].into_iter(), HashMap::new);
        rates.sample(at + Duration::from_secs(1), [(42, b10)].into_iter(), || {
            HashMap::from([(42, moved(1000, 2000))])
        });
        assert_eq!(rates.value(42, b10), moved(1000, 2000));
        assert_eq!(rates.value(42, b20), moved(0, 0));
        rates.sample(at + Duration::from_secs(2), [(42, b20)].into_iter(), || {
            HashMap::from([(42, moved(90000, 180000))])
        });
        assert_eq!(rates.value(42, b20), moved(0, 0));
        rates.sample(at + Duration::from_secs(3), [(42, b20)].into_iter(), || {
            HashMap::from([(42, moved(1000, 2000))])
        });
        assert_eq!(rates.value(42, b20), moved(1000, 2000));
        assert_eq!(rates.value(42, b10), moved(0, 0));
    }
}

#[cfg(test)]
mod fuzz {
    use super::*;
    use argus_fuzz::Fuzz;

    /// Events of the network provider, and Windows's list of its sessions.
    #[test]
    fn fuzz_network_events() {
        let mut event = 1234u32.to_le_bytes().to_vec();
        event.extend(1500u32.to_le_bytes());
        event.extend([192, 0, 2, 1, 192, 0, 2, 2, 1, 187, 200, 1]);
        event.resize(64, 0);
        let mut sessions = 2u32.to_ne_bytes().to_vec();
        sessions.extend([0; 4]);
        for next in [48u32, 0] {
            for word in [next, 1, 7, 0] {
                sessions.extend(word.to_ne_bytes());
            }
            sessions.extend([1, 0, 0, 0, 4, 0, 3, 0]);
            sessions.extend([0; 24]);
        }
        Fuzz::new("core-network-events", [event, sessions]).run(|bytes| {
            let _ = traffic::is_loopback(bytes, false);
            let _ = traffic::is_loopback(bytes, true);
            let _ = enabled_sessions(bytes);
        });
    }
}
