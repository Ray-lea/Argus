use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

use super::facts::Facts;
#[cfg(windows)]
use super::rates::{Rates, Totals};
use crate::identity::ProcessBirthMs;
use crate::webview::WebViewInfo;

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
    pub path: Option<Arc<str>>,
    /// A packaged app's display name for its own executable, otherwise the
    /// executable's file description.
    pub description: Option<Arc<str>>,
    pub company: Option<Arc<str>>,
    /// File version from the executable's version resource.
    pub version: Option<Arc<str>>,
    #[serde(flatten)]
    pub facts: Facts,
    pub icon: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_view: Option<Arc<WebViewInfo>>,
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
    /// Resident GPU memory, bytes; absent while the provider cannot report it.
    pub gpu_dedicated: Option<u64>,
    pub gpu_shared: Option<u64>,
    /// Network bytes per second, when per-process traffic is measured (ETW).
    pub net_sent: u64,
    pub net_received: u64,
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
    pub io_priority: Option<crate::actions::IoPriority>,
    pub memory_priority: Option<crate::actions::MemoryPriority>,
    /// Owns a taskbar window, which puts it under "Apps" (see `app_windows`).
    pub app_window: bool,
    /// Windows component identity for display grouping, not an action safety check.
    pub windows_process: bool,
    /// The counters only optional columns and the details pane show, for
    /// the rows asked for (`ProcessTracker::set_extra_counters`): for every
    /// process, they make serializing a snapshot about half as costly again. Boxed: inline,
    /// they would add about 250 bytes to every row that sampling moves and
    /// sorts, shown or not.
    #[serde(flatten)]
    pub extra: Option<Box<ProcessExtra>>,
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
            path: self.path.clone(),
            description: self.description.clone(),
            company: self.company.clone(),
            version: self.version.clone(),
            facts: self.facts.clone(),
            icon: self.icon,
            web_view: self.web_view.clone(),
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
            gpu_dedicated: self.gpu_dedicated,
            gpu_shared: self.gpu_shared,
            net_sent: self.net_sent,
            net_received: self.net_received,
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
            app_window: self.app_window,
            windows_process: self.windows_process,
            extra: self.extra.clone(),
        }
    }

    fn clone_from(&mut self, source: &Self) {
        self.listed_by_roster = source.listed_by_roster;
        self.counters_pending = source.counters_pending;
        self.sequence_number = source.sequence_number;
        clone_arc_opt(&mut self.instance_key, &source.instance_key);
        self.stale = source.stale;
        self.sample_reused = source.sample_reused;
        self.pid = source.pid;
        self.ppid = source.ppid;
        self.create_time = source.create_time;
        if !Arc::ptr_eq(&self.name, &source.name) {
            self.name = source.name.clone();
        }
        clone_arc_opt(&mut self.path, &source.path);
        clone_arc_opt(&mut self.description, &source.description);
        clone_arc_opt(&mut self.company, &source.company);
        clone_arc_opt(&mut self.version, &source.version);
        clone_arc_opt(&mut self.facts.command_line, &source.facts.command_line);
        self.facts.architecture = source.facts.architecture;
        self.facts.elevated = source.facts.elevated;
        self.icon = source.icon;
        clone_arc_opt(&mut self.web_view, &source.web_view);
        self.cpu = source.cpu;
        self.cpu_time = source.cpu_time;
        self.counters.clone_from(&source.counters);
        self.private_ws = source.private_ws;
        self.working_set = source.working_set;
        self.commit = source.commit;
        self.io_read = source.io_read;
        self.io_write = source.io_write;
        self.io_other = source.io_other;
        self.disk_read = source.disk_read;
        self.disk_write = source.disk_write;
        self.gpu = source.gpu;
        clone_arc_opt(&mut self.gpu_engine, &source.gpu_engine);
        self.gpu_engines.clone_from(&source.gpu_engines);
        self.gpu_dedicated = source.gpu_dedicated;
        self.gpu_shared = source.gpu_shared;
        self.net_sent = source.net_sent;
        self.net_received = source.net_received;
        self.power = source.power;
        self.power_trend = source.power_trend;
        self.threads = source.threads;
        self.handles = source.handles;
        self.session_id = source.session_id;
        self.base_priority = source.base_priority;
        self.suspended = source.suspended;
        self.frozen = source.frozen;
        self.efficiency = source.efficiency;
        self.io_priority = source.io_priority;
        self.memory_priority = source.memory_priority;
        self.app_window = source.app_window;
        self.windows_process = source.windows_process;
        match (&mut self.extra, &source.extra) {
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
    path: Option<Arc<str>>,
    description: Option<Arc<str>>,
    company: Option<Arc<str>>,
    version: Option<Arc<str>>,
    #[serde(flatten)]
    facts: Facts,
    icon: Option<u32>,
    web_view: Option<Arc<WebViewInfo>>,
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
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    gpu_dedicated: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_opt_u64")]
    gpu_shared: Option<u64>,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    net_sent: u64,
    #[serde(deserialize_with = "crate::serde_intern::flex_u64")]
    net_received: u64,
    power: Option<f32>,
    power_trend: Option<f32>,
    threads: u32,
    handles: u32,
    session_id: u32,
    base_priority: i32,
    suspended: bool,
    frozen: bool,
    efficiency: bool,
    io_priority: Option<crate::actions::IoPriority>,
    memory_priority: Option<crate::actions::MemoryPriority>,
    app_window: bool,
    windows_process: bool,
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
            path: w.path,
            description: w.description,
            company: w.company,
            version: w.version,
            facts: w.facts,
            icon: w.icon,
            web_view: w.web_view,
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
            gpu_dedicated: w.gpu_dedicated,
            gpu_shared: w.gpu_shared,
            net_sent: w.net_sent,
            net_received: w.net_received,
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
            app_window: w.app_window,
            windows_process: w.windows_process,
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
