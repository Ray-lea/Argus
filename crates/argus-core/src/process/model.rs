use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use super::facts::Facts;
#[cfg(windows)]
use super::rates::{Rates, Totals};
use crate::identity::ProcessBirthMs;
use crate::signatures::Signature;
use crate::webview::WebViewInfo;
use crate::work_units::SubprocessInfo;

fn clone_arc_opt<T: ?Sized>(dst: &mut Option<Arc<T>>, src: &Option<Arc<T>>) {
    match (dst.as_ref(), src.as_ref()) {
        (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
        (None, None) => {}
        _ => dst.clone_from(src),
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRow {
    /// This row's liveness was selected by the independent roster.
    pub listed_by_roster: bool,
    /// An identity-only row discovered before its first counter snapshot.
    pub counters_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence_number: Option<u64>,
    /// Stable UI identity, also while a new process's creation time is unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_key: Option<Arc<str>>,
    /// The last observation is older than the short retention window.
    /// Display it as an older reading and exclude it from fresh time series.
    pub stale: bool,
    /// A recent reading retained for display while the next query is pending.
    /// It must not be counted again in time series or history averages.
    pub sample_reused: bool,
    pub pid: u32,
    pub ppid: u32,
    /// Unix ms. Together with `pid` this identifies a process instance.
    pub create_time: ProcessBirthMs,
    pub name: Arc<str>,
    /// Account running this instance, when the user name column is enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_name: Option<Arc<str>>,
    pub path: Option<Arc<str>>,
    /// A packaged app's display name for its own executable, otherwise the
    /// executable's file description.
    pub description: Option<Arc<str>>,
    pub company: Option<Arc<str>>,
    /// File version from the executable's version resource.
    pub version: Option<Arc<str>>,
    /// The executable's digital signature; none until it has been checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<Arc<Signature>>,
    #[serde(flatten)]
    pub facts: Facts,
    pub icon: Option<u32>,
    /// Live, context-specific alternatives to the executable's own icon.
    #[serde(skip)]
    pub artwork: Option<Arc<crate::artwork::Artwork>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_view: Option<Arc<WebViewInfo>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subprocess: Option<Arc<SubprocessInfo>>,
    /// Percent of total machine capacity, 0–100.
    pub cpu: f32,
    /// Total CPU time consumed, ms.
    pub cpu_time: u64,
    #[serde(flatten)]
    pub counters: ProcessCounters,
    /// Private working set (what Task Manager calls "Memory").
    pub private_ws: u64,
    pub working_set: u64,
    /// Private committed bytes.
    pub commit: u64,
    /// I/O bytes per second.
    pub io_read: u64,
    pub io_write: u64,
    pub io_other: u64,
    /// Disk bytes per second; absent until the disk source has a valid interval.
    pub disk_read: Option<u64>,
    pub disk_write: Option<u64>,
    /// The process's share of its busiest GPU engine, percent.
    pub gpu: f32,
    /// That engine, e.g. `GPU 0 - 3D`; None while the process leaves the GPU idle.
    pub gpu_engine: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gpu_engines: Vec<crate::gpu_process::GpuEngineUsage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub npu: Option<Arc<crate::gpu_process::NpuUsage>>,
    /// Resident GPU memory, bytes; absent while the provider cannot report it.
    pub gpu_dedicated: Option<u64>,
    pub gpu_shared: Option<u64>,
    /// Network bytes per second to and from other computers, when per-process
    /// traffic is measured (ETW).
    pub net_sent: u64,
    pub net_received: u64,
    /// Bytes per second between programs on this computer, which no network
    /// adapter carries; None while unmeasured, or measured by a privileged
    /// service that still counts them as network traffic.
    pub net_loopback_sent: Option<u64>,
    pub net_loopback_received: Option<u64>,
    /// Estimated power usage from CPU, GPU and disk activity, in busy
    /// logical processors (`power`); None until the counters arrive.
    pub power: Option<f32>,
    /// That estimate averaged over about the last two minutes; None until
    /// ten seconds of the process have been seen.
    pub power_trend: Option<f32>,
    pub threads: u32,
    pub handles: u32,
    pub session_id: u32,
    pub base_priority: i32,
    pub suspended: bool,
    /// Suspended because Windows froze the process, as it does packaged apps
    /// in the background: Windows thaws it again, and resuming does not.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frozen: bool,
    /// Efficiency mode (EcoQoS) is on, set by the app itself or by a user.
    pub efficiency: bool,
    /// None when the process can't be queried.
    pub io_priority: Option<super::priority::IoPriority>,
    pub memory_priority: Option<super::priority::MemoryPriority>,
    /// The processors it is kept to; None when they can't be read.
    pub core_limits: Option<super::cores::CoreLimits>,
    /// Owns a taskbar window, which puts it under "Apps" (see `app_windows`).
    pub app_window: bool,
    /// Detaches from a different-named parent in the apps view without
    /// promoting the process into "Apps": set once the instance has owned a
    /// taskbar window (sticky after minimizing to tray) or while it owns a
    /// qualifying visible top-level window or a hidden main window belonging
    /// to a separate application.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub window_detached: bool,
    /// PID of the terminal host owning this process's visible
    /// `PseudoConsoleWindow` (e.g. Windows Terminal hosting a CLI process
    /// launched by another app via Default Terminal). Stage 5 groups the
    /// process under this live console host instead of its launcher `ppid`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console_host_pid: Option<u32>,
    /// A Windows component by its location and version information: what
    /// hiding system processes hides. Not an action safety check.
    pub windows_process: bool,
    /// Listed under "Windows processes" as Task Manager lists them: critical,
    /// a kernel process, or one of the system executables it names
    /// (`process::category`). Far narrower than `windows_process`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub windows_core: bool,
    /// Override for Stage 1 fixed non-aggregatable isolation
    /// (`AggregateEntitiesByFixedRules`), when it differs from `windows_core`
    /// (for example `WerFault.exe` is isolated without being a Windows process,
    /// while a non-listed `IsProcessCritical` process is a Windows process
    /// without fixed isolation). `None` falls back to `windows_core` so older
    /// snapshots and fixtures keep their semantics (`is_non_aggregatable`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub non_aggregatable: Option<bool>,
    /// The packaged app the process runs as (`Family!AppId`), when the shell
    /// knows that app; its helpers that inherit the identity carry it too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<Arc<str>>,
    /// The package's full name, for a packaged process the shell knows no
    /// app of (each package's Runtime Broker or a background task host without
    /// an AUMID) as well. For a process that cannot be opened (a packaged
    /// service running as LocalSystem), the package folder its executable is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<Arc<str>>,
    /// Number of Start-listed applications (`AppListEntry != "none"`) declared
    /// in the package's `AppxManifest.xml`. Matches Task Manager's
    /// StateRepository app count: `<= 1` groups the whole package family by
    /// `PackageFamilyName`, while `> 1` groups each app by `app_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_apps: Option<u16>,
    /// The packaged app's own executable, of an app Start lists
    /// (`AppListEntry` is not `none`): preferred as the app group's
    /// representative process (`lead_order`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub listed_app: bool,
    /// The counters only optional columns and the details pane show, for
    /// the rows asked for (`ProcessTracker::set_extra_counters`): for every
    /// process, they make serializing a snapshot about half as costly again. Boxed: inline,
    /// they would add about 250 bytes to every row that sampling moves and
    /// sorts, shown or not.
    #[serde(flatten)]
    pub extra: Option<Box<ProcessExtra>>,
}

impl ProcessRow {
    /// Whether this process is isolated at Stage 1
    /// (`AggregateEntitiesByFixedRules`), neither merging into a parent nor
    /// absorbing children.
    pub fn is_non_aggregatable(&self) -> bool {
        self.non_aggregatable.unwrap_or(self.windows_core)
    }

    /// Whether this process is a browser PWA helper (`pwahelper.exe`), which
    /// Task Manager promotes to its own top-level app row.
    pub fn is_pwa_helper(&self) -> bool {
        is_pwa_helper_name(&self.name)
    }

    /// Listed under "Apps", as Task Manager lists it: it owns a taskbar
    /// window (including minimized/virtual-desktop UWP frames visible for
    /// switching) or is a browser PWA helper (`pwahelper.exe`). Prelaunched or
    /// closed suspended UWP apps with no switcher-visible window stay under
    /// "Background processes".
    pub fn in_apps(&self) -> bool {
        self.app_window || self.is_pwa_helper()
    }

    /// Whether a child process with a different executable name detaches from
    /// its parent into its own top-level row in the apps view.
    pub fn detaches_from_parent(&self) -> bool {
        self.in_apps() || self.window_detached
    }
}

fn is_pwa_helper_name(name: &str) -> bool {
    const NEEDLE: &[u8] = b"pwahelper.exe";
    let bytes = name.as_bytes();
    bytes.len() >= NEEDLE.len()
        && bytes
            .windows(NEEDLE.len())
            .any(|window| window.eq_ignore_ascii_case(NEEDLE))
}

impl Clone for ProcessRow {
    fn clone(&self) -> Self {
        Self {
            listed_by_roster: self.listed_by_roster,
            counters_pending: self.counters_pending,
            sequence_number: self.sequence_number,
            instance_key: self.instance_key.clone(),
            stale: self.stale,
            sample_reused: self.sample_reused,
            pid: self.pid,
            ppid: self.ppid,
            create_time: self.create_time,
            name: self.name.clone(),
            user_name: self.user_name.clone(),
            path: self.path.clone(),
            description: self.description.clone(),
            company: self.company.clone(),
            version: self.version.clone(),
            signature: self.signature.clone(),
            facts: self.facts.clone(),
            icon: self.icon,
            artwork: self.artwork.clone(),
            web_view: self.web_view.clone(),
            subprocess: self.subprocess.clone(),
            cpu: self.cpu,
            cpu_time: self.cpu_time,
            counters: self.counters.clone(),
            private_ws: self.private_ws,
            working_set: self.working_set,
            commit: self.commit,
            io_read: self.io_read,
            io_write: self.io_write,
            io_other: self.io_other,
            disk_read: self.disk_read,
            disk_write: self.disk_write,
            gpu: self.gpu,
            gpu_engine: self.gpu_engine.clone(),
            gpu_engines: self.gpu_engines.clone(),
            npu: self.npu.clone(),
            gpu_dedicated: self.gpu_dedicated,
            gpu_shared: self.gpu_shared,
            net_sent: self.net_sent,
            net_received: self.net_received,
            net_loopback_sent: self.net_loopback_sent,
            net_loopback_received: self.net_loopback_received,
            power: self.power,
            power_trend: self.power_trend,
            threads: self.threads,
            handles: self.handles,
            session_id: self.session_id,
            base_priority: self.base_priority,
            suspended: self.suspended,
            frozen: self.frozen,
            efficiency: self.efficiency,
            io_priority: self.io_priority,
            memory_priority: self.memory_priority,
            core_limits: self.core_limits.clone(),
            app_window: self.app_window,
            window_detached: self.window_detached,
            console_host_pid: self.console_host_pid,
            windows_process: self.windows_process,
            windows_core: self.windows_core,
            non_aggregatable: self.non_aggregatable,
            app_id: self.app_id.clone(),
            package: self.package.clone(),
            package_apps: self.package_apps,
            listed_app: self.listed_app,
            extra: self.extra.clone(),
        }
    }

    // Every field is named and none may go unused, so a field added to the
    // struct does not compile here until it is copied below. One left out
    // would keep the previous row's value in a buffer that is reused (the
    // tracker's last rows, the roster's saved rows).
    #[deny(unused_variables)]
    fn clone_from(&mut self, source: &Self) {
        let Self {
            listed_by_roster,
            counters_pending,
            sequence_number,
            instance_key,
            stale,
            sample_reused,
            pid,
            ppid,
            create_time,
            name,
            user_name,
            path,
            description,
            company,
            version,
            signature,
            facts:
                Facts {
                    command_line,
                    architecture,
                    elevated,
                },
            icon,
            artwork,
            web_view,
            subprocess,
            cpu,
            cpu_time,
            counters,
            private_ws,
            working_set,
            commit,
            io_read,
            io_write,
            io_other,
            disk_read,
            disk_write,
            gpu,
            gpu_engine,
            gpu_engines,
            npu,
            gpu_dedicated,
            gpu_shared,
            net_sent,
            net_received,
            net_loopback_sent,
            net_loopback_received,
            power,
            power_trend,
            threads,
            handles,
            session_id,
            base_priority,
            suspended,
            frozen,
            efficiency,
            io_priority,
            memory_priority,
            core_limits,
            app_window,
            window_detached,
            console_host_pid,
            windows_process,
            windows_core,
            non_aggregatable,
            app_id,
            package,
            package_apps,
            listed_app,
            extra,
        } = source;
        self.listed_by_roster = *listed_by_roster;
        self.counters_pending = *counters_pending;
        self.sequence_number = *sequence_number;
        clone_arc_opt(&mut self.instance_key, instance_key);
        self.stale = *stale;
        self.sample_reused = *sample_reused;
        self.pid = *pid;
        self.ppid = *ppid;
        self.create_time = *create_time;
        if !Arc::ptr_eq(&self.name, name) {
            self.name = name.clone();
        }
        clone_arc_opt(&mut self.user_name, user_name);
        clone_arc_opt(&mut self.path, path);
        clone_arc_opt(&mut self.description, description);
        clone_arc_opt(&mut self.company, company);
        clone_arc_opt(&mut self.version, version);
        clone_arc_opt(&mut self.signature, signature);
        clone_arc_opt(&mut self.facts.command_line, command_line);
        self.facts.architecture = *architecture;
        self.facts.elevated = *elevated;
        self.icon = *icon;
        clone_arc_opt(&mut self.artwork, artwork);
        clone_arc_opt(&mut self.web_view, web_view);
        clone_arc_opt(&mut self.subprocess, subprocess);
        self.cpu = *cpu;
        self.cpu_time = *cpu_time;
        self.counters.clone_from(counters);
        self.private_ws = *private_ws;
        self.working_set = *working_set;
        self.commit = *commit;
        self.io_read = *io_read;
        self.io_write = *io_write;
        self.io_other = *io_other;
        self.disk_read = *disk_read;
        self.disk_write = *disk_write;
        self.gpu = *gpu;
        clone_arc_opt(&mut self.gpu_engine, gpu_engine);
        self.gpu_engines.clone_from(gpu_engines);
        self.npu.clone_from(npu);
        self.gpu_dedicated = *gpu_dedicated;
        self.gpu_shared = *gpu_shared;
        self.net_sent = *net_sent;
        self.net_received = *net_received;
        self.net_loopback_sent = *net_loopback_sent;
        self.net_loopback_received = *net_loopback_received;
        self.power = *power;
        self.power_trend = *power_trend;
        self.threads = *threads;
        self.handles = *handles;
        self.session_id = *session_id;
        self.base_priority = *base_priority;
        self.suspended = *suspended;
        self.frozen = *frozen;
        self.efficiency = *efficiency;
        self.io_priority = *io_priority;
        self.memory_priority = *memory_priority;
        self.core_limits.clone_from(core_limits);
        self.app_window = *app_window;
        self.window_detached = *window_detached;
        self.console_host_pid = *console_host_pid;
        self.windows_process = *windows_process;
        self.windows_core = *windows_core;
        self.non_aggregatable = *non_aggregatable;
        clone_arc_opt(&mut self.app_id, app_id);
        clone_arc_opt(&mut self.package, package);
        self.package_apps = *package_apps;
        self.listed_app = *listed_app;
        match (&mut self.extra, extra) {
            (Some(dst), Some(src)) => **dst = (**src).clone(),
            (None, None) => {}
            (dst, src) => *dst = src.clone(),
        }
    }
}

/// Deserialization wire struct for [`ProcessRow`] that keeps `extra = None`
/// unless at least one of the 27 [`ProcessExtra`] keys is present and non-null.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ProcessRowWire {
    listed_by_roster: bool,
    counters_pending: bool,
    sequence_number: Option<u64>,
    instance_key: Option<Arc<str>>,
    stale: bool,
    sample_reused: bool,
    pid: u32,
    ppid: u32,
    create_time: ProcessBirthMs,
    name: Arc<str>,
    user_name: Option<Arc<str>>,
    path: Option<Arc<str>>,
    description: Option<Arc<str>>,
    company: Option<Arc<str>>,
    version: Option<Arc<str>>,
    signature: Option<Arc<Signature>>,
    #[serde(flatten)]
    facts: Facts,
    icon: Option<u32>,
    web_view: Option<Arc<WebViewInfo>>,
    subprocess: Option<Arc<SubprocessInfo>>,
    cpu: f32,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    cpu_time: u64,
    #[serde(flatten)]
    counters: ProcessCounters,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    private_ws: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    working_set: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    commit: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    io_read: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    io_write: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    io_other: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    disk_read: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    disk_write: Option<u64>,
    gpu: f32,
    gpu_engine: Option<Arc<str>>,
    gpu_engines: Vec<crate::gpu_process::GpuEngineUsage>,
    npu: Option<Arc<crate::gpu_process::NpuUsage>>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    gpu_dedicated: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    gpu_shared: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    net_sent: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    net_received: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    net_loopback_sent: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    net_loopback_received: Option<u64>,
    power: Option<f32>,
    power_trend: Option<f32>,
    threads: u32,
    handles: u32,
    session_id: u32,
    base_priority: i32,
    suspended: bool,
    frozen: bool,
    efficiency: bool,
    io_priority: Option<super::priority::IoPriority>,
    memory_priority: Option<super::priority::MemoryPriority>,
    core_limits: Option<super::cores::CoreLimits>,
    app_window: bool,
    window_detached: bool,
    console_host_pid: Option<u32>,
    windows_process: bool,
    windows_core: bool,
    non_aggregatable: Option<bool>,
    app_id: Option<Arc<str>>,
    package: Option<Arc<str>>,
    package_apps: Option<u16>,
    listed_app: bool,
    // 27 ProcessExtra fields:
    cpu_kernel: Option<f32>,
    cpu_user: Option<f32>,
    shared_ws: Option<u64>,
    peak_commit: Option<u64>,
    peak_virtual_size: Option<u64>,
    paged_pool: Option<u64>,
    non_paged_pool: Option<u64>,
    hard_faults: Option<u32>,
    page_fault_rate: Option<u64>,
    hard_fault_rate: Option<u64>,
    context_switch_rate: Option<u64>,
    context_switches: Option<u64>,
    io_read_ops: Option<u64>,
    io_write_ops: Option<u64>,
    io_other_ops: Option<u64>,
    io_read_ops_total: Option<u64>,
    io_write_ops_total: Option<u64>,
    io_other_ops_total: Option<u64>,
    disk_read_ops: Option<u64>,
    disk_write_ops: Option<u64>,
    disk_read_total: Option<u64>,
    disk_write_total: Option<u64>,
    disk_read_ops_total: Option<u64>,
    disk_write_ops_total: Option<u64>,
    peak_threads: Option<u32>,
    children: Option<u32>,
    runtime: Option<u64>,
}

impl<'de> Deserialize<'de> for ProcessRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let w = ProcessRowWire::deserialize(deserializer)?;
        let has_extra = w.cpu_kernel.is_some()
            || w.cpu_user.is_some()
            || w.shared_ws.is_some()
            || w.peak_commit.is_some()
            || w.peak_virtual_size.is_some()
            || w.paged_pool.is_some()
            || w.non_paged_pool.is_some()
            || w.hard_faults.is_some()
            || w.page_fault_rate.is_some()
            || w.hard_fault_rate.is_some()
            || w.context_switch_rate.is_some()
            || w.context_switches.is_some()
            || w.io_read_ops.is_some()
            || w.io_write_ops.is_some()
            || w.io_other_ops.is_some()
            || w.io_read_ops_total.is_some()
            || w.io_write_ops_total.is_some()
            || w.io_other_ops_total.is_some()
            || w.disk_read_ops.is_some()
            || w.disk_write_ops.is_some()
            || w.disk_read_total.is_some()
            || w.disk_write_total.is_some()
            || w.disk_read_ops_total.is_some()
            || w.disk_write_ops_total.is_some()
            || w.peak_threads.is_some()
            || w.children.is_some()
            || w.runtime.is_some();
        let extra = has_extra.then(|| {
            Box::new(ProcessExtra {
                cpu_kernel: w.cpu_kernel.unwrap_or_default(),
                cpu_user: w.cpu_user.unwrap_or_default(),
                shared_ws: w.shared_ws.unwrap_or_default(),
                peak_commit: w.peak_commit.unwrap_or_default(),
                peak_virtual_size: w.peak_virtual_size.unwrap_or_default(),
                paged_pool: w.paged_pool.unwrap_or_default(),
                non_paged_pool: w.non_paged_pool.unwrap_or_default(),
                hard_faults: w.hard_faults.unwrap_or_default(),
                page_fault_rate: w.page_fault_rate.unwrap_or_default(),
                hard_fault_rate: w.hard_fault_rate.unwrap_or_default(),
                context_switch_rate: w.context_switch_rate.unwrap_or_default(),
                context_switches: w.context_switches.unwrap_or_default(),
                io_read_ops: w.io_read_ops.unwrap_or_default(),
                io_write_ops: w.io_write_ops.unwrap_or_default(),
                io_other_ops: w.io_other_ops.unwrap_or_default(),
                io_read_ops_total: w.io_read_ops_total.unwrap_or_default(),
                io_write_ops_total: w.io_write_ops_total.unwrap_or_default(),
                io_other_ops_total: w.io_other_ops_total.unwrap_or_default(),
                disk_read_ops: w.disk_read_ops,
                disk_write_ops: w.disk_write_ops,
                disk_read_total: w.disk_read_total,
                disk_write_total: w.disk_write_total,
                disk_read_ops_total: w.disk_read_ops_total,
                disk_write_ops_total: w.disk_write_ops_total,
                peak_threads: w.peak_threads.unwrap_or_default(),
                children: w.children.unwrap_or_default(),
                runtime: w.runtime,
            })
        });
        Ok(Self {
            listed_by_roster: w.listed_by_roster,
            counters_pending: w.counters_pending,
            sequence_number: w.sequence_number,
            instance_key: w.instance_key,
            stale: w.stale,
            sample_reused: w.sample_reused,
            pid: w.pid,
            ppid: w.ppid,
            create_time: w.create_time,
            name: w.name,
            user_name: w.user_name,
            path: w.path,
            description: w.description,
            company: w.company,
            version: w.version,
            signature: w.signature,
            facts: w.facts,
            icon: w.icon,
            artwork: None,
            web_view: w.web_view,
            subprocess: w.subprocess,
            cpu: w.cpu,
            cpu_time: w.cpu_time,
            counters: w.counters,
            private_ws: w.private_ws,
            working_set: w.working_set,
            commit: w.commit,
            io_read: w.io_read,
            io_write: w.io_write,
            io_other: w.io_other,
            disk_read: w.disk_read,
            disk_write: w.disk_write,
            gpu: w.gpu,
            gpu_engine: w.gpu_engine,
            gpu_engines: w.gpu_engines,
            npu: w.npu,
            gpu_dedicated: w.gpu_dedicated,
            gpu_shared: w.gpu_shared,
            net_sent: w.net_sent,
            net_received: w.net_received,
            net_loopback_sent: w.net_loopback_sent,
            net_loopback_received: w.net_loopback_received,
            power: w.power,
            power_trend: w.power_trend,
            threads: w.threads,
            handles: w.handles,
            session_id: w.session_id,
            base_priority: w.base_priority,
            suspended: w.suspended,
            frozen: w.frozen,
            efficiency: w.efficiency,
            io_priority: w.io_priority,
            memory_priority: w.memory_priority,
            core_limits: w.core_limits,
            app_window: w.app_window,
            window_detached: w.window_detached,
            console_host_pid: w.console_host_pid,
            windows_process: w.windows_process,
            windows_core: w.windows_core,
            non_aggregatable: w.non_aggregatable,
            app_id: w.app_id,
            package: w.package,
            package_apps: w.package_apps,
            listed_app: w.listed_app,
            extra,
        })
    }
}

/// Additional columns from the same system snapshot, without per-process queries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProcessCounters {
    /// Accumulated processor time, milliseconds.
    pub cpu_user_time: u64,
    pub cpu_kernel_time: u64,
    pub peak_working_set: u64,
    /// Reserved and committed virtual address ranges, in bytes.
    pub virtual_size: u64,
    /// All page faults reported for this process, including soft faults.
    pub page_faults: u32,
    /// Lifetime transfer totals, bytes, across file, network, and device I/O.
    pub io_read_total: u64,
    pub io_write_total: u64,
    pub io_other_total: u64,
}

impl ProcessCounters {
    #[cfg(windows)]
    pub(super) fn from_snapshot(p: &crate::nt::SystemProcessInformation) -> Self {
        Self {
            cpu_user_time: (p.user_time.max(0) / 10_000) as u64,
            cpu_kernel_time: (p.kernel_time.max(0) / 10_000) as u64,
            peak_working_set: p.peak_working_set_size as u64,
            virtual_size: p.virtual_size as u64,
            page_faults: p.page_fault_count,
            io_read_total: p.read_transfer_count.max(0) as u64,
            io_write_total: p.write_transfer_count.max(0) as u64,
            io_other_total: p.other_transfer_count.max(0) as u64,
        }
    }
}

/// Counters of optional columns, from the same system snapshot without
/// per-process queries.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProcessExtra {
    /// `cpu` split by the kernel-mode share of the interval's CPU time (of
    /// the lifetime's when the interval has none), percent.
    pub cpu_kernel: f32,
    pub cpu_user: f32,
    /// The working set's pages other processes can map too.
    pub shared_ws: u64,
    /// Peak private committed bytes.
    pub peak_commit: u64,
    pub peak_virtual_size: u64,
    /// Kernel pool usage charged to the process, bytes.
    pub paged_pool: u64,
    pub non_paged_pool: u64,
    /// The page faults resolved by reading from disk.
    pub hard_faults: u32,
    /// Page faults, the hard ones among them, and context switches per second.
    pub page_fault_rate: u64,
    pub hard_fault_rate: u64,
    pub context_switch_rate: u64,
    /// Context switches of the threads it has now: those of exited threads
    /// leave the sum.
    pub context_switches: u64,
    /// I/O operations per second, then over the process's lifetime, across
    /// file, network, and device I/O.
    pub io_read_ops: u64,
    pub io_write_ops: u64,
    pub io_other_ops: u64,
    pub io_read_ops_total: u64,
    pub io_write_ops_total: u64,
    pub io_other_ops_total: u64,
    /// Disk requests per second, absent like `disk_read` and also from a
    /// privileged service that does not report them.
    pub disk_read_ops: Option<u64>,
    pub disk_write_ops: Option<u64>,
    /// Lifetime disk bytes and requests; absent without a disk source.
    pub disk_read_total: Option<u64>,
    pub disk_write_total: Option<u64>,
    pub disk_read_ops_total: Option<u64>,
    pub disk_write_ops_total: Option<u64>,
    /// The most threads the process has had at once.
    pub peak_threads: u32,
    /// Processes in the list started by this instance (`ppid` and a later
    /// creation time).
    pub children: u32,
    /// Time since the instance started, ms; absent while that is unknown.
    pub runtime: Option<u64>,
}

impl ProcessExtra {
    /// What the snapshot and the interval's rates give; the CPU split, the
    /// disk counts and the lineage are filled in later.
    #[cfg(windows)]
    pub(super) fn of(
        p: &crate::nt::SystemProcessInformation,
        totals: &Totals,
        rates: &Rates,
        private_ws: u64,
    ) -> Self {
        Self {
            shared_ws: (p.working_set_size as u64).saturating_sub(private_ws),
            peak_commit: p.peak_pagefile_usage as u64,
            peak_virtual_size: p.peak_virtual_size as u64,
            paged_pool: p.quota_paged_pool_usage as u64,
            non_paged_pool: p.quota_non_paged_pool_usage as u64,
            hard_faults: p.hard_fault_count,
            page_fault_rate: rates.page_faults,
            hard_fault_rate: rates.hard_faults,
            context_switch_rate: rates.context_switches,
            context_switches: totals.context_switches,
            io_read_ops: rates.io_ops[0],
            io_write_ops: rates.io_ops[1],
            io_other_ops: rates.io_ops[2],
            io_read_ops_total: p.read_operation_count.max(0) as u64,
            io_write_ops_total: p.write_operation_count.max(0) as u64,
            io_other_ops_total: p.other_operation_count.max(0) as u64,
            peak_threads: p.number_of_threads_high_watermark,
            ..Self::default()
        }
    }
}

/// Which process rows carry `ProcessExtra`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ExtraCounters {
    #[default]
    Off,
    /// The rows of these PIDs, sorted: the processes a details pane shows,
    /// which costs next to nothing next to every row's.
    Processes(Vec<u32>),
    /// Every row's, for a column.
    All,
}

impl ExtraCounters {
    /// The rows of `pids`, or none for no PIDs.
    pub fn processes(mut pids: Vec<u32>) -> Self {
        pids.sort_unstable();
        pids.dedup();
        if pids.is_empty() {
            Self::Off
        } else {
            Self::Processes(pids)
        }
    }

    #[cfg(any(windows, test))]
    pub(super) fn covers(&self, pid: u32) -> bool {
        match self {
            Self::Off => false,
            Self::Processes(pids) => pids.binary_search(&pid).is_ok(),
            Self::All => true,
        }
    }

    /// Whether rows that carried none under `previous` carry them now.
    pub fn adds_to(&self, previous: &Self) -> bool {
        match (self, previous) {
            (Self::Off, _) | (_, Self::All) => false,
            (Self::All, _) | (Self::Processes(_), Self::Off) => true,
            (Self::Processes(now), Self::Processes(before)) => {
                now.iter().any(|pid| before.binary_search(pid).is_err())
            }
        }
    }
}

/// A process found by image name, on demand (not part of sampling).
#[derive(Debug, Clone)]
pub struct Found {
    pub pid: u32,
    pub parent_pid: u32,
    /// Unix ms, as `actions::terminate` checks it.
    pub create_time: ProcessBirthMs,
    /// Whether the parent still runs. A process under that PID started after
    /// this one only reuses the number.
    pub parent_running: bool,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Facts, ProcessCounters, ProcessExtra, ProcessRow};
    use crate::gpu_process::GpuEngineUsage;
    use crate::identity::ProcessBirthMs;
    use crate::process::{CoreLimits, IoPriority, MemoryPriority, Processors};
    use crate::webview::WebViewInfo;

    /// A row with no field at its default. Written out in full, so that a
    /// field added to the struct has to be given a value here as well.
    fn filled() -> ProcessRow {
        ProcessRow {
            listed_by_roster: true,
            counters_pending: true,
            sequence_number: Some(7),
            instance_key: Some("412:1".into()),
            stale: true,
            sample_reused: true,
            pid: 412,
            ppid: 4,
            create_time: ProcessBirthMs(1_700_000_000_000),
            name: "contoso.exe".into(),
            user_name: Some("Contoso".into()),
            path: Some(r"C:\Program Files\Contoso\contoso.exe".into()),
            description: Some("Contoso".into()),
            company: Some("Contoso Ltd.".into()),
            version: Some("1.2.3".into()),
            signature: Some(Arc::new(crate::signatures::Signature {
                state: crate::signatures::State::Embedded,
                signer: Some("Contoso Ltd.".into()),
            })),
            facts: Facts {
                command_line: Some("contoso.exe --quiet".into()),
                architecture: Some("x64"),
                elevated: Some(true),
            },
            icon: Some(3),
            artwork: None,
            web_view: Some(Arc::new(WebViewInfo {
                browser_pid: 400,
                host_pid: Some(300),
                host_create_time: Some(ProcessBirthMs(1_699_999_999_000)),
                ..WebViewInfo::default()
            })),
            subprocess: Some(Arc::new(crate::SubprocessInfo {
                work_units: vec![crate::WorkUnit {
                    kind: 1005,
                    title: "Tab: Example".into(),
                }],
                role: Some(crate::SubprocessRole::Renderer),
            })),
            cpu: 12.5,
            cpu_time: 9_000,
            counters: ProcessCounters {
                cpu_user_time: 6_000,
                cpu_kernel_time: 3_000,
                peak_working_set: 80 << 20,
                virtual_size: 2 << 30,
                page_faults: 1_234,
                io_read_total: 10,
                io_write_total: 20,
                io_other_total: 30,
            },
            private_ws: 40 << 20,
            working_set: 64 << 20,
            commit: 50 << 20,
            io_read: 1,
            io_write: 2,
            io_other: 3,
            disk_read: Some(4),
            disk_write: Some(5),
            gpu: 6.5,
            gpu_engine: Some("GPU 0 - 3D".into()),
            gpu_engines: vec![GpuEngineUsage {
                id: "0:3d".into(),
                name: "GPU 0 - 3D".into(),
                util: 6.5,
            }],
            gpu_dedicated: Some(7),
            npu: Some(Arc::new(crate::gpu_process::NpuUsage {
                util: 14.,
                ..Default::default()
            })),
            gpu_shared: Some(8),
            net_sent: 9,
            net_received: 10,
            net_loopback_sent: Some(17),
            net_loopback_received: Some(18),
            power: Some(0.5),
            power_trend: Some(0.25),
            threads: 11,
            handles: 12,
            session_id: 1,
            base_priority: 8,
            suspended: true,
            frozen: true,
            efficiency: true,
            io_priority: Some(IoPriority::Low),
            memory_priority: Some(MemoryPriority::BelowNormal),
            core_limits: Some(CoreLimits {
                sets: Processors::of_group(0, 0b1100),
                affinity: Processors::of_group(0, 0b1111),
            }),
            app_window: true,
            window_detached: true,
            console_host_pid: Some(42),
            windows_process: true,
            windows_core: true,
            non_aggregatable: Some(true),
            app_id: Some("Contoso.App_abc!App".into()),
            package: Some("Contoso.App_1.0.0.0_x64__abc".into()),
            package_apps: Some(1),
            listed_app: true,
            extra: Some(Box::new(ProcessExtra {
                cpu_kernel: 1.5,
                cpu_user: 11.0,
                shared_ws: 13,
                peak_commit: 14,
                peak_virtual_size: 15,
                paged_pool: 16,
                non_paged_pool: 17,
                hard_faults: 18,
                page_fault_rate: 19,
                hard_fault_rate: 20,
                context_switch_rate: 21,
                context_switches: 22,
                io_read_ops: 23,
                io_write_ops: 24,
                io_other_ops: 25,
                io_read_ops_total: 26,
                io_write_ops_total: 27,
                io_other_ops_total: 28,
                disk_read_ops: Some(29),
                disk_write_ops: Some(30),
                disk_read_total: Some(31),
                disk_write_total: Some(32),
                disk_read_ops_total: Some(33),
                disk_write_ops_total: Some(34),
                peak_threads: 35,
                children: 36,
                runtime: Some(37),
            })),
        }
    }

    fn json(row: &ProcessRow) -> serde_json::Value {
        serde_json::to_value(row).unwrap()
    }

    #[test]
    fn copying_over_a_row_leaves_what_cloning_gives() {
        let source = filled();
        let empty = ProcessRow::default();
        assert_ne!(json(&source), json(&empty));

        let mut target = ProcessRow::default();
        target.clone_from(&source);
        assert_eq!(json(&target), json(&source.clone()));

        // Nothing of the previous row is left behind.
        let mut target = filled();
        target.clone_from(&empty);
        assert_eq!(json(&target), json(&empty));
    }

    #[test]
    fn copying_over_a_row_shares_strings_and_reuses_the_extra_counters() {
        let source = filled();
        let mut target = filled();
        target.extra.as_mut().unwrap().children = 0;
        let extra = target.extra.as_deref().map(std::ptr::from_ref);
        target.clone_from(&source);

        assert!(Arc::ptr_eq(&target.name, &source.name));
        assert!(Arc::ptr_eq(
            target.user_name.as_ref().unwrap(),
            source.user_name.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            target.path.as_ref().unwrap(),
            source.path.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            target.web_view.as_ref().unwrap(),
            source.web_view.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            target.subprocess.as_ref().unwrap(),
            source.subprocess.as_ref().unwrap()
        ));
        assert_eq!(target.extra.as_deref().map(std::ptr::from_ref), extra);
        assert_eq!(target.extra.as_ref().unwrap().children, 36);

        // A row without them drops the box; one with them gets its own.
        target.clone_from(&ProcessRow::default());
        assert!(target.extra.is_none());
        target.clone_from(&source);
        assert_eq!(json(&target), json(&source));
    }
}
