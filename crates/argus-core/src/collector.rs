//! Combines system and process sampling into one snapshot.

mod hidden_apps;
#[cfg(windows)]
mod window_icons;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use crate::app_windows;
use crate::app_windows::TaskbarWindow;
use crate::diagnostics::sample_phase;
#[cfg(windows)]
use crate::diagnostics::startup_phase;
#[cfg(windows)]
use crate::gpu_process::GpuProcessTracker;
use crate::gpu_process::{GpuAdapters, GpuEngineUsage, ProcessGpu};
#[cfg(windows)]
use crate::hardware::{BusyGpuSet, HardwareTracker};
use crate::hardware::{Hardware, NVIDIA_CORE, NVIDIA_CORE_NODE};
use crate::identity::NtBirthTicks;
#[cfg(test)]
use crate::identity::ProcessBirthMs;
use crate::leaks::{Leak, LeakTracker};
#[cfg(windows)]
use crate::meta::MetaStore;
#[cfg(windows)]
use crate::net_process::{LocalTrace, NetworkFailure, NetworkRetry, NetworkTracker, StartError};
use crate::process::ProcessRow;
#[cfg(windows)]
use crate::process::ProcessTracker;
use crate::sessions::LogonSession;
#[cfg(windows)]
use crate::sessions::SessionTracker;
#[cfg(windows)]
use crate::system::SystemTracker;
use crate::system::{CompressionStore, CycleUsage, SystemStats};

/// Source of host-wide system metrics, sessions, and memory compression counters.
pub trait SystemSource {
    fn sample(&mut self) -> SystemStats;
    fn logical_cpus(&self) -> u32;
    fn precise_idle_fraction(&self) -> Option<f64>;
    fn compression_store(&self) -> Option<CompressionStore>;
    /// Threads and handles of the whole system, read now. Slow: only for a
    /// sample whose processes could not be counted.
    fn thread_and_handle_counts(&self) -> Option<(u32, u32)>;
    fn sessions(&mut self) -> Vec<LogonSession>;
}

/// Source of process rows, idle-cycle usage, and taskbar windows.
pub trait ProcessSource {
    fn sample_started(&self) -> Option<Instant>;
    fn set_extra_counters(&mut self, rows: crate::ExtraCounters);
    fn set_background(&mut self, _background: bool) {}
    fn prefetch(&mut self, _logical_cpus: u32) {}
    fn sample(&mut self, logical_cpus: u32, precise_idle_fraction: Option<f64>) -> Vec<ProcessRow>;
    fn cycle_usage(&self) -> Option<&CycleUsage>;
    /// Threads and handles of the whole system, the idle process's included,
    /// as counted by a query that started for the latest sample.
    fn thread_and_handle_counts(&self) -> Option<(u32, u32)>;
    fn taskbar_windows(&self) -> Vec<TaskbarWindow>;
    fn window_scan(&self) -> crate::app_windows::WindowScan {
        crate::app_windows::WindowScan {
            taskbar: self.taskbar_windows(),
            ..Default::default()
        }
    }
    /// Raw creation time, whether the PID is held open, and the first
    /// observation of this instance in the current run of snapshots.
    fn instance(&self, _pid: u32) -> Option<(NtBirthTicks, bool, Instant)> {
        None
    }
}

/// Source of per-process GPU engine activity and memory residency.
pub trait GpuSource {
    fn sample(&mut self) -> HashMap<u32, ProcessGpu>;
    /// Asynchronous sources retain the original start time on repeated reads.
    /// Synchronous sources use the time immediately before `sample`.
    fn reading_started(&self) -> Option<Instant> {
        None
    }
    fn memory_available(&self) -> [bool; 2];
    fn unknown_adapters(&self) -> &HashSet<u64>;
    fn set_adapters(&mut self, adapters: GpuAdapters);
    fn is_stopped(&self) -> bool {
        false
    }
    /// Recreates the tracker when adapters appear after starting with none.
    fn from_adapters(_adapters: GpuAdapters) -> Option<Self>
    where
        Self: Sized,
    {
        None
    }
}

/// Source of device-level hardware telemetry and GPU adapter enumeration.
pub trait HardwareSource {
    fn sample(&mut self, busy_gpus: &[u64]) -> Hardware;
    fn gpu_node_engine(&self, luid: u64, node: u32) -> Option<usize>;
    /// What the last sample found processes to compute, where Windows may not count it.
    fn gpu_compute_use(&self) -> &[crate::hardware::ComputeUse] {
        &[]
    }
    fn refresh_gpus(&mut self, unknown: &HashSet<u64>);
    fn gpu_adapters(&self) -> GpuAdapters;
    fn gpu_needs_refresh(&self) -> bool {
        false
    }
}

#[cfg(windows)]
pub struct WinSystemSource {
    system: SystemTracker,
    sessions: SessionTracker,
}

#[cfg(windows)]
impl WinSystemSource {
    pub fn new() -> Self {
        Self {
            system: startup_phase("collector.system", SystemTracker::new),
            sessions: startup_phase("collector.sessions", SessionTracker::new),
        }
    }
}

#[cfg(windows)]
impl Default for WinSystemSource {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
impl SystemSource for WinSystemSource {
    fn sample(&mut self) -> SystemStats {
        sample_phase("system", || self.system.sample())
    }

    fn logical_cpus(&self) -> u32 {
        self.system.logical_cpus()
    }

    fn precise_idle_fraction(&self) -> Option<f64> {
        self.system.precise_idle_fraction()
    }

    fn compression_store(&self) -> Option<CompressionStore> {
        crate::system::compression_store()
    }

    fn thread_and_handle_counts(&self) -> Option<(u32, u32)> {
        sample_phase(
            "thread-handle-counts",
            crate::system::thread_and_handle_counts,
        )
    }

    fn sessions(&mut self) -> Vec<LogonSession> {
        sample_phase("sessions", || self.sessions.sample())
    }
}

#[cfg(windows)]
impl ProcessSource for ProcessTracker {
    fn sample_started(&self) -> Option<Instant> {
        ProcessTracker::sample_started(self)
    }

    fn set_extra_counters(&mut self, rows: crate::ExtraCounters) {
        ProcessTracker::set_extra_counters(self, rows);
    }

    fn set_background(&mut self, background: bool) {
        ProcessTracker::set_background(self, background);
    }

    fn prefetch(&mut self, logical_cpus: u32) {
        ProcessTracker::prefetch(self, logical_cpus);
    }

    fn sample(&mut self, logical_cpus: u32, precise_idle_fraction: Option<f64>) -> Vec<ProcessRow> {
        ProcessTracker::sample(self, logical_cpus, precise_idle_fraction)
    }

    fn cycle_usage(&self) -> Option<&CycleUsage> {
        ProcessTracker::cycle_usage(self)
    }

    fn thread_and_handle_counts(&self) -> Option<(u32, u32)> {
        ProcessTracker::thread_and_handle_counts(self)
    }

    fn taskbar_windows(&self) -> Vec<TaskbarWindow> {
        sample_phase("app-windows", app_windows::windows)
    }

    fn window_scan(&self) -> crate::app_windows::WindowScan {
        sample_phase("app-windows", app_windows::scan)
    }

    fn instance(&self, pid: u32) -> Option<(NtBirthTicks, bool, Instant)> {
        ProcessTracker::instance(self, pid)
    }
}

#[cfg(windows)]
impl GpuSource for GpuProcessTracker {
    fn sample(&mut self) -> HashMap<u32, ProcessGpu> {
        GpuProcessTracker::sample(self)
    }

    fn reading_started(&self) -> Option<Instant> {
        GpuProcessTracker::reading_started(self)
    }

    fn memory_available(&self) -> [bool; 2] {
        GpuProcessTracker::memory_available(self)
    }

    fn unknown_adapters(&self) -> &HashSet<u64> {
        GpuProcessTracker::unknown_adapters(self)
    }

    fn set_adapters(&mut self, adapters: GpuAdapters) {
        GpuProcessTracker::set_adapters(self, adapters);
    }

    fn is_stopped(&self) -> bool {
        GpuProcessTracker::is_stopped(self)
    }

    fn from_adapters(adapters: GpuAdapters) -> Option<Self> {
        GpuProcessTracker::new(adapters)
    }
}

#[cfg(windows)]
impl HardwareSource for HardwareTracker {
    fn sample(&mut self, busy_gpus: &[u64]) -> Hardware {
        HardwareTracker::sample(self, BusyGpuSet(busy_gpus))
    }

    fn gpu_node_engine(&self, luid: u64, node: u32) -> Option<usize> {
        HardwareTracker::gpu_node_engine(self, luid, node)
    }

    fn gpu_compute_use(&self) -> &[crate::hardware::ComputeUse] {
        HardwareTracker::gpu_compute_use(self)
    }

    fn refresh_gpus(&mut self, unknown: &HashSet<u64>) {
        HardwareTracker::refresh_gpus(self, unknown);
    }

    fn gpu_adapters(&self) -> GpuAdapters {
        HardwareTracker::gpu_adapters(self)
    }

    fn gpu_needs_refresh(&self) -> bool {
        HardwareTracker::gpu_needs_refresh(self)
    }
}

#[cfg(windows)]
pub type Collector =
    CollectorWith<WinSystemSource, ProcessTracker, GpuProcessTracker, HardwareTracker>;

/// Local ETW only. The service can supply readings independently of this state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LocalNetworkState {
    #[default]
    Unknown,
    Starting,
    Running,
    AccessDenied,
    SystemLoggersFull,
    SessionsFull,
    ProviderLimit,
    Other(u32),
    Stopped,
}

#[cfg(windows)]
impl From<NetworkFailure> for LocalNetworkState {
    fn from(reason: NetworkFailure) -> Self {
        match reason {
            NetworkFailure::AccessDenied => Self::AccessDenied,
            NetworkFailure::SystemLoggersFull => Self::SystemLoggersFull,
            NetworkFailure::SessionsFull => Self::SessionsFull,
            NetworkFailure::ProviderLimit => Self::ProviderLimit,
            NetworkFailure::Other(code) => Self::Other(code),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    pub seq: u64,
    /// Unix ms when the sample was taken.
    #[serde(deserialize_with = "crate::serde_intern::flex_i64")]
    pub timestamp: i64,
    pub system: SystemStats,
    pub hardware: Hardware,
    pub processes: Vec<ProcessRow>,
    /// Processes that appear to leak handles or processes (`leaks.rs`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub leaks: Vec<Leak>,
    /// The sessions a user is signed in to: a process belongs to the user of
    /// its session, and to the system where its session is not listed.
    pub sessions: Vec<LogonSession>,
    /// Show per-process network readings. An elevated host reserves the column
    /// during local startup, before any rates are available.
    pub process_network: bool,
    pub local_network: LocalNetworkState,
    /// The windows the taskbar shows buttons for, front to back
    /// (`app_windows::windows`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<crate::app_windows::TaskbarWindow>,
}

/// Snapshot in progress whose integrated-GPU supplement is deferred until
/// external service enrichment (such as kernel sensors) has run.
pub struct SnapshotBuilder(Snapshot);

impl SnapshotBuilder {
    pub fn snapshot_mut(&mut self) -> &mut Snapshot {
        &mut self.0
    }

    pub fn seal(mut self) -> Snapshot {
        self.0.hardware.supplement_integrated_gpu();
        self.0
    }
}

#[cfg(windows)]
struct LocalNetwork<T = NetworkTracker> {
    tracker: Option<T>,
    state: LocalNetworkState,
    elevated: bool,
    name: String,
    ownership: Option<fn(bool)>,
    retry: NetworkRetry,
    retry_quota: bool,
    restart_at: Option<Instant>,
    started_at: Option<Instant>,
    restarts: u32,
}

#[cfg(windows)]
impl<T: LocalTrace> LocalNetwork<T> {
    const MAX_RESTARTS: u32 = 5;

    fn new() -> Self {
        Self {
            tracker: None,
            state: LocalNetworkState::Unknown,
            elevated: false,
            name: String::new(),
            ownership: None,
            retry: NetworkRetry::default(),
            retry_quota: false,
            restart_at: None,
            started_at: None,
            restarts: 0,
        }
    }

    fn defer(&mut self, name: &str, elevated: bool, ownership: fn(bool)) {
        if self.state == LocalNetworkState::Unknown {
            self.name = name.to_owned();
            self.elevated = elevated;
            self.ownership = Some(ownership);
            self.state = LocalNetworkState::Starting;
        }
    }

    fn start(
        &mut self,
        now: Instant,
        factory: impl FnOnce(&str) -> Result<T, StartError>,
    ) -> Result<(), NetworkFailure> {
        self.restart_at = None;
        self.retry_quota = false;
        match self.retry.start_local_with(&self.name, now, factory) {
            Ok(tracker) => {
                self.tracker = Some(tracker);
                self.started_at = Some(now);
                self.state = LocalNetworkState::Running;
                if let Some(owned) = self.ownership {
                    owned(true);
                }
                Ok(())
            }
            Err(reason) => {
                self.state = reason.into();
                self.retry_quota =
                    reason.is_quota() && self.elevated && self.restarts < Self::MAX_RESTARTS;
                if !reason.is_quota()
                    && reason != NetworkFailure::AccessDenied
                    && (1..Self::MAX_RESTARTS).contains(&self.restarts)
                {
                    self.restart_at = Some(now + Duration::from_secs(60));
                }
                Err(reason)
            }
        }
    }

    fn poll(&mut self, now: Instant, factory: impl FnOnce(&str) -> Result<T, StartError>) {
        let restart = self.restart_at.is_some_and(|due| now >= due);
        let quota = self.retry_quota && self.retry.due(now);
        if self.state != LocalNetworkState::Starting && !restart && !quota {
            return;
        }
        // Initial quota retries have no cap. Once a consumer has stopped, a
        // failed restart still counts against the cap if it hits a quota.
        if restart || self.restarts > 0 {
            self.restarts += 1;
        }
        let _ = self.start(now, factory);
    }

    fn sample(&mut self, processes: &mut [ProcessRow], now: Instant) -> bool {
        let Some(tracker) = &mut self.tracker else {
            return self.elevated && self.state == LocalNetworkState::Starting;
        };
        if !tracker.sample(processes) {
            self.tracker = None;
            self.state = LocalNetworkState::Stopped;
            if let Some(owned) = self.ownership {
                owned(false);
            }
            self.started_at = None;
            if self.restarts < Self::MAX_RESTARTS {
                let seconds = match self.restarts {
                    0 => 10,
                    1 => 30,
                    _ => 60,
                };
                self.restart_at = Some(now + Duration::from_secs(seconds));
            }
            return false;
        }
        if self.restarts > 0
            && self
                .started_at
                .is_some_and(|at| now.duration_since(at) >= Duration::from_secs(600))
        {
            self.restarts = 0;
        }
        true
    }
}

pub struct CollectorWith<S, P, G, H> {
    system: S,
    processes: P,
    leaks: LeakTracker,
    /// When each taskbar window that has not responded since stopped.
    hung_windows: crate::app_windows::HungWindows,
    #[cfg(windows)]
    window_icons: Option<window_icons::Resolver>,
    /// Live process instances `(pid, create_time)` that have owned a taskbar
    /// window (or detached from an exited external console host) in at least
    /// one sample (sticky detachment after minimizing to tray).
    had_app_windows: HashSet<(u32, crate::identity::ProcessBirthMs)>,
    /// Live process instances `(pid, create_time)` whose visible
    /// `PseudoConsoleWindow` was owned by `(host_pid, host_create_time)`, kept
    /// sticky while both instances stay alive so hiding a terminal to the tray
    /// does not bounce hosted CLI processes back under their launcher.
    console_hosts:
        HashMap<(u32, crate::identity::ProcessBirthMs), (u32, crate::identity::ProcessBirthMs)>,
    hardware: H,
    /// Per-process GPU usage, absent without an adapter the performance page lists.
    gpu_processes: Option<G>,
    /// When the GPUs were last enumerated again.
    gpus_enumerated: Option<Instant>,
    #[cfg(windows)]
    network: LocalNetwork,
    /// `GPU 0 - 3D` labels by adapter LUID and engine, shared by every process.
    engine_labels: HashMap<(u64, Arc<str>), Arc<str>>,
    engine_ids: HashMap<(u64, u32, u32), Arc<str>>,
    gpu_index: Vec<(u64, usize)>,
    gpu_totals: HashMap<(u64, u32, u32), f32>,
    /// By PID, the instance that had it as the counters were read
    /// (`ProcessSource::instance`).
    gpu_owners: HashMap<u32, (NtBirthTicks, bool)>,
    seq: u64,
}

#[cfg(windows)]
impl Collector {
    /// Creates a collector and takes a priming sample, so the first real
    /// snapshot already has meaningful rates.
    pub fn new(meta: Arc<MetaStore>) -> Self {
        Self::with_counter_start(meta, false)
    }

    /// Keep rate baselines but let optional PDH providers finish opening
    /// after the task manager's first snapshot if they are not ready yet.
    pub fn for_task_manager(meta: Arc<MetaStore>) -> Self {
        Self::with_counter_start(meta, true)
    }

    fn with_counter_start(meta: Arc<MetaStore>, defer_counters: bool) -> Self {
        let system = WinSystemSource::new();
        let mut processes =
            startup_phase("collector.processes", || ProcessTracker::new(meta.clone()));
        startup_phase("collector.prime-processes", || {
            processes.sample(system.logical_cpus(), system.precise_idle_fraction())
        });
        let hardware = startup_phase("collector.hardware", || {
            HardwareTracker::with_counter_start(defer_counters)
        });
        // Processes are measured on the adapters the performance page lists.
        let mut gpu_processes = startup_phase("collector.gpu-pdh", || {
            GpuProcessTracker::new(hardware.gpu_adapters())
        });
        if defer_counters && let Some(tracker) = &mut gpu_processes {
            tracker.defer_counter_init();
        }
        let mut collector = Self::with_sources(system, processes, hardware, gpu_processes);
        collector.window_icons = window_icons::Resolver::new(meta);
        collector
    }

    /// Has the rows tell their files' signatures, as `store` checks them.
    pub fn set_signatures(&mut self, store: Arc<crate::signatures::SignatureStore>) {
        self.processes.set_signatures(store);
    }

    /// Resolve process accounts only while the user name column is selected.
    pub fn set_process_user_names(&mut self, enabled: bool) {
        self.processes.set_user_names(enabled, None);
    }

    /// The host supplies its verified service lookup. Only missing process
    /// accounts reach it, on the same worker as the local WTS enumeration.
    pub fn set_process_user_names_with(
        &mut self,
        enabled: bool,
        lookup: crate::process::users::Lookup,
    ) {
        self.processes.set_user_names(enabled, Some(lookup));
    }

    /// Standalone probes start the reader immediately.
    pub fn enable_process_network(&mut self, session_name: &str) -> bool {
        if self.network.tracker.is_some() {
            return true;
        }
        self.network.name = session_name.to_owned();
        self.network.elevated = crate::privilege::is_elevated();
        self.network
            .start(Instant::now(), NetworkTracker::try_start)
            .is_ok()
    }

    /// Reserve the local decision until the sampler publishes its first snapshot.
    pub fn defer_process_network(&mut self, name: &str, elevated: bool, ownership: fn(bool)) {
        self.network.defer(name, elevated, ownership);
    }

    /// The local restart schedule runs independently of service coverage.
    pub fn poll_process_network(&mut self) -> LocalNetworkState {
        self.network.poll(Instant::now(), NetworkTracker::try_start);
        self.network.state
    }
}

impl<S, P, G, H> CollectorWith<S, P, G, H>
where
    S: SystemSource,
    P: ProcessSource,
    G: GpuSource,
    H: HardwareSource,
{
    pub fn with_sources(system: S, processes: P, hardware: H, gpu_processes: Option<G>) -> Self {
        Self {
            system,
            processes,
            leaks: LeakTracker::new(),
            hung_windows: Default::default(),
            #[cfg(windows)]
            window_icons: None,
            had_app_windows: HashSet::new(),
            console_hosts: HashMap::new(),
            hardware,
            gpu_processes,
            gpus_enumerated: None,
            #[cfg(windows)]
            network: LocalNetwork::new(),
            engine_labels: HashMap::new(),
            engine_ids: HashMap::new(),
            gpu_index: Vec::new(),
            gpu_totals: HashMap::new(),
            gpu_owners: HashMap::new(),
            seq: 0,
        }
    }

    /// Start of the latest accepted process query, retained while a query is
    /// pending or fails. Roster-only updates do not advance this observation.
    pub fn process_sample_started(&self) -> Option<Instant> {
        self.processes.sample_started()
    }

    /// Which process rows carry the counters only optional columns and the
    /// details pane show (`ProcessRow::extra`), from the next sample on.
    pub fn set_extra_counters(&mut self, rows: crate::ExtraCounters) {
        self.processes.set_extra_counters(rows);
    }

    /// Marks whether the host window is hidden or minimized so background
    /// ticks avoid per-process priority queries unused by monitors or history.
    pub fn set_background(&mut self, background: bool) {
        self.processes.set_background(background);
        #[cfg(windows)]
        if let Some(icons) = &mut self.window_icons {
            icons.background = background;
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        self.sample_unsealed().seal()
    }

    pub fn sample_unsealed(&mut self) -> SnapshotBuilder {
        // The GPU counters name processes by PID alone. They are read first,
        // so the process snapshot started below shows which instance still
        // has each PID after the read; `gpu_owners` notes which had it before.
        let poll_started = Instant::now();
        let gpu_usage = sample_phase("gpu-processes", || {
            self.gpu_processes
                .as_mut()
                .map(|tracker| (tracker.sample(), tracker.memory_available()))
        });
        let gpu_read = Instant::now();
        self.gpu_owners.clear();
        if let Some((usage, _)) = &gpu_usage {
            // A delayed or repeated PDH reading can predate the previous
            // process snapshot, even when that snapshot holds a handle now.
            let started = self
                .gpu_processes
                .as_ref()
                .and_then(GpuSource::reading_started)
                .unwrap_or(poll_started);
            let processes = &self.processes;
            self.gpu_owners.extend(usage.keys().filter_map(|&pid| {
                let (birth, held, first_seen) = processes.instance(pid)?;
                (first_seen <= started).then_some((pid, (birth, held)))
            }));
        }
        let reserve = self.gpu_owners.len() + 16;
        if self.gpu_owners.capacity() > reserve * 2 {
            self.gpu_owners.shrink_to(reserve);
        }
        let mut system = self.system.sample();
        let logical_cpus = self.system.logical_cpus();
        let precise_idle = self.system.precise_idle_fraction();
        self.processes.prefetch(logical_cpus);
        let busy_gpus = gpu_usage
            .as_ref()
            .map(|(usage, _)| busy_gpu_luids(usage))
            .unwrap_or_default();
        let mut hardware = self.hardware.sample(&busy_gpus);
        let mut processes = sample_phase("processes", || {
            self.processes.sample(logical_cpus, precise_idle)
        });
        if let Some((mut usage, available)) = gpu_usage {
            add_compute_use(&mut usage, self.hardware.gpu_compute_use());
            // A late reply from a query started before the read shows nothing
            // of who had the PIDs after it.
            let listed_after_read = self
                .processes
                .sample_started()
                .is_some_and(|started| started >= gpu_read);
            self.attach_gpu_usage(
                usage,
                available,
                listed_after_read,
                &mut processes,
                &mut hardware,
            );
        }
        self.follow_gpu_changes();
        #[cfg(windows)]
        let (process_network, local_network) = {
            let visible = self.network.sample(&mut processes, Instant::now());
            (visible, self.network.state)
        };
        #[cfg(not(windows))]
        let (process_network, local_network) = (false, LocalNetworkState::Unknown);

        let sessions = self.system.sessions();

        let scan = self.processes.window_scan();
        let mut windows = scan.taskbar;
        self.hung_windows.carry(&mut windows);
        #[cfg(windows)]
        if let Some(icons) = &mut self.window_icons {
            icons.update(&mut processes, &windows, |pid| {
                self.processes.instance(pid).map(|i| i.0)
            });
        }
        let apps: HashSet<u32> = windows.iter().map(|w| w.pid).collect();
        let mut host_lookup: HashMap<u32, (crate::identity::ProcessBirthMs, u32, usize)> =
            HashMap::new();
        if !scan.console_hosts.is_empty()
            || !self.console_hosts.is_empty()
            || !scan.hidden_app_pids.is_empty()
        {
            host_lookup.reserve(processes.len());
            for (i, p) in processes.iter().enumerate() {
                if p.pid == 0 || p.pid == 4 {
                    continue;
                }
                let entry = (p.create_time, p.session_id, i);
                host_lookup
                    .entry(p.pid)
                    .and_modify(|prev| {
                        if processes[prev.2].stale && !p.stale {
                            *prev = entry;
                        }
                    })
                    .or_insert(entry);
            }
        }
        let mut hidden = scan.hidden_app_pids;
        let find = |pid: &u32| host_lookup.get(pid).map(|entry| &processes[entry.2]);
        hidden.retain(|pid| {
            find(pid).is_some_and(|p| {
                find(&p.ppid).is_some_and(|parent| hidden_apps::independent(p, parent))
            })
        });
        let mut live_windowed =
            HashSet::with_capacity(self.had_app_windows.len().min(processes.len()));
        let mut live_console_hosts =
            HashSet::with_capacity(self.console_hosts.len().min(processes.len()));
        for p in &mut processes {
            p.app_window = apps.contains(&p.pid);
            let instance = p.create_time.is_known().then_some((p.pid, p.create_time));
            p.console_host_pid = if let Some(&host_pid) = scan.console_hosts.get(&p.pid) {
                match host_lookup.get(&host_pid) {
                    Some(&(host_birth, host_session, _)) if host_session == p.session_id => {
                        if let Some(key) = instance
                            && host_birth.is_known()
                        {
                            self.console_hosts.insert(key, (host_pid, host_birth));
                            live_console_hosts.insert(key);
                        }
                        Some(host_pid)
                    }
                    // Host not yet in this process snapshot (cold-start
                    // Default Terminal) or just exited: still report an
                    // external host so Stage 5 does not re-attach to the
                    // launcher.
                    None if host_pid != p.ppid => {
                        if let Some(key) = instance
                            && self
                                .console_hosts
                                .get(&key)
                                .is_some_and(|&(prev, _)| prev == host_pid)
                        {
                            live_console_hosts.insert(key);
                        }
                        Some(host_pid)
                    }
                    _ => None,
                }
            } else if let Some(key) = instance
                && let Some(&(host_pid, host_birth)) = self.console_hosts.get(&key)
            {
                if host_lookup
                    .get(&host_pid)
                    .is_some_and(|&(birth, session, _)| {
                        birth == host_birth && session == p.session_id
                    })
                {
                    live_console_hosts.insert(key);
                    Some(host_pid)
                } else {
                    if host_pid != p.ppid {
                        self.had_app_windows.insert(key);
                    }
                    None
                }
            } else {
                None
            };
            let sticky = match instance {
                Some(key) if p.app_window => {
                    self.had_app_windows.insert(key);
                    live_windowed.insert(key);
                    true
                }
                Some(key) if self.had_app_windows.contains(&key) => {
                    live_windowed.insert(key);
                    true
                }
                _ => false,
            };
            // A hidden window alone never becomes sticky or overrides a terminal host.
            p.window_detached = sticky
                || scan.visible_pids.contains(&p.pid)
                || (!p.stale && p.console_host_pid.is_none() && hidden.contains(&p.pid));
        }
        self.had_app_windows
            .retain(|key| live_windowed.contains(key));
        let reserve = self.had_app_windows.len() + 32;
        if self.had_app_windows.capacity() > reserve * 2 {
            self.had_app_windows.shrink_to(reserve);
        }
        self.console_hosts
            .retain(|key, _| live_console_hosts.contains(key));
        let reserve = self.console_hosts.len() + 32;
        if self.console_hosts.capacity() > reserve * 2 {
            self.console_hosts.shrink_to(reserve);
        }

        // Asking Windows for the totals takes longer than the process query
        // that has just counted them: only without either reading.
        let counts = self.processes.thread_and_handle_counts().or_else(|| {
            (system.thread_count == 0)
                .then(|| self.system.thread_and_handle_counts())
                .flatten()
        });
        if let Some((threads, handles)) = counts {
            system.thread_count = threads;
            system.handle_count = handles;
        }
        // Where the processor clock checks out, total and per-processor usage
        // come from idle cycles over the processes' own interval: the time
        // counters' figures stay only where it does not.
        system.finish_with_processes(
            self.processes.cycle_usage(),
            self.system.compression_store(),
            &processes,
        );

        self.seq += 1;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default();
        self.leaks.observe(timestamp, &processes);
        SnapshotBuilder(Snapshot {
            seq: self.seq,
            timestamp,
            system,
            hardware,
            processes,
            leaks: self.leaks.findings().to_vec(),
            sessions,
            process_network,
            local_network,
            windows,
        })
    }

    /// Re-enumerates GPUs when PDH reports an unknown LUID (driver restart or
    /// hot-plug), when an existing adapter stops answering (eGPU unplug / TDR),
    /// or periodically when starting with zero hardware GPUs; at most every 10s.
    fn follow_gpu_changes(&mut self) {
        #[cfg(windows)]
        if crate::standby::active().is_none() {
            return;
        }
        const INTERVAL: Duration = Duration::from_secs(10);
        let unknown = self
            .gpu_processes
            .as_ref()
            .map(G::unknown_adapters)
            .cloned()
            .unwrap_or_default();
        if unknown.is_empty() && !self.hardware.gpu_needs_refresh() {
            return;
        }
        if self
            .gpus_enumerated
            .is_some_and(|at| at.elapsed() < INTERVAL)
        {
            return;
        }
        self.gpus_enumerated = Some(Instant::now());
        sample_phase("gpu-enumerate", || self.hardware.refresh_gpus(&unknown));
        let adapters = self.hardware.gpu_adapters();
        // Labels carry adapter numbers, which follow the new order.
        self.engine_labels.clear();
        self.engine_ids.clear();
        if adapters.listed.is_empty() && adapters.npus.is_empty() {
            self.gpu_processes = None;
        } else if let Some(tracker) = &mut self.gpu_processes
            && !tracker.is_stopped()
        {
            tracker.set_adapters(adapters);
        } else {
            self.gpu_processes = G::from_adapters(adapters);
        }
    }

    /// `listed_after_read`: the process snapshot whose rows are not reused
    /// started after the counters were read.
    fn attach_gpu_usage(
        &mut self,
        mut usage: HashMap<u32, ProcessGpu>,
        available: [bool; 2],
        listed_after_read: bool,
        processes: &mut [ProcessRow],
        hardware: &mut Hardware,
    ) {
        if usage.is_empty() && !available.iter().any(|available| *available) {
            return;
        }
        // Adapters are numbered as on the performance page.
        self.gpu_index.clear();
        self.gpu_index.extend(
            hardware
                .gpus
                .iter()
                .enumerate()
                .filter_map(|(i, g)| g.info.id.parse().ok().map(|id| (id, i))),
        );
        let lookup_adapter = |index: &[(u64, usize)], luid: u64| {
            index.iter().find(|&&(id, _)| id == luid).map(|&(_, i)| i)
        };
        // Aggregate the same query window by physical node. Taking the maximum
        // of already-reduced process percentages would lose secondary engines.
        self.gpu_totals.clear();
        for engine in usage.values().flat_map(|g| &g.engines) {
            let total = self
                .gpu_totals
                .entry((engine.luid, engine.physical, engine.node))
                .or_default();
            *total = (*total + engine.util).min(100.0);
        }
        for (&(luid, physical, node), &util) in &self.gpu_totals {
            // The driver's reading for the whole card is there already.
            if node == NVIDIA_CORE_NODE {
                continue;
            }
            if let Some(i) = lookup_adapter(&self.gpu_index, luid) {
                let engine = if physical == 0 {
                    self.hardware.gpu_node_engine(luid, node)
                } else {
                    None
                };
                hardware.gpus[i].include_process_engine(engine, util);
            }
        }
        let reserve = self.gpu_totals.len() + 16;
        if self.gpu_totals.capacity() > reserve * 2 {
            self.gpu_totals.shrink_to(reserve);
        }
        for p in processes {
            p.gpu_dedicated = available[0].then_some(0);
            p.gpu_shared = available[1].then_some(0);
            let Some(g) = usage.remove(&p.pid) else {
                continue;
            };
            // The PID may have passed from one process to another around the
            // read. The row's instance had it throughout when it was held open
            // from before the read until after it, or listed with it both
            // before the read and in a snapshot started after it. Any other
            // row, new or with the PID's previous owner, skips this round.
            let owned = self.gpu_owners.get(&p.pid).is_some_and(|&(birth, held)| {
                !p.counters_pending
                    && birth.to_birth_ms() == p.create_time
                    && (held || (listed_after_read && !p.sample_reused))
                    && self
                        .processes
                        .instance(p.pid)
                        .is_some_and(|(after, _, _)| after == birth)
            });
            if !owned {
                continue;
            }
            p.gpu = g.util;
            if !g.npu_engines.is_empty() {
                p.npu = crate::gpu_process::NpuUsage::from_counters(g.npu_engines, |luid| {
                    hardware
                        .npus
                        .iter()
                        .position(|n| n.id.parse::<u64>() == Ok(luid))
                });
            }
            p.gpu_dedicated = g.dedicated;
            p.gpu_shared = g.shared;
            p.gpu_engine = g.engine.as_ref().map(|(luid, name)| {
                self.engine_labels
                    .entry((*luid, name.clone()))
                    .or_insert_with(|| match lookup_adapter(&self.gpu_index, *luid) {
                        Some(i) => format!("GPU {i} - {name}").into(),
                        None => name.clone(),
                    })
                    .clone()
            });
            for engine in g.engines {
                let adapter_index = lookup_adapter(&self.gpu_index, engine.luid);
                let name = self
                    .engine_labels
                    .entry((engine.luid, engine.name.clone()))
                    .or_insert_with(|| match adapter_index {
                        Some(i) => format!("GPU {i} - {}", engine.name).into(),
                        None => engine.name.clone(),
                    })
                    .clone();
                let id = self
                    .engine_ids
                    .entry((engine.luid, engine.physical, engine.node))
                    .or_insert_with(|| {
                        format!("{}:{}:{}", engine.luid, engine.physical, engine.node).into()
                    })
                    .clone();
                p.gpu_engines.push(GpuEngineUsage {
                    id,
                    name,
                    util: engine.util,
                });
            }
        }
    }
}

/// Adds the driver's reading of processes that only compute, as an engine of
/// its own. Every such process has GPU memory and so is in `usage`, which also
/// settles whose PID it is.
fn add_compute_use(usage: &mut HashMap<u32, ProcessGpu>, compute: &[crate::hardware::ComputeUse]) {
    for c in compute {
        let Some(process) = usage.get_mut(&c.pid) else {
            continue;
        };
        let name: Arc<str> = NVIDIA_CORE.into();
        if c.util > process.util {
            process.util = c.util;
            process.engine = Some((c.luid, name.clone()));
        }
        process.engines.push(crate::gpu_process::ProcessGpuEngine {
            luid: c.luid,
            physical: 0,
            node: NVIDIA_CORE_NODE,
            name,
            util: c.util,
        });
    }
}

fn busy_gpu_luids(usage: &HashMap<u32, ProcessGpu>) -> Vec<u64> {
    let mut luids: Vec<u64> = usage
        .values()
        .flat_map(|g| &g.engines)
        .filter(|e| e.util > 0.0)
        .map(|e| e.luid)
        .collect();
    luids.sort_unstable();
    luids.dedup();
    luids
}

#[cfg(all(test, windows))]
mod network_tests {
    use super::*;
    use crate::net_process::Stage;

    struct FakeTrace(bool);

    impl LocalTrace for FakeTrace {
        fn source_name(&self) -> &'static str {
            "test"
        }

        fn sample(&mut self, _: &mut [ProcessRow]) -> bool {
            self.0
        }
    }

    fn pending(elevated: bool) -> LocalNetwork<FakeTrace> {
        let mut network = LocalNetwork::new();
        network.defer("test", elevated, |_| {});
        network
    }

    fn failure(code: u32) -> StartError {
        StartError {
            system: (Stage::StartSystem, 1450),
            manifest: (Stage::EnableProvider, code),
        }
    }

    fn unexpected(_: &str) -> Result<FakeTrace, StartError> {
        panic!("unexpected local start")
    }

    #[test]
    fn access_denied_hides_the_column_and_ends_local_attempts() {
        let now = Instant::now();
        for elevated in [true, false] {
            let mut local = pending(elevated);
            local.poll(now, |_| Err(failure(5)));
            assert!(!local.sample(&mut [], now));
            assert_eq!(local.state, LocalNetworkState::AccessDenied);
            local.poll(now + Duration::from_secs(3600), unexpected);
        }
    }

    #[test]
    fn only_elevated_hosts_retry_quota_failures_and_only_when_due() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut standard = pending(false);
        standard.poll(start, |_| Err(failure(1450)));
        assert_eq!(standard.state, LocalNetworkState::ProviderLimit);
        standard.poll(at(3600), unexpected);

        let mut local = pending(true);
        for seconds in [0, 30, 90, 210, 510, 1110] {
            if seconds > 0 {
                local.poll(at(seconds - 1), unexpected);
            }
            let mut attempted = false;
            local.poll(at(seconds), |_| {
                attempted = true;
                Err(failure(1450))
            });
            assert!(attempted);
            assert_eq!(local.state, LocalNetworkState::ProviderLimit);
        }
        local.poll(at(1709), unexpected);
        local.poll(at(1710), |_| Ok(FakeTrace(true)));
        assert_eq!(local.state, LocalNetworkState::Running);
        assert!(local.sample(&mut [], at(1710)));
        local.poll(at(3600), unexpected);
    }

    #[test]
    fn stopped_consumers_restart_at_most_five_times() {
        let mut now = Instant::now();
        let mut local = pending(true);
        local.poll(now, |_| Ok(FakeTrace(false)));
        for delay in [10, 30, 60, 60, 60] {
            assert!(!local.sample(&mut [], now));
            assert_eq!(local.state, LocalNetworkState::Stopped);
            now += Duration::from_secs(delay);
            local.poll(now - Duration::from_millis(1), unexpected);
            local.poll(now, |_| Ok(FakeTrace(false)));
            assert_eq!(local.state, LocalNetworkState::Running);
        }
        assert!(!local.sample(&mut [], now));
        local.poll(now + Duration::from_secs(3600), unexpected);
    }

    #[test]
    fn restart_failures_are_bounded_and_access_denied_ends_restarts() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        for (code, attempts) in [
            (5, &[10][..]),
            (87, &[10, 70, 130, 190, 250]),
            (1450, &[10, 40, 100, 220, 520]),
        ] {
            let mut local = pending(true);
            local.poll(start, |_| Ok(FakeTrace(false)));
            assert!(!local.sample(&mut [], start));
            for &seconds in attempts {
                local.poll(at(seconds - 1), unexpected);
                local.poll(at(seconds), |_| Err(failure(code)));
                assert_eq!(local.state, LocalNetworkState::from(failure(code).reason()));
            }
            assert_eq!(local.restarts as usize, attempts.len());
            local.poll(at(3600), unexpected);
        }
    }

    #[test]
    fn healthy_session_restores_the_short_restart_delay() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut local = pending(true);
        local.poll(start, |_| Ok(FakeTrace(false)));
        assert!(!local.sample(&mut [], start));
        local.poll(at(10), |_| Ok(FakeTrace(true)));
        assert!(local.sample(&mut [], at(610)));
        local.tracker.as_mut().unwrap().0 = false;
        assert!(!local.sample(&mut [], at(611)));
        local.poll(at(620), unexpected);
        local.poll(at(621), |_| Ok(FakeTrace(true)));
        assert_eq!(local.state, LocalNetworkState::Running);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_use_is_an_engine_of_its_own_and_only_for_processes_windows_lists() {
        use crate::hardware::ComputeUse;
        let drawn = |util| ProcessGpu {
            util,
            engine: Some((11, "3D".into())),
            ..Default::default()
        };
        let mut usage = HashMap::from([(1, drawn(0.0)), (2, drawn(73.0))]);
        let compute = [(1, 54.0), (2, 40.0), (3, 20.0)].map(|(pid, util)| ComputeUse {
            luid: 11,
            pid,
            util,
        });
        super::add_compute_use(&mut usage, &compute);
        assert_eq!(usage.len(), 2);
        let busiest = |pid: u32| {
            (
                usage[&pid].util,
                usage[&pid].engine.as_ref().unwrap().1.to_string(),
            )
        };
        assert_eq!(busiest(1), (54.0, NVIDIA_CORE.to_owned()));
        assert_eq!(busiest(2), (73.0, "3D".to_owned()));
        for pid in [1, 2] {
            assert_eq!(usage[&pid].engines[0].node, NVIDIA_CORE_NODE);
        }
    }

    #[test]
    fn busy_gpu_luids_tracks_only_adapters_with_positive_process_engine_load() {
        use crate::gpu_process::ProcessGpuEngine;
        let mut usage = HashMap::new();
        usage.insert(
            100,
            ProcessGpu {
                util: 47.0,
                engines: vec![
                    ProcessGpuEngine {
                        luid: 11,
                        physical: 0,
                        node: 0,
                        name: "3D".into(),
                        util: 47.0,
                    },
                    ProcessGpuEngine {
                        luid: 22,
                        physical: 0,
                        node: 1,
                        name: "Copy".into(),
                        util: 0.0,
                    },
                ],
                ..Default::default()
            },
        );
        assert_eq!(busy_gpu_luids(&usage), vec![11]);
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "samples live GPU counters for three seconds"]
    fn live_gpu_snapshot_keeps_process_and_device_engine_totals_consistent() {
        let mut collector = Collector::new(MetaStore::new());
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            let snapshot = collector.sample();
            let mut engines: HashMap<&str, f32> = HashMap::new();
            for process in &snapshot.processes {
                let peak = process
                    .gpu_engines
                    .iter()
                    .map(|e| e.util)
                    .fold(0.0, f32::max);
                assert!((peak - process.gpu).abs() < 0.01);
                for engine in &process.gpu_engines {
                    let value = engines.entry(&engine.id).or_default();
                    *value = (*value + engine.util).min(100.0);
                }
            }
            for gpu in &snapshot.hardware.gpus {
                let prefix = format!("{}:", gpu.info.id);
                let peak = engines
                    .iter()
                    .filter(|(id, _)| id.starts_with(&prefix))
                    .map(|(_, v)| *v)
                    .fold(0.0, f32::max);
                assert!(
                    gpu.util + 0.01 >= peak,
                    "device {}% below process engine {}%",
                    gpu.util,
                    peak
                );
                println!(
                    "{}: total={:.2}% process engines={:.2}% source={:?}",
                    gpu.info.name, gpu.util, peak, gpu.util_source
                );
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "enumerates live GPUs and samples their counters"]
    fn a_gpu_missing_from_a_stale_list_returns_after_one_sample() {
        use crate::gpu_process::{GpuAdapters, GpuMemoryLayout};
        let mut collector = Collector::new(MetaStore::new());
        let real = collector.hardware.gpu_adapters();
        if real.listed.is_empty() {
            return;
        }
        // As after a driver update: the list holds a LUID that is gone and
        // lacks the adapter's new one.
        collector.hardware.forget_gpus();
        collector
            .gpu_processes
            .as_mut()
            .unwrap()
            .set_adapters(GpuAdapters {
                listed: HashMap::from([(0xDEAD_BEEF, GpuMemoryLayout::Discrete)]),
                ignored: real.ignored.clone(),
                npus: Default::default(),
            });
        std::thread::sleep(std::time::Duration::from_secs(1));
        let stale = collector.sample();
        assert!(stale.hardware.gpus.is_empty());
        assert!(stale.processes.iter().all(|p| p.gpu == 0.0));
        assert!(collector.gpus_enumerated.is_some());
        let found = collector.hardware.gpu_adapters();
        assert_eq!(found, real);
        std::thread::sleep(std::time::Duration::from_secs(1));
        let after = collector.sample();
        let ids: std::collections::HashSet<u64> = after
            .hardware
            .gpus
            .iter()
            .map(|g| g.info.id.parse().unwrap())
            .collect();
        assert_eq!(ids, real.listed.keys().copied().collect());
        assert!(
            after
                .processes
                .iter()
                .any(|p| p.gpu_dedicated.is_some_and(|bytes| bytes > 0))
        );
        let labelled = after
            .processes
            .iter()
            .filter_map(|p| p.gpu_engine.as_deref())
            .collect::<Vec<_>>();
        assert!(labelled.iter().all(|label| label.starts_with("GPU ")));
        assert!(
            collector
                .gpu_processes
                .as_ref()
                .unwrap()
                .unknown_adapters()
                .is_empty()
        );
        println!("re-found {ids:x?}; engines {labelled:?}");
    }

    struct FakeSystem {
        logical: u32,
        sessions: Vec<LogonSession>,
        compression: Option<CompressionStore>,
        /// Thread and handle totals the sample itself brings; zero for none.
        sampled_counts: (u32, u32),
    }

    impl SystemSource for FakeSystem {
        fn sample(&mut self) -> SystemStats {
            SystemStats {
                cpu: 12.5,
                mem_total: 16_000,
                thread_count: self.sampled_counts.0,
                handle_count: self.sampled_counts.1,
                ..Default::default()
            }
        }
        fn logical_cpus(&self) -> u32 {
            self.logical
        }
        fn precise_idle_fraction(&self) -> Option<f64> {
            Some(0.25)
        }
        fn compression_store(&self) -> Option<CompressionStore> {
            self.compression
        }
        fn thread_and_handle_counts(&self) -> Option<(u32, u32)> {
            Some((3_000, 90_000))
        }
        fn sessions(&mut self) -> Vec<LogonSession> {
            self.sessions.clone()
        }
    }

    struct FakeProcesses {
        started: Option<Instant>,
        extra: crate::ExtraCounters,
        rows: Vec<ProcessRow>,
        windows: Vec<TaskbarWindow>,
        visible_pids: HashSet<u32>,
        hidden_app_pids: HashSet<u32>,
        console_hosts: HashMap<u32, u32>,
        first_seen: Instant,
        /// By PID, the instance listed before the sample and whether it is
        /// held open.
        instances: HashMap<u32, (ProcessBirthMs, bool)>,
        /// `prefetch` starts a query, as the tracker's does; otherwise `rows`
        /// stand for the reply to the query that started at `started`.
        queries: bool,
        counts: Option<(u32, u32)>,
    }

    impl ProcessSource for FakeProcesses {
        fn sample_started(&self) -> Option<Instant> {
            self.started
        }
        fn set_extra_counters(&mut self, rows: crate::ExtraCounters) {
            self.extra = rows;
        }
        fn prefetch(&mut self, _logical_cpus: u32) {
            if self.queries {
                self.started = Some(Instant::now());
            }
        }
        fn sample(&mut self, _logical: u32, _idle: Option<f64>) -> Vec<ProcessRow> {
            self.rows.clone()
        }
        fn cycle_usage(&self) -> Option<&CycleUsage> {
            None
        }
        fn thread_and_handle_counts(&self) -> Option<(u32, u32)> {
            self.counts
        }
        fn taskbar_windows(&self) -> Vec<TaskbarWindow> {
            self.windows.clone()
        }
        fn window_scan(&self) -> crate::app_windows::WindowScan {
            crate::app_windows::WindowScan {
                taskbar: self.windows.clone(),
                visible_pids: self.visible_pids.clone(),
                hidden_app_pids: self.hidden_app_pids.clone(),
                console_hosts: self.console_hosts.clone(),
            }
        }
        fn instance(&self, pid: u32) -> Option<(NtBirthTicks, bool, Instant)> {
            let &(birth, held) = self.instances.get(&pid)?;
            Some((
                NtBirthTicks(116_444_736_000_000_000 + birth.raw() * 10_000),
                held,
                self.first_seen,
            ))
        }
    }

    struct FakeGpu {
        started: Option<Instant>,
        usage: HashMap<u32, ProcessGpu>,
        unknown: HashSet<u64>,
        adapters: Option<GpuAdapters>,
    }

    impl GpuSource for FakeGpu {
        fn reading_started(&self) -> Option<Instant> {
            self.started
        }
        fn sample(&mut self) -> HashMap<u32, ProcessGpu> {
            self.usage.clone()
        }
        fn memory_available(&self) -> [bool; 2] {
            [true, false]
        }
        fn unknown_adapters(&self) -> &HashSet<u64> {
            &self.unknown
        }
        fn set_adapters(&mut self, adapters: GpuAdapters) {
            self.adapters = Some(adapters);
            self.unknown.clear();
        }
    }

    struct FakeHardware {
        busy_seen: Vec<Vec<u64>>,
        refreshed: Vec<HashSet<u64>>,
        adapters: GpuAdapters,
        gpu_info: Arc<crate::hardware::GpuInfo>,
    }

    impl HardwareSource for FakeHardware {
        fn sample(&mut self, busy_gpus: &[u64]) -> Hardware {
            self.busy_seen.push(busy_gpus.to_vec());
            Hardware {
                gpus: vec![crate::hardware::GpuStats {
                    info: self.gpu_info.clone(),
                    engines: vec![Some(0.0)],
                    ..Default::default()
                }],
                ..Default::default()
            }
        }
        fn gpu_node_engine(&self, luid: u64, node: u32) -> Option<usize> {
            (luid == 42 && node == 0).then_some(0)
        }
        fn refresh_gpus(&mut self, unknown: &HashSet<u64>) {
            self.refreshed.push(unknown.clone());
        }
        fn gpu_adapters(&self) -> GpuAdapters {
            self.adapters.clone()
        }
    }

    fn fake_collector(
        started: Instant,
    ) -> CollectorWith<FakeSystem, FakeProcesses, FakeGpu, FakeHardware> {
        use crate::gpu_process::{GpuMemoryLayout, ProcessGpuEngine};
        use crate::hardware::GpuInfo;
        let gpu_info = Arc::new(GpuInfo {
            id: "42".into(),
            name: "Fake GPU".into(),
            engines: vec!["3D".into()],
            ..Default::default()
        });
        let system = FakeSystem {
            logical: 8,
            sessions: vec![LogonSession {
                id: 1,
                user: "Contoso\\Alice".into(),
                ..Default::default()
            }],
            compression: Some(CompressionStore {
                pid: 100,
                working_set: 2048,
                data: 4096,
                compressed: 2048,
            }),
            sampled_counts: (0, 0),
        };
        let processes = FakeProcesses {
            started: Some(started),
            extra: crate::ExtraCounters::Off,
            rows: vec![
                ProcessRow {
                    pid: 100,
                    name: "app.exe".into(),
                    working_set: 2048,
                    ..Default::default()
                },
                ProcessRow {
                    pid: 200,
                    name: "bg.exe".into(),
                    ..Default::default()
                },
            ],
            windows: vec![
                TaskbarWindow {
                    pid: 100,
                    handle: 0x1001,
                    title: "Documents".into(),
                    hung_since: None,
                },
                TaskbarWindow {
                    pid: 100,
                    handle: 0x1002,
                    title: "Downloads".into(),
                    hung_since: None,
                },
            ],
            visible_pids: HashSet::new(),
            hidden_app_pids: HashSet::new(),
            console_hosts: HashMap::new(),
            first_seen: started,
            instances: HashMap::from([(100, (ProcessBirthMs::KERNEL_BOOT, false))]),
            queries: true,
            counts: None,
        };
        let gpu = FakeGpu {
            started: None,
            usage: HashMap::from([(
                100,
                ProcessGpu {
                    util: 37.5,
                    dedicated: Some(128 * 1024),
                    shared: None,
                    engine: Some((42, "3D".into())),
                    npu_engines: Vec::new(),
                    engines: vec![ProcessGpuEngine {
                        luid: 42,
                        physical: 0,
                        node: 0,
                        name: "3D".into(),
                        util: 37.5,
                    }],
                },
            )]),
            unknown: HashSet::from([99]),
            adapters: None,
        };
        let hardware = FakeHardware {
            busy_seen: Vec::new(),
            refreshed: Vec::new(),
            adapters: GpuAdapters {
                listed: HashMap::from([(42, GpuMemoryLayout::Discrete)]),
                ignored: HashSet::new(),
                npus: Default::default(),
            },
            gpu_info,
        };
        CollectorWith::with_sources(system, processes, hardware, Some(gpu))
    }

    #[cfg(windows)]
    #[test]
    fn first_snapshot_keeps_the_network_column_only_when_elevated() {
        for elevated in [false, true] {
            let mut collector = fake_collector(Instant::now());
            collector
                .network
                .defer("test", elevated, |_| panic!("started too early"));
            let first = collector.sample();
            assert_eq!(first.local_network, LocalNetworkState::Starting);
            assert_eq!(first.process_network, elevated);
            assert!(
                first
                    .processes
                    .iter()
                    .all(|p| (p.net_sent, p.net_received) == (0, 0))
            );
        }
    }

    #[test]
    fn thread_and_handle_totals_come_from_the_process_query_when_it_is_current() {
        let mut collector = fake_collector(Instant::now());
        let totals = |snap: Snapshot| (snap.system.thread_count, snap.system.handle_count);
        collector.processes.counts = Some((2_500, 80_000));
        assert_eq!(totals(collector.sample()), (2_500, 80_000));
        // No reading for this sample: the system is asked instead.
        collector.processes.counts = None;
        assert_eq!(totals(collector.sample()), (3_000, 90_000));
        // The system sample had to read them already: not asked a second time.
        collector.system.sampled_counts = (2_900, 85_000);
        assert_eq!(totals(collector.sample()), (2_900, 85_000));
        collector.processes.counts = Some((2_500, 80_000));
        assert_eq!(totals(collector.sample()), (2_500, 80_000));
    }

    #[test]
    fn collector_with_fake_sources_routes_gpu_labels_app_windows_and_reenumeration() {
        let started = Instant::now();
        let mut collector = fake_collector(started);
        assert_eq!(collector.process_sample_started(), Some(started));
        collector.set_extra_counters(crate::ExtraCounters::All);
        assert_eq!(collector.processes.extra, crate::ExtraCounters::All);

        let snap = collector.sample();
        assert_eq!(snap.seq, 1);
        assert_eq!(snap.sessions.len(), 1);
        assert_eq!(
            snap.system.memory_compression,
            Some(crate::system::MemoryCompression {
                resident: 2048,
                stored: 4096,
            })
        );
        assert_eq!(collector.hardware.busy_seen, vec![vec![42]]);
        assert_eq!(collector.hardware.refreshed, vec![HashSet::from([99])]);
        assert!(collector.gpu_processes.as_ref().unwrap().unknown.is_empty());

        let app = snap.processes.iter().find(|p| p.pid == 100).unwrap();
        let bg = snap.processes.iter().find(|p| p.pid == 200).unwrap();
        assert!(app.app_window);
        assert!(!bg.app_window);
        assert_eq!(
            snap.windows,
            vec![
                TaskbarWindow {
                    pid: 100,
                    handle: 0x1001,
                    title: "Documents".into(),
                    hung_since: None,
                },
                TaskbarWindow {
                    pid: 100,
                    handle: 0x1002,
                    title: "Downloads".into(),
                    hung_since: None,
                },
            ]
        );
        assert_eq!(app.gpu_engine.as_deref(), Some("GPU 0 - 3D"));
        assert_eq!(app.gpu_dedicated, Some(128 * 1024));
        assert_eq!(bg.gpu_dedicated, Some(0));
        assert_eq!(bg.gpu_shared, None);
        assert_eq!(snap.hardware.gpus[0].util, 37.5);
        assert_eq!(snap.hardware.gpus[0].engines, vec![Some(37.5)]);
    }

    #[test]
    fn collector_keeps_window_detachment_sticky_across_tray_hide_and_forgets_on_pid_reuse() {
        let started = Instant::now();
        let mut collector = fake_collector(started);
        collector.processes.rows[0].create_time = ProcessBirthMs(1_000);
        collector.processes.rows[1].create_time = ProcessBirthMs(2_000);
        // PID 200 has only a non-taskbar visible helper window (e.g. tray app).
        collector.processes.visible_pids.insert(200);

        let first = collector.sample();
        let app = first.processes.iter().find(|p| p.pid == 100).unwrap();
        let tray = first.processes.iter().find(|p| p.pid == 200).unwrap();
        assert!(app.app_window && app.window_detached);
        assert!(!tray.app_window && tray.window_detached);

        // PID 100 minimizes to tray (loses taskbar window): stays sticky detached.
        // PID 200 closes its visible helper window: no longer detached.
        collector.processes.windows.clear();
        collector.processes.visible_pids.clear();
        let second = collector.sample();
        let app = second.processes.iter().find(|p| p.pid == 100).unwrap();
        let tray = second.processes.iter().find(|p| p.pid == 200).unwrap();
        assert!(!app.app_window && app.window_detached);
        assert!(!tray.app_window && !tray.window_detached);

        // PID 100 is reused by a newer process instance: sticky flag does not carry over.
        collector.processes.rows[0].create_time = ProcessBirthMs(9_000);
        let third = collector.sample();
        let reused = third.processes.iter().find(|p| p.pid == 100).unwrap();
        assert!(!reused.app_window && !reused.window_detached);
    }

    #[test]
    fn only_independent_hidden_apps_detach_and_only_while_the_window_exists() {
        let mut collector = fake_collector(Instant::now());
        let source = &mut collector.processes;
        source.windows.clear();
        source.rows[0].create_time = ProcessBirthMs(100);
        source.rows[0].path = Some("C:/Contoso/Launcher/app.exe".into());
        source.rows[0].company = Some("Contoso".into());
        source.rows[1].create_time = ProcessBirthMs(200);
        source.rows[1].ppid = 100;
        source.rows[1].path = Some("C:/Fabrikam/Tray/bg.exe".into());
        source.hidden_app_pids.insert(200);

        assert!(!collector.sample().processes[1].window_detached);
        collector.processes.rows[1].company = Some("Fabrikam".into());
        let sample = collector.sample();
        let app = &sample.processes[1];
        assert!(app.window_detached && !app.in_apps());
        assert!(!sample.processes[0].window_detached);
        collector.processes.hidden_app_pids.clear();
        assert!(!collector.sample().processes[1].window_detached);
        collector.processes.hidden_app_pids.insert(200);
        collector.processes.rows[1].web_view = Some(Default::default());
        assert!(!collector.sample().processes[1].window_detached);
        collector.processes.rows[1].web_view = None;
        collector.processes.console_hosts.insert(200, 100);
        let terminal = collector.sample();
        assert_eq!(terminal.processes[1].console_host_pid, Some(100));
        assert!(!terminal.processes[1].window_detached);
    }

    #[test]
    fn collector_tracks_console_hosts_stickily_and_detaches_when_external_host_exits() {
        let started = Instant::now();
        let mut collector = fake_collector(started);
        collector.processes.windows.clear();
        collector.processes.rows = vec![
            ProcessRow {
                pid: 100,
                create_time: ProcessBirthMs(1_000),
                session_id: 1,
                name: "launcher.exe".into(),
                ..Default::default()
            },
            ProcessRow {
                pid: 200,
                ppid: 100,
                create_time: ProcessBirthMs(2_000),
                session_id: 1,
                name: "cli-service.exe".into(),
                ..Default::default()
            },
            // Cold-started Default Terminal host born after the CLI process.
            ProcessRow {
                pid: 300,
                create_time: ProcessBirthMs(2_050),
                session_id: 1,
                name: "terminal.exe".into(),
                ..Default::default()
            },
            ProcessRow {
                pid: 400,
                create_time: ProcessBirthMs(1_500),
                session_id: 2,
                name: "other-session.exe".into(),
                ..Default::default()
            },
        ];

        // Cross-session host is ignored.
        collector.processes.console_hosts.insert(200, 400);
        let cross = collector.sample();
        let cli = cross.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, None);
        assert!(!cli.window_detached);

        // Cold-start race: external host seen in window scan one sample before
        // it appears in the process snapshot keeps the CLI detached from its
        // launcher without permanently poisoning `window_detached`.
        collector.processes.console_hosts.insert(200, 500);
        let race = collector.sample();
        let cli = race.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, Some(500));
        assert!(!cli.window_detached);

        // Live terminal host in the same session binds and caches stickily.
        collector.processes.console_hosts.insert(200, 300);
        let bound = collector.sample();
        let cli = bound.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, Some(300));
        assert!(!cli.window_detached);

        // Terminal temporarily hides to tray: sticky cache keeps the binding.
        collector.processes.console_hosts.clear();
        let hidden = collector.sample();
        let cli = hidden.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, Some(300));
        assert!(!cli.window_detached);

        // Terminal exits and PID 300 is reused by another instance: do not
        // bind to the reused PID, and keep the CLI detached from its launcher.
        collector.processes.rows[2].create_time = ProcessBirthMs(9_000);
        let exited = collector.sample();
        let cli = exited.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, None);
        assert!(cli.window_detached);

        // CLI PID is reused by a newer instance: sticky detachment resets.
        collector.processes.rows[1].create_time = ProcessBirthMs(9_500);
        let reused_cli = collector.sample();
        let cli = reused_cli.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(cli.console_host_pid, None);
        assert!(!cli.window_detached);
    }

    type FakeCollector = CollectorWith<FakeSystem, FakeProcesses, FakeGpu, FakeHardware>;

    fn gpu_reading(util: f32) -> ProcessGpu {
        ProcessGpu {
            util,
            dedicated: Some(4096),
            shared: None,
            engine: Some((42, "3D".into())),
            npu_engines: Vec::new(),
            engines: vec![crate::gpu_process::ProcessGpuEngine {
                luid: 42,
                physical: 0,
                node: 0,
                name: "3D".into(),
                util,
            }],
        }
    }

    /// A collector whose GPU counters read `usage` with every sample; its
    /// process query starts with each `prefetch` and lists no rows yet.
    fn gpu_collector(usage: HashMap<u32, ProcessGpu>) -> FakeCollector {
        use crate::gpu_process::GpuMemoryLayout;
        use crate::hardware::GpuInfo;
        let processes = FakeProcesses {
            started: None,
            extra: crate::ExtraCounters::Off,
            rows: Vec::new(),
            windows: Vec::new(),
            visible_pids: HashSet::new(),
            hidden_app_pids: HashSet::new(),
            console_hosts: HashMap::new(),
            first_seen: Instant::now(),
            instances: HashMap::new(),
            queries: true,
            counts: None,
        };
        let gpu = FakeGpu {
            started: None,
            usage,
            unknown: HashSet::new(),
            adapters: None,
        };
        let hardware = FakeHardware {
            busy_seen: Vec::new(),
            refreshed: Vec::new(),
            adapters: GpuAdapters {
                listed: HashMap::from([(42, GpuMemoryLayout::Discrete)]),
                ignored: HashSet::new(),
                npus: Default::default(),
            },
            gpu_info: Arc::new(GpuInfo {
                id: "42".into(),
                engines: vec!["3D".into()],
                ..Default::default()
            }),
        };
        let system = FakeSystem {
            logical: 8,
            sessions: Vec::new(),
            compression: None,
            sampled_counts: (0, 0),
        };
        CollectorWith::with_sources(system, processes, hardware, Some(gpu))
    }

    fn born(pid: u32, birth: i64) -> ProcessRow {
        ProcessRow {
            pid,
            create_time: ProcessBirthMs(birth),
            ..Default::default()
        }
    }

    /// GPU usage, dedicated memory and engines of the row with `pid`.
    fn gpu_of(snap: &Snapshot, pid: u32) -> (f32, Option<u64>, usize) {
        let p = snap.processes.iter().find(|p| p.pid == pid).unwrap();
        (p.gpu, p.gpu_dedicated, p.gpu_engines.len())
    }

    const NO_GPU: (f32, Option<u64>, usize) = (0.0, Some(0), 0);

    #[test]
    fn a_row_with_the_same_displayed_birth_time_skips_the_previous_instances_gpu() {
        let pid = 100;
        let birth_ms = 1_700_000_000_000;
        let mut collector = gpu_collector(HashMap::new());
        collector
            .processes
            .instances
            .insert(pid, (ProcessBirthMs(birth_ms), false));
        let (after, _, _) = collector.processes.instance(pid).unwrap();
        collector
            .gpu_owners
            .insert(pid, (NtBirthTicks(after.0 + 1), false));
        let mut rows = [born(pid, birth_ms)];
        collector.attach_gpu_usage(
            HashMap::from([(pid, gpu_reading(20.0))]),
            [true, false],
            true,
            &mut rows,
            &mut Hardware::default(),
        );
        assert_eq!(rows[0].gpu_dedicated, Some(0));
        assert_eq!(rows[0].gpu, 0.0);
    }

    #[test]
    fn a_reused_pid_passes_no_gpu_reading_between_its_instances() {
        // Births as the wall clock gave them: B is the later process, yet
        // with the clock set back in between, its birth reads earlier.
        let (a, b) = (1_700_000_000_000, 1_699_999_000_000);
        let earlier = Instant::now();
        let mut collector = gpu_collector(HashMap::from([(100, gpu_reading(20.0))]));
        // A had the PID as the counters were read and has exited since: the
        // snapshot started after the read lists B with it.
        collector.processes.instances = HashMap::from([(100, (ProcessBirthMs(a), false))]);
        collector.processes.rows = vec![born(100, b)];
        let snap = collector.sample();
        assert_eq!(gpu_of(&snap, 100), NO_GPU);
        // The adapter still counts the work read.
        assert_eq!(snap.hardware.gpus[0].util, 20.0);

        // A was listed with the PID before the read, but B may have had it as
        // the counters were read. Nothing listed after the read shows A
        // still had it: its row is reused from an earlier sample...
        collector.processes.rows = vec![ProcessRow {
            sample_reused: true,
            ..born(100, a)
        }];
        assert_eq!(gpu_of(&collector.sample(), 100), NO_GPU);
        // ...or comes from a late reply to a query started before the read.
        collector.processes.queries = false;
        collector.processes.started = Some(earlier);
        collector.processes.rows = vec![born(100, a)];
        assert_eq!(gpu_of(&collector.sample(), 100), NO_GPU);
        // Held open from before the read until after it, the PID stayed A's.
        collector.processes.instances = HashMap::from([(100, (ProcessBirthMs(a), true))]);
        assert_eq!(gpu_of(&collector.sample(), 100), (20.0, Some(4096), 1));
    }

    #[test]
    fn cached_gpu_readings_cannot_follow_a_pid_to_a_newly_observed_instance() {
        let mut collector = gpu_collector(HashMap::from([(100, gpu_reading(20.0))]));
        let birth = 1_700_000_000_000;
        collector.processes.instances = HashMap::from([(100, (ProcessBirthMs(birth), true))]);
        collector.processes.rows = vec![born(100, birth)];
        let first_seen = collector.processes.first_seen;
        collector.gpu_processes.as_mut().unwrap().started =
            Some(first_seen - Duration::from_millis(100));
        for _ in 0..2 {
            let snap = collector.sample();
            assert_eq!(gpu_of(&snap, 100), NO_GPU);
            assert_eq!(snap.hardware.gpus[0].util, 20.0);
        }
        collector.gpu_processes.as_mut().unwrap().started = Some(first_seen);
        assert_eq!(gpu_of(&collector.sample(), 100), (20.0, Some(4096), 1));
    }

    #[test]
    fn a_confirmed_instance_keeps_its_gpu_readings_after_the_clock_is_set_back() {
        // Started minutes after the time the clock now shows.
        let ahead = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
            + 5 * 60_000;
        let mut collector = gpu_collector(HashMap::from([
            (100, gpu_reading(10.0)),
            (200, gpu_reading(30.0)),
        ]));
        // Both listed before every read and again after it; 200 also held.
        collector.processes.instances = HashMap::from([
            (100, (ProcessBirthMs(ahead), false)),
            (200, (ProcessBirthMs(ahead + 1), true)),
        ]);
        collector.processes.rows = vec![born(100, ahead), born(200, ahead + 1)];
        for _ in 0..3 {
            let snap = collector.sample();
            assert_eq!(gpu_of(&snap, 100), (10.0, Some(4096), 1));
            assert_eq!(gpu_of(&snap, 200), (30.0, Some(4096), 1));
        }
    }

    #[test]
    fn gpu_readings_skip_a_row_not_listed_with_its_pid_before_the_read() {
        let past = 1_700_000_000_000;
        let mut collector = gpu_collector(HashMap::from([
            (100, gpu_reading(10.0)),
            (200, gpu_reading(20.0)),
            (300, gpu_reading(30.0)),
        ]));
        collector.processes.instances = HashMap::from([
            (100, (ProcessBirthMs(past), false)),
            (300, (ProcessBirthMs(past), false)),
        ]);
        collector.processes.rows = vec![
            born(100, past),
            // First listed after the read.
            born(200, past),
            // Listed with a birth not known yet.
            born(300, ProcessBirthMs::PENDING.raw()),
        ];
        let snap = collector.sample();
        assert_eq!(gpu_of(&snap, 100), (10.0, Some(4096), 1));
        assert_eq!(gpu_of(&snap, 200), NO_GPU);
        assert_eq!(gpu_of(&snap, 300), NO_GPU);
        // The adapter still counts all the work read.
        assert_eq!(snap.hardware.gpus[0].util, 60.0);
    }
}

#[cfg(test)]
mod acl_tests {
    use super::Snapshot;
    use crate::connections::Connection;
    use crate::process::ProcessRow;
    use crate::services::ServiceInfo;
    use crate::startup::StartupItem;
    use serde_json::Value;

    #[test]
    fn network_state_is_optional_and_independent_of_service_readings() {
        use super::LocalNetworkState;
        let mut snap: Snapshot = serde_json::from_str("{}").unwrap();
        assert_eq!(snap.local_network, LocalNetworkState::Unknown);
        snap.local_network = LocalNetworkState::ProviderLimit;
        snap.process_network = true;
        let live: Snapshot = serde_json::from_value(serde_json::to_value(snap).unwrap()).unwrap();
        assert!(live.process_network);
        assert_eq!(live.local_network, LocalNetworkState::ProviderLimit);
    }

    #[test]
    fn desktop_fixture_deserializes_cleanly_with_extra_none() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tools/window-probe/fixtures/desktop.json");
        let text = std::fs::read_to_string(path).expect("read desktop.json");
        let root: Value = serde_json::from_str(&text).expect("parse desktop.json");
        let snapshot: Snapshot =
            serde_json::from_value(root["snapshot"].clone()).expect("deserialize snapshot");
        assert!(!snapshot.processes.is_empty());
        assert!(snapshot.processes[0].extra.is_none());
        assert!(!snapshot.hardware.gpus.is_empty());
        assert!(!snapshot.hardware.disks.is_empty());
        assert!(!snapshot.hardware.nics.is_empty());
        assert!(!snapshot.hardware.batteries.is_empty());
        assert!(!snapshot.sessions.is_empty());
        if let Some(snapshots) = root["snapshots"].as_array() {
            for (index, raw) in snapshots.iter().enumerate() {
                let s: Snapshot = serde_json::from_value(raw.clone())
                    .unwrap_or_else(|e| panic!("deserialize snapshots[{index}]: {e}"));
                assert!(!s.processes.is_empty());
            }
        }

        let services: Vec<ServiceInfo> =
            serde_json::from_value(root["services"].clone()).expect("deserialize services");
        assert!(!services.is_empty());
        let startup: Vec<StartupItem> =
            serde_json::from_value(root["startup"].clone()).expect("deserialize startup");
        assert!(!startup.is_empty());
        let connections: Vec<Connection> =
            serde_json::from_value(root["connections"].clone()).expect("deserialize connections");
        assert!(!connections.is_empty());
    }

    #[test]
    fn process_row_extra_stays_none_unless_an_extra_field_is_present() {
        let minimal: ProcessRow =
            serde_json::from_str(r#"{"pid": 1, "name": "test.exe"}"#).unwrap();
        assert!(minimal.extra.is_none());

        let null_extra: ProcessRow =
            serde_json::from_str(r#"{"pid": 1, "name": "test.exe", "runtime": null}"#).unwrap();
        assert!(null_extra.extra.is_none());

        let with_extra: ProcessRow =
            serde_json::from_str(r#"{"pid": 1, "name": "test.exe", "runtime": 1234}"#).unwrap();
        let extra = with_extra.extra.expect("extra should be Some");
        assert_eq!(extra.runtime, Some(1234));
        assert_eq!(extra.peak_threads, 0);
    }
}
