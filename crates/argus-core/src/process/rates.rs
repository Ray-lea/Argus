#[cfg(windows)]
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
    time::{Duration, Instant},
};

#[cfg(windows)]
use windows::Win32::Foundation::{FILETIME, HANDLE};
#[cfg(windows)]
use windows::Win32::System::SystemInformation::{GetSystemTimePreciseAsFileTime, GetTickCount64};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};
#[cfg(windows)]
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

#[cfg(windows)]
use super::facts::{self, Facts};
#[cfg(windows)]
use super::handles::{Unopened, efficiency_mode, frozen, open_instance};
#[cfg(windows)]
use super::model::{ExtraCounters, ProcessCounters, ProcessExtra, ProcessRow};
#[cfg(windows)]
use super::on_demand::all_suspended;
#[cfg(windows)]
use super::query::ProcessQuery;
#[cfg(windows)]
use super::roster;
#[cfg(windows)]
use crate::cpu::{CycleBudget, CycleClock, CycleUsage, SystemCycles, cycle_usage};
#[cfg(windows)]
use crate::disk_process::CounterGate;
#[cfg(windows)]
use crate::identity::{BirthTime, NtBirthTicks, ProcessBirthMs, ticks_to_unix_ms};
#[cfg(windows)]
use crate::meta::{FileMeta, MetaStore};
#[cfg(windows)]
use crate::nt::{ProcessEntry, ProcessIter};
#[cfg(windows)]
use crate::package::{AppMeta, Identity};
#[cfg(windows)]
use crate::paths::PathResolver;
#[cfg(windows)]
use crate::signatures::{Signature, SignatureStore};
#[cfg(windows)]
use crate::util::{OwnedHandle, filetime_ticks};
#[cfg(windows)]
use crate::webview::{self, Instance};
#[cfg(windows)]
use crate::work_units::{self, SubprocessInfo, SubprocessRole, WorkUnitTracker};

/// A process instance's cumulative counters, whose differences between two
/// samples give its rates. Kept for every process, so the optional columns
/// have rates as soon as one is shown.
#[cfg(windows)]
#[derive(Clone, Copy, Default)]
pub(super) struct Totals {
    /// Kernel and user time, 100 ns.
    pub(super) kernel_ticks: i64,
    pub(super) cpu_ticks: i64,
    pub(super) cycles: u64,
    /// Read, write and other I/O: bytes, then operations.
    pub(super) io: [i64; 3],
    pub(super) io_ops: [i64; 3],
    pub(super) page_faults: u32,
    pub(super) hard_faults: u32,
    pub(super) context_switches: u64,
    pub(super) disk: Option<crate::disk_process::DiskCounts>,
}

#[cfg(windows)]
impl Totals {
    pub(super) fn of(
        p: &crate::nt::SystemProcessInformation,
        threads: &[crate::nt::SystemThreadInformation],
        disk: Option<crate::disk_process::DiskCounts>,
    ) -> Self {
        Self {
            kernel_ticks: p.kernel_time,
            cpu_ticks: p.kernel_time + p.user_time,
            cycles: p.cycle_time,
            io: [
                p.read_transfer_count,
                p.write_transfer_count,
                p.other_transfer_count,
            ],
            io_ops: [
                p.read_operation_count,
                p.write_operation_count,
                p.other_operation_count,
            ],
            page_faults: p.page_fault_count,
            hard_faults: p.hard_fault_count,
            context_switches: threads.iter().map(|t| u64::from(t.context_switches)).sum(),
            disk,
        }
    }

    /// What a process started since the previous sample had then: nothing.
    pub(super) fn started(&self) -> Self {
        Self {
            disk: self.disk.map(|disk| crate::disk_process::DiskCounts {
                operations: disk.operations.map(|_| (0, 0)),
                ..Default::default()
            }),
            ..Self::default()
        }
    }

    /// The kernel-mode share of the CPU time since `previous`, or of the
    /// lifetime's when there was none in between.
    pub(super) fn kernel_share(&self, previous: Option<&Self>) -> f32 {
        let share = |kernel: i64, total: i64| {
            (total > 0).then(|| kernel.clamp(0, total) as f32 / total as f32)
        };
        previous
            .and_then(|p| {
                share(
                    self.kernel_ticks - p.kernel_ticks,
                    self.cpu_ticks - p.cpu_ticks,
                )
            })
            .or_else(|| share(self.kernel_ticks, self.cpu_ticks))
            .unwrap_or(0.)
    }
}

/// Per-second rates of a process's counters over one interval.
#[cfg(windows)]
#[derive(Default)]
pub(super) struct Rates {
    pub(super) io: [u64; 3],
    pub(super) io_ops: [u64; 3],
    pub(super) page_faults: u64,
    pub(super) hard_faults: u64,
    pub(super) context_switches: u64,
}

#[cfg(windows)]
impl Rates {
    pub(super) fn between(previous: &Totals, now: &Totals, secs: f64) -> Self {
        // Bytes round down; events to the nearest whole one. A count that
        // went down (threads exited with their switches) counts as none.
        let bytes = |now: i64, before: i64| ((now - before).max(0) as f64 / secs) as u64;
        let events =
            |now: u64, before: u64| (now.saturating_sub(before) as f64 / secs).round() as u64;
        let ops = |i: usize| {
            events(
                now.io_ops[i].max(0) as u64,
                previous.io_ops[i].max(0) as u64,
            )
        };
        Self {
            io: [0, 1, 2].map(|i| bytes(now.io[i], previous.io[i])),
            io_ops: [ops(0), ops(1), ops(2)],
            page_faults: events(
                u64::from(now.page_faults.wrapping_sub(previous.page_faults)),
                0,
            ),
            hard_faults: events(
                u64::from(now.hard_faults.wrapping_sub(previous.hard_faults)),
                0,
            ),
            context_switches: events(now.context_switches, previous.context_switches),
        }
    }
}

#[cfg(windows)]
pub(super) fn kernel_process(pid: u32, parent: u32, name: &str, has_path: bool) -> bool {
    pid == 4
        || (!has_path
            && parent == 4
            && matches!(
                name,
                "Registry" | "MemCompression" | "Memory Compression" | "Secure System"
            ))
}

#[cfg(windows)]
pub(super) struct Tracked {
    first_seen: Instant,
    sequence_number: Option<u64>,
    instance_key: Option<Arc<str>>,
    seen: bool,
    parent: u32,
    session: u32,
    name: Arc<str>,
    path: Option<Arc<str>>,
    meta: Option<Arc<FileMeta>>,
    pub(super) totals: Totals,
    /// Query handle, opened once per running instance and released when its
    /// snapshot has no threads. Access denial is final for that instance.
    pub(super) handle: Option<OwnedHandle>,
    /// Read on the facts thread, up to `facts::READS` times while incomplete;
    /// an instance without a query handle has none.
    facts: Facts,
    fact_reads: u8,
    fact_pending: bool,
    priorities_read: bool,
    efficiency: bool,
    io_priority: Option<super::priority::IoPriority>,
    memory_priority: Option<super::priority::MemoryPriority>,
    core_limits: Option<super::cores::CoreLimits>,
    web_view: Option<Box<webview::State>>,
    /// Parsed once from `facts.command_line` (`None` until a command line arrives).
    cmd_role: Option<Option<SubprocessRole>>,
    /// Cached subprocess info shared across unchanged snapshots.
    subprocess: Option<Arc<SubprocessInfo>>,
    package: Option<Box<Package>>,
    /// Marked critical (`category::critical`), read on the instance's first
    /// `CRITICAL_READS` samples: a service host marks itself as it starts
    /// its services, after the first sample may have seen it.
    critical: bool,
    critical_reads: u8,
    /// Path classification under Task Manager's fixed Windows-core and
    /// non-aggregatable path tables; None until the path is known.
    path_class: Option<super::category::PathClass>,
    /// Whether `package::installed_in` has already been checked for an
    /// instance without a query handle; becomes true once the path is known.
    installed_package_checked: bool,
    /// Its file's signature, once checked, and whether that was asked for.
    signature: Option<Arc<Signature>>,
    signature_asked: bool,
}

#[cfg(windows)]
const CRITICAL_READS: u8 = 10;

/// A packaged app's process: its identity, then the app once resolved.
#[cfg(windows)]
struct Package {
    identity: Identity,
    /// `identity.full_name`, shared by every snapshot's row.
    full_name: Arc<str>,
    app: Option<Arc<AppMeta>>,
    /// `identity.aumid`, until the shell turns out not to know the app (each
    /// package's Runtime Broker has an ID of its own); kept while the name is
    /// pending, as most IDs are apps'. `None` for packaged processes outside
    /// any app or services identified only by their installation folder.
    app_id: Option<Arc<str>>,
    /// The app's name if this process is the app's own executable.
    own_name: Option<Arc<str>>,
    own_artwork: Option<Arc<crate::artwork::Artwork>>,
    /// The app's artwork, for an executable of the package without an icon.
    shared_artwork: Option<Arc<crate::artwork::Artwork>>,
    /// Cached count of Start-listed apps in the package's `AppxManifest.xml`.
    package_apps: Option<u16>,
    /// While the app's name is pending, the process shows its executable's
    /// name rather than a description about to change; not for longer than
    /// `PACKAGE_WAIT`, should the shell be slow.
    since: Instant,
}
#[cfg(windows)]
const PACKAGE_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

#[cfg(windows)]
pub(super) fn cache_expired(observed: Option<Instant>, now: Instant) -> bool {
    observed.is_none_or(|at| now.saturating_duration_since(at) > Duration::from_secs(10))
}

#[cfg(windows)]
#[doc(hidden)]
pub struct ProcessTracker {
    roster: roster::Roster,
    pub(super) counted: Option<(Instant, Instant)>,
    pub(super) query: Option<ProcessQuery>,
    last_rows: Vec<ProcessRow>,
    pub(super) tracked: HashMap<(u32, NtBirthTicks), Tracked>,
    by_pid: HashMap<u32, NtBirthTicks>,
    webviews: Vec<(usize, Instance)>,
    cycle_deltas: Vec<Option<u64>>,
    kernel_shares: Vec<f32>,
    generation: bool,
    paths: PathResolver,
    /// Paths read by PID for instances that could not be opened, with when
    /// they were read. One becomes the instance's own once a snapshot started
    /// after the read lists the instance again, and is dropped when a
    /// snapshot no longer lists it.
    pub(super) path_candidates: HashMap<(u32, NtBirthTicks), (Arc<str>, Instant)>,
    meta: Arc<MetaStore>,
    signatures: Option<Arc<SignatureStore>>,
    /// `SignatureStore::told` as of the last sample.
    signatures_told: u64,
    facts: Option<facts::Reader>,
    users: Option<super::users::Reader>,
    work_units: WorkUnitTracker,
    last_instant: Option<Instant>,
    last_aligned: bool,
    last_systime: i64,
    /// The disk counters of the ordinary process query, where it has them.
    native_disk: Option<CounterGate>,
    /// The rows that carry `ProcessExtra`.
    extra: ExtraCounters,
    background: bool,
    previous_cycles: Option<SystemCycles>,
    cycle_clock: CycleClock,
    /// Total and per-processor usage from idle cycles over the latest
    /// interval, where the processor clock checked out.
    cycle_usage: Option<CycleUsage>,
    /// Threads and handles of every process in the latest sample's own query.
    counts: Option<(u32, u32)>,
}

#[cfg(windows)]
impl ProcessTracker {
    pub fn new(meta: Arc<MetaStore>) -> Self {
        Self {
            roster: roster::Roster::new(),
            counted: None,
            query: ProcessQuery::new(),
            last_rows: Vec::new(),
            tracked: HashMap::new(),
            by_pid: HashMap::new(),
            webviews: Vec::new(),
            cycle_deltas: Vec::new(),
            kernel_shares: Vec::new(),
            generation: false,
            paths: PathResolver::new(),
            path_candidates: HashMap::new(),
            meta,
            signatures: None,
            signatures_told: 0,
            facts: facts::Reader::new(),
            users: None,
            work_units: WorkUnitTracker::new(),
            last_instant: None,
            last_aligned: false,
            last_systime: 0,
            native_disk: crate::disk_process::standard_supported()
                .then(|| CounterGate::new(crate::disk_process::accounting_disabled())),
            extra: ExtraCounters::Off,
            background: false,
            previous_cycles: None,
            cycle_clock: CycleClock::new(),
            cycle_usage: None,
            counts: None,
        }
    }

    /// CPU usage from idle cycles over the latest process interval, when the
    /// processor clock checked out for it (`cpu::cycle_usage`).
    pub fn cycle_usage(&self) -> Option<&CycleUsage> {
        self.cycle_usage.as_ref()
    }

    /// Threads and handles of the whole system; none when the latest sample
    /// had no reading, or only one from a query started before it.
    pub fn thread_and_handle_counts(&self) -> Option<(u32, u32)> {
        self.counts
    }

    /// Which rows carry the counters only optional columns and the details
    /// pane show (`ProcessRow::extra`), from the next sample on.
    pub fn set_extra_counters(&mut self, rows: ExtraCounters) {
        self.extra = rows;
    }

    pub(crate) fn set_user_names(&mut self, enabled: bool, fallback: Option<super::users::Lookup>) {
        if !enabled {
            self.users = None;
        } else if self.users.is_none() {
            let keys = self
                .tracked
                .iter()
                .map(|(&(pid, _), p)| (pid, p.session))
                .collect();
            self.users = super::users::Reader::new(fallback, keys);
        }
    }

    /// Where the signatures of the files processes run come from; without a
    /// store the rows have none.
    pub fn set_signatures(&mut self, store: Arc<SignatureStore>) {
        self.signatures = Some(store);
    }

    /// While hidden or minimized, reuses each running instance's cached
    /// priority and QoS attributes instead of issuing three kernel queries
    /// per process on every background tick.
    pub fn set_background(&mut self, background: bool) {
        self.background = background;
    }

    /// When the latest accepted native counter query started.
    pub fn sample_started(&self) -> Option<Instant> {
        self.counted.map(|(started, _)| started)
    }

    /// The instance the latest accepted snapshot listed with this PID, and
    /// whether its query handle is held, which keeps the PID its own. Handles
    /// are opened and released only in `sample`.
    pub(crate) fn instance(&self, pid: u32) -> Option<(NtBirthTicks, bool, Instant)> {
        let created = *self.by_pid.get(&pid)?;
        let entry = self.tracked.get(&(pid, created))?;
        Some((created, entry.handle.is_some(), entry.first_seen))
    }

    /// Starts the next process counter query early so independent hardware
    /// queries can run concurrently on the sampler thread.
    pub fn prefetch(&mut self, logical_cpus: u32) {
        if let Some(query) = &mut self.query {
            query.prefetch(logical_cpus);
        }
    }

    pub fn sample(
        &mut self,
        logical_cpus: u32,
        precise_idle_fraction: Option<f64>,
    ) -> Vec<ProcessRow> {
        let counters = self.sample_counters(logical_cpus, precise_idle_fraction);
        self.roster.refresh();
        let mut rows = self.roster.merge(counters, self.counted, |identity| {
            let created =
                identity_time(identity.pid, identity.sequence).unwrap_or(ProcessBirthMs::PENDING);
            let kernel = kernel_process(identity.pid, identity.parent, &identity.name, false);
            let path_class = super::category::pending_name_class(&identity.name);
            let windows_core = kernel || path_class.windows_core;
            let fixed_isolated = kernel || path_class.non_aggregatable;
            ProcessRow {
                pid: identity.pid,
                ppid: identity.parent,
                name: identity.name.clone(),
                create_time: created,
                counters_pending: true,
                sample_reused: true,
                windows_process: kernel,
                windows_core,
                non_aggregatable: (fixed_isolated != windows_core).then_some(fixed_isolated),
                ..Default::default()
            }
        });
        // Keep live titles out of both row caches. Even when the process
        // query stalls, an expired browser reading must leave the display.
        self.attach_subprocesses(&mut rows);
        if self.extra != ExtraCounters::Off {
            let now = ticks_to_unix_ms(filetime_ticks(unsafe { GetSystemTimePreciseAsFileTime() }));
            count_lineage(&mut rows, now, unsafe { GetTickCount64() });
        }
        rows
    }

    pub(super) fn sample_counters(
        &mut self,
        logical_cpus: u32,
        precise_idle_fraction: Option<f64>,
    ) -> Vec<ProcessRow> {
        self.cycle_usage = None;
        self.counts = None;
        if let Some(reader) = &self.facts {
            for (key, facts) in reader.answers() {
                if let Some(entry) = self.tracked.get_mut(&key) {
                    entry.facts.merge(facts);
                    entry.fact_pending = false;
                }
            }
        }
        let (queried, poll_started) = match self.query.as_mut() {
            Some(query) => query.read_with_start(logical_cpus),
            None => (None, Instant::now()),
        };
        let Some((buf, returned, observed)) = queried else {
            // Keep both counter baselines until another real observation arrives.
            self.last_aligned = false;
            let stale = cache_expired(self.last_instant, poll_started);
            return self
                .last_rows
                .iter()
                .cloned()
                .map(|mut row| {
                    row.stale = stale;
                    row.sample_reused = true;
                    row
                })
                .collect();
        };
        let now = observed.clock.at;
        self.counted = Some((observed.started, now));
        let systime = observed.systime;
        let mut cycles = observed.cycles;
        if observed.logical_cpus != logical_cpus {
            self.previous_cycles = None;
            self.cycle_clock.clear();
            cycles = None;
        }
        let clock = self.cycle_clock.sample(logical_cpus, &observed.clock);
        // The system's idle fraction spans one tick, whereas the recovered
        // process rates span the whole gap since their last successful query.
        let aligned = now >= poll_started && observed.started >= poll_started;
        let precise_idle_fraction = (aligned && self.last_aligned)
            .then_some(precise_idle_fraction)
            .flatten();
        self.last_aligned = aligned;
        let system_delta = cycles
            .as_ref()
            .zip(self.previous_cycles.as_ref())
            .and_then(|(n, p)| n.delta(p));
        let idle_deltas = cycles
            .as_ref()
            .zip(self.previous_cycles.as_ref())
            .and_then(|(n, p)| n.idle_deltas(p));
        let mut budget = CycleBudget::new(system_delta.map(|d| d.total()));
        // Files still being checked are asked for again once some were told.
        let told = self.signatures.as_ref().map_or(0, |store| store.told());
        let signatures_told = std::mem::replace(&mut self.signatures_told, told) != told;
        self.previous_cycles = cycles;
        const MAX_RATE_INTERVAL_SECS: f64 = 35.0;
        let elapsed = self
            .last_instant
            .map(|t| now.saturating_duration_since(t).as_secs_f64())
            .filter(|&s| s > 0.0 && s <= MAX_RATE_INTERVAL_SECS);
        let prev_systime = self.last_systime;
        self.last_instant = Some(now);
        self.last_systime = systime;
        let stale = cache_expired(Some(now), Instant::now());

        let capacity_ticks = elapsed.map(|s| s * 1e7 * logical_cpus as f64);
        self.generation = !self.generation;
        let mut rows = Vec::with_capacity(self.tracked.len() + 32);
        self.cycle_deltas.clear();
        self.kernel_shares.clear();
        self.webviews.clear();
        let core_map = super::cores::core_map();
        if let Some(users) = &mut self.users {
            users.poll(observed.started);
        }

        let (mut thread_count, mut handle_count) = (0_u32, 0_u32);
        for ProcessEntry { info: p, threads } in ProcessIter::new(buf) {
            thread_count = thread_count.saturating_add(p.number_of_threads);
            handle_count = handle_count.saturating_add(p.handle_count);
            let pid = p.unique_process_id.0 as usize as u32;
            if pid == 0 {
                continue; // System Idle Process: it is the absence of load, not a process.
            }
            let key = (pid, NtBirthTicks(p.create_time));
            let disk = self.native_disk.as_mut().and_then(|gate| {
                gate.pass(crate::disk_process::standard_counters(buf, returned, p))
            });
            let totals = Totals::of(p, threads, disk);

            let (entry, prev) = match self.tracked.entry(key) {
                Entry::Occupied(slot) => {
                    let t = slot.into_mut();
                    // Listed before the read and again by a snapshot started
                    // after it, the instance held its PID throughout.
                    if t.path.is_none()
                        && let Entry::Occupied(candidate) = self.path_candidates.entry(key)
                        && candidate.get().1 <= observed.started
                    {
                        t.path = Some(candidate.remove().0);
                    }
                    let prev = t.totals;
                    (t, Some(prev))
                }
                Entry::Vacant(slot) => {
                    let name: Arc<str> = unsafe { p.image_name.to_string_lossy() }.into();
                    // The path is read by PID. Read while the instance is held
                    // open, it is the instance's own; none is read once another
                    // process may hold the PID. Without a handle the PID may
                    // have passed on already: the path waits in
                    // `path_candidates` for a later snapshot to settle it.
                    let opened = open_instance(pid, key.1);
                    let path = match &opened {
                        Ok(_) => self.paths.image_path(pid).map(Arc::from),
                        Err(Unopened::Gone) => None,
                        Err(Unopened::Unchecked) => {
                            if let Some(path) = self.paths.image_path(pid) {
                                self.path_candidates
                                    .insert(key, (path.into(), Instant::now()));
                            }
                            None
                        }
                    };
                    let runtime =
                        webview::is_webview(&name).then(|| Box::new(webview::State::default()));
                    self.by_pid.insert(pid, key.1);
                    // Started since the last sample: everything it consumed is new.
                    let started = elapsed.is_some() && p.create_time > prev_systime;
                    let prev = started.then(|| totals.started());
                    // Exited objects can remain in native snapshots while
                    // another owner holds a handle. Do not prolong that lifetime.
                    let handle = opened.ok().filter(|_| p.number_of_threads != 0);
                    let package = handle
                        .as_ref()
                        .and_then(|h| crate::package::identity(h.0))
                        .map(|identity| {
                            let full_name: Arc<str> = identity.full_name.as_ref().into();
                            let app_id = identity.aumid.as_deref().map(Arc::from);
                            let package_apps = self.meta.cached_package_apps(&full_name);
                            Box::new(Package {
                                full_name,
                                app_id,
                                identity,
                                app: None,
                                own_name: None,
                                own_artwork: None,
                                shared_artwork: None,
                                package_apps,
                                since: now,
                            })
                        });
                    let sequence_number = handle
                        .as_ref()
                        .and_then(|handle| roster::sequence(handle.0));
                    let instance_key =
                        sequence_number.map(|sequence| format!("{pid}:seq:{sequence}").into());
                    (
                        slot.insert(Tracked {
                            first_seen: now,
                            sequence_number,
                            instance_key,
                            seen: self.generation,
                            parent: p.inherited_from_unique_process_id.0 as usize as u32,
                            session: p.session_id,
                            name,
                            path,
                            meta: None,
                            totals,
                            handle,
                            facts: Facts::default(),
                            fact_reads: 0,
                            fact_pending: false,
                            priorities_read: false,
                            efficiency: false,
                            io_priority: None,
                            memory_priority: None,
                            core_limits: None,
                            web_view: runtime,
                            cmd_role: None,
                            subprocess: None,
                            package,
                            critical: false,
                            critical_reads: 0,
                            path_class: None,
                            installed_package_checked: false,
                            signature: None,
                            signature_asked: false,
                        }),
                        prev,
                    )
                }
            };
            entry.seen = self.generation;
            if p.number_of_threads == 0 {
                // Release our reference before the next snapshot; otherwise it
                // can keep this zero-thread record present indefinitely. Its
                // final CPU and I/O counters still come from this snapshot.
                entry.handle = None;
                entry.efficiency = false;
                entry.io_priority = None;
                entry.memory_priority = None;
                entry.core_limits = None;
                entry.priorities_read = true;
            } else if !self.background || !entry.priorities_read {
                entry.efficiency = entry.handle.as_ref().is_some_and(|h| efficiency_mode(h.0));
                entry.io_priority = entry
                    .handle
                    .as_ref()
                    .and_then(|h| super::priority::io_priority(h.0));
                entry.memory_priority = entry
                    .handle
                    .as_ref()
                    .and_then(|h| super::priority::memory_priority(h.0));
                entry.core_limits = entry
                    .handle
                    .as_ref()
                    .zip(core_map.as_deref())
                    .and_then(|(h, map)| super::cores::read_limits(h.0, map));
                entry.priorities_read = true;
            }
            // Packaged processes skip `IsProcessCritical`, matching Task
            // Manager (`WdcApplicationsMonitor::IsCriticalProcess`).
            if !entry.critical
                && entry.package.is_none()
                && entry.critical_reads < CRITICAL_READS
                && let Some(handle) = &entry.handle
            {
                entry.critical = super::category::critical(handle.0);
                entry.critical_reads += 1;
            }
            if entry.path_class.is_none()
                && let Some(path) = &entry.path
            {
                entry.path_class = Some(super::category::classify(
                    path,
                    super::category::Roots::current(),
                ));
            }
            if !entry.installed_package_checked
                && let Some(path) = &entry.path
            {
                entry.installed_package_checked = true;
                if entry.handle.is_none()
                    && entry.package.is_none()
                    && let Some(installed) = crate::package::installed_in(path)
                {
                    let full_name: Arc<str> = installed.into();
                    let package_apps = self.meta.cached_package_apps(&full_name);
                    entry.package = Some(Box::new(Package {
                        identity: Identity {
                            aumid: None,
                            full_name: installed.into(),
                        },
                        full_name,
                        app: None,
                        app_id: None,
                        own_name: None,
                        own_artwork: None,
                        shared_artwork: None,
                        package_apps,
                        since: now,
                    }));
                }
            }
            if let Some(runtime) = entry.web_view.as_mut() {
                if let Some(line) = &entry.facts.command_line {
                    runtime.learn_command_line(line.clone());
                }
                runtime.query(entry.handle.as_ref().map(|h| h.0));
                self.webviews.push((rows.len(), key));
                // The WebView parser reads the line on this thread anyway.
                if entry.facts.command_line.is_none() {
                    entry.facts.command_line = runtime.command_line().cloned();
                }
            }
            if entry.handle.is_some()
                && !entry.fact_pending
                && entry.fact_reads < facts::READS
                && !entry.facts.complete()
                && self
                    .facts
                    .as_ref()
                    .is_some_and(|reader| reader.request(key, entry.facts.clone()))
            {
                entry.fact_reads += 1;
                entry.fact_pending = true;
            }
            if entry.meta.as_ref().is_none_or(|m| m.needs_refresh(now))
                && let Some(path) = &entry.path
                && let Some(meta) = self.meta.get_or_request(path)
            {
                entry.meta = Some(meta);
            }
            if entry.signature.is_none()
                && (signatures_told || !entry.signature_asked)
                && let Some((store, path)) = self.signatures.as_ref().zip(entry.path.as_ref())
            {
                entry.signature = store.get_or_request(path, entry.first_seen);
                entry.signature_asked = true;
            }
            if let Some(package) = entry.package.as_mut()
                && package
                    .app
                    .as_ref()
                    .is_none_or(|a| a.retry_at.is_some_and(|t| now >= t))
            {
                if package.package_apps.is_none() {
                    package.package_apps = self.meta.cached_package_apps(&package.full_name);
                }
                if let Some(app) = self.meta.app_or_request(&package.identity) {
                    let own = app.for_executable(entry.path.as_deref());
                    package.own_name = own.and_then(|a| a.name.clone());
                    package.own_artwork = own.and_then(|a| a.artwork.clone());
                    package.shared_artwork =
                        app.artwork_within(&package.full_name, entry.path.as_deref());
                    if app.name.is_none() {
                        package.app_id = None;
                    }
                    if app.package_apps.is_some() {
                        package.package_apps = app.package_apps;
                    }
                    package.app = Some(app);
                }
            }

            let (cpu, rates) = match (&prev, capacity_ticks, elapsed) {
                (Some(previous), Some(cap), Some(secs)) if cap > 0.0 => {
                    let cpu = ((totals.cpu_ticks - previous.cpu_ticks).max(0) as f64 / cap * 100.0)
                        .min(100.0) as f32;
                    (cpu, Rates::between(previous, &totals, secs))
                }
                _ => (0.0, Rates::default()),
            };
            let delta = prev
                .and_then(|previous| p.cycle_time.checked_sub(previous.cycles))
                .filter(|_| p.cycle_time != 0 || totals.cpu_ticks == 0);
            budget.add(delta);
            self.cycle_deltas.push(delta);
            self.kernel_shares.push(totals.kernel_share(prev.as_ref()));
            entry.totals = totals;
            let disk_rates = crate::disk_process::interval_rates(
                prev.and_then(|previous| previous.disk),
                disk,
                elapsed,
            );

            let suspended = all_suspended(threads);
            let meta = entry.meta.as_deref();
            let kernel = kernel_process(pid, entry.parent, &entry.name, entry.path.is_some());
            let private_ws = p.working_set_private_size.max(0) as u64;
            let mut row = ProcessRow {
                listed_by_roster: false,
                counters_pending: false,
                sequence_number: entry.sequence_number,
                instance_key: entry.instance_key.clone(),
                stale,
                sample_reused: false,
                pid,
                ppid: p.inherited_from_unique_process_id.0 as usize as u32,
                create_time: key.1.to_birth_ms(),
                name: entry.name.clone(),
                user_name: self
                    .users
                    .as_mut()
                    .and_then(|users| users.name(pid, p.session_id, entry.first_seen)),
                path: entry.path.clone(),
                description: match entry.package.as_deref() {
                    Some(p)
                        if p.app_id.is_some()
                            && p.app.is_none()
                            && now.saturating_duration_since(p.since) < PACKAGE_WAIT =>
                    {
                        None
                    }
                    Some(Package {
                        own_name: Some(name),
                        ..
                    }) => Some(name.clone()),
                    _ => meta.and_then(|m| m.description.clone()),
                },
                company: meta.and_then(|m| m.company.clone()),
                version: meta.and_then(|m| m.version.clone()),
                signature: entry.signature.clone(),
                facts: entry.facts.clone(),
                icon: meta.and_then(|m| m.icon),
                artwork: entry
                    .package
                    .as_ref()
                    .and_then(|p| p.own_artwork.clone())
                    .or_else(|| meta.and_then(|m| m.artwork.clone()))
                    .or_else(|| {
                        meta.filter(|m| m.generic_icon)
                            .and(entry.package.as_ref())
                            .and_then(|p| p.shared_artwork.clone())
                    }),
                web_view: None,
                subprocess: None,
                cpu,
                cpu_time: (totals.cpu_ticks.max(0) / 10_000) as u64,
                counters: ProcessCounters::from_snapshot(p),
                private_ws,
                working_set: p.working_set_size as u64,
                commit: p.private_page_count as u64,
                io_read: rates.io[0],
                io_write: rates.io[1],
                io_other: rates.io[2],
                // Filled from `disk` below.
                disk_read: None,
                disk_write: None,
                gpu: 0.0,
                gpu_engine: None,
                gpu_engines: Vec::new(),
                npu: None,
                gpu_dedicated: None,
                gpu_shared: None,
                net_sent: 0,
                net_received: 0,
                net_loopback_sent: None,
                net_loopback_received: None,
                // The host estimates them once the disk rates are in.
                power: None,
                power_trend: None,
                threads: p.number_of_threads,
                handles: p.handle_count,
                session_id: p.session_id,
                base_priority: p.base_priority,
                suspended,
                // Only fully suspended processes can be frozen: one query for
                // the few of them, none for the rest.
                frozen: suspended && entry.handle.as_ref().is_some_and(|h| frozen(h.0)),
                efficiency: entry.efficiency,
                io_priority: entry.io_priority,
                memory_priority: entry.memory_priority,
                core_limits: entry.core_limits.clone(),
                app_window: false,
                window_detached: false,
                console_host_pid: None,
                windows_process: meta.is_some_and(|m| m.windows_component) || kernel,
                windows_core: {
                    let path_class = entry.path_class.unwrap_or_default();
                    kernel || entry.critical || path_class.windows_core
                },
                non_aggregatable: {
                    let path_class = entry.path_class.unwrap_or_default();
                    let windows_core = kernel || entry.critical || path_class.windows_core;
                    let fixed_isolated = kernel || path_class.non_aggregatable;
                    (fixed_isolated != windows_core).then_some(fixed_isolated)
                },
                app_id: entry.package.as_ref().and_then(|p| p.app_id.clone()),
                package: entry.package.as_ref().map(|p| p.full_name.clone()),
                package_apps: entry.package.as_ref().and_then(|p| p.package_apps),
                listed_app: entry.package.as_ref().is_some_and(|p| {
                    p.own_name.is_some() && p.app.as_ref().is_some_and(|app| app.listed)
                }),
                extra: self
                    .extra
                    .covers(pid)
                    .then(|| Box::new(ProcessExtra::of(p, &totals, &rates, private_ws))),
            };
            super::disk::fill(&mut row, disk, disk_rates);
            rows.push(row);
        }
        self.counts = aligned.then_some((thread_count, handle_count));
        if let Some(users) = &mut self.users {
            users.refresh(self.background, rows.iter().map(|p| (p.pid, p.session_id)));
        }
        // A retained handle keeps the old instance queryable after exit and PID
        // reuse. Include its last interval before releasing the handle. Never
        // subtract sums of cumulative process counters: exits can make them fall.
        use crate::diagnostics::memory::{self, Estimate};
        let mut handles = 0;
        let mut strings = 0;
        let mut facts = Estimate::default();
        self.tracked.retain(|key, removed| {
            if removed.seen == self.generation {
                handles += usize::from(removed.handle.is_some());
                strings += removed.name.len() + removed.path.as_deref().map_or(0, str::len);
                let f = &removed.facts;
                if f.command_line.is_some() || f.architecture.is_some() || f.elevated.is_some() {
                    facts.count += 1;
                    facts.bytes +=
                        size_of::<Facts>() + f.command_line.as_deref().map_or(0, str::len);
                }
                return true;
            }
            budget.add(
                removed
                    .handle
                    .as_ref()
                    .and_then(|handle| process_cycles(handle.0))
                    .and_then(|last| last.checked_sub(removed.totals.cycles)),
            );
            if self.by_pid.get(&key.0) == Some(&key.1) {
                self.by_pid.remove(&key.0);
            }
            false
        });
        // An instance no longer listed may have left its PID to another
        // process before its path was read.
        self.path_candidates
            .retain(|key, _| self.tracked.contains_key(key));
        // Reuse the steady-state table without retaining a process storm's peak.
        let reserve = self.tracked.len() + 32;
        if self.tracked.capacity() > reserve * 2 {
            self.tracked.shrink_to(reserve);
        }
        if self.by_pid.capacity() > reserve * 2 {
            self.by_pid.shrink_to(reserve);
        }
        if self.path_candidates.capacity() > (self.path_candidates.len() + 8) * 2 {
            self.path_candidates
                .shrink_to(self.path_candidates.len() + 8);
        }
        // The exited processes have let go of their executables' metadata.
        self.meta.sweep();
        self.resolve_webviews(&mut rows);
        if self.webviews.capacity() > (self.webviews.len() + 8) * 2 {
            self.webviews.shrink_to(self.webviews.len() + 8);
        }
        if elapsed.is_some()
            && let Some(capacity) = self.cycle_clock.capacity(
                clock,
                &budget,
                system_delta.map(|d| d.idle),
                precise_idle_fraction,
            )
        {
            for (row, &delta) in rows.iter_mut().zip(&self.cycle_deltas) {
                if let Some(delta) = delta
                    && delta as f64 <= capacity * 1.03
                {
                    row.cpu = (delta as f64 / capacity * 100.).clamp(0., 100.) as f32;
                }
            }
            self.cycle_usage = idle_deltas
                .as_deref()
                .and_then(|idle| cycle_usage(capacity, idle));
        }
        for (row, &kernel) in rows.iter_mut().zip(&self.kernel_shares) {
            if let Some(extra) = row.extra.as_mut() {
                extra.cpu_kernel = row.cpu * kernel;
                extra.cpu_user = row.cpu - extra.cpu_kernel;
            }
        }
        if self.cycle_deltas.capacity() > reserve * 2 {
            self.cycle_deltas.shrink_to(reserve);
        }
        if self.kernel_shares.capacity() > reserve * 2 {
            self.kernel_shares.shrink_to(reserve);
        }
        self.last_rows.clone_from(&rows);
        if self.last_rows.capacity() > reserve * 2 {
            self.last_rows.shrink_to(reserve);
        }
        let mut instances = Estimate::map(&self.tracked);
        instances.bytes += Estimate::map(&self.by_pid).bytes + strings;
        memory::INSTANCES.publish(instances);
        memory::HANDLE_SLOTS.publish(Estimate::new(handles, handles * size_of::<OwnedHandle>()));
        memory::FACTS.publish(facts);
        let mut paths = Estimate::map(&self.path_candidates);
        paths.bytes += self
            .path_candidates
            .values()
            .map(|(s, _)| s.len())
            .sum::<usize>();
        memory::CANDIDATES.publish(paths);
        memory::ROWS.publish(Estimate::vector(&self.last_rows));
        rows
    }

    fn resolve_webviews(&mut self, rows: &mut [ProcessRow]) {
        for i in 0..self.webviews.len() {
            let (index, key) = self.webviews[i];
            if !rows
                .get(index)
                .is_some_and(|r| r.pid == key.0 && r.create_time == key.1.to_birth_ms())
            {
                continue;
            }
            let get = |pid| {
                let created = *self.by_pid.get(&pid)?;
                let entry = self.tracked.get(&(pid, created))?;
                Some(webview::Node {
                    instance: (pid, created),
                    parent: entry.parent,
                    session: entry.session,
                    name: &entry.name,
                    path: entry.path.as_ref(),
                    runtime: entry.web_view.as_deref(),
                })
            };
            let Some(start) = get(key.0) else {
                continue;
            };
            let context = webview::resolve(start, get);
            if context.browser != key
                && let Some(browser) = self.tracked.get_mut(&context.browser)
                && let Some(runtime) = browser.web_view.as_mut()
            {
                runtime.learn_context(&context);
            }
            let host_app = context.host.and_then(|host| {
                self.tracked
                    .get(&host)?
                    .package
                    .as_ref()?
                    .app
                    .as_ref()?
                    .name
                    .clone()
            });
            let entry = self.tracked.get_mut(&key).unwrap();
            // A WebView2 process inherits its host's package identity, or falls
            // back to its verified live host's packaged app name.
            let app = entry
                .package
                .as_ref()
                .and_then(|p| p.app.as_ref()?.name.clone())
                .or(host_app);
            let runtime = entry.web_view.as_mut().unwrap();
            rows[index].web_view = Some(runtime.view(context, &self.meta, app));
        }
    }

    fn attach_subprocesses(&mut self, rows: &mut [ProcessRow]) {
        let Some((snapshot, _)) = self.counted else {
            return;
        };
        // Request the next read only after observing process instances.
        let reading = self.work_units.sample(self.background);
        let instance = |row: &ProcessRow| {
            let &created = self.by_pid.get(&row.pid)?;
            (!row.counters_pending && row.threads > 0 && created.to_birth_ms() == row.create_time)
                .then_some((row.pid, created))
        };
        let mut browser_parents = std::collections::HashSet::new();
        for row in rows.iter() {
            let Some(key) = instance(row) else {
                continue;
            };
            let Some(entry) = self.tracked.get_mut(&key) else {
                continue;
            };
            if entry.cmd_role.is_none()
                && let Some(line) = entry.facts.command_line.as_deref()
            {
                entry.cmd_role = Some(work_units::parse_image_role(Some(&entry.name), line));
            }
            if entry.cmd_role.flatten().is_some()
                && row.ppid != 0
                && row.ppid != row.pid
                && let Some(&parent_created) = self.by_pid.get(&row.ppid)
                && parent_created <= key.1
                && let Some(parent) = self.tracked.get(&(row.ppid, parent_created))
                && parent.session == row.session_id
                && parent.name.eq_ignore_ascii_case(&row.name)
            {
                browser_parents.insert((row.ppid, parent_created));
            }
        }
        let mut webview_owner_changed = false;
        for row in rows.iter_mut() {
            let Some(key) = instance(row) else {
                continue;
            };
            let (units, webview_owner) = match reading {
                Some(reading) => {
                    let entry = self.tracked.get(&key);
                    match entry.and_then(|entry| {
                        let held = entry.handle.is_some();
                        if (!held && row.sample_reused)
                            || !reading.covers(entry.first_seen, held, snapshot)
                            || entry
                                .sequence_number
                                .zip(row.sequence_number)
                                .is_some_and(|(a, b)| a != b)
                        {
                            return None;
                        }
                        let Some(host) = reading.by_host.get(&row.pid) else {
                            return Some((&[][..], entry.web_view.is_some().then_some(None)));
                        };
                        let mut verified_owner = None;
                        if host.owner_pid != 0
                            && host.owner_pid != row.pid
                            && let Some(&owner_created) = self.by_pid.get(&host.owner_pid)
                            && let Some(owner) = self.tracked.get(&(host.owner_pid, owner_created))
                        {
                            if owner.session != entry.session {
                                return Some((&[][..], entry.web_view.is_some().then_some(None)));
                            }
                            if entry.web_view.is_some()
                                && !webview::is_webview(&owner.name)
                                && reading.covers(
                                    owner.first_seen,
                                    owner.handle.is_some(),
                                    snapshot,
                                )
                            {
                                verified_owner = Some((host.owner_pid, owner_created));
                            }
                        }
                        Some((
                            host.units.as_slice(),
                            entry.web_view.is_some().then_some(verified_owner),
                        ))
                    }) {
                        Some(pair) => pair,
                        None => (&[][..], None),
                    }
                }
                None => (&[][..], None),
            };
            let Some(entry) = self.tracked.get_mut(&key) else {
                continue;
            };
            if let Some(owner) = webview_owner
                && let Some(runtime) = entry.web_view.as_mut()
                && runtime.set_work_unit_owner(owner)
            {
                webview_owner_changed = true;
            }
            let role = entry.cmd_role.flatten().or_else(|| {
                browser_parents
                    .contains(&key)
                    .then_some(SubprocessRole::Browser)
            });
            if units.is_empty() && role.is_none() {
                entry.subprocess = None;
                continue;
            }
            let unchanged = entry
                .subprocess
                .as_deref()
                .is_some_and(|prev| prev.role == role && prev.work_units.as_slice() == units);
            if !unchanged {
                entry.subprocess = Some(Arc::new(SubprocessInfo {
                    work_units: units.to_vec(),
                    role,
                }));
            }
            row.subprocess = entry.subprocess.clone();
        }
        if webview_owner_changed {
            self.resolve_webviews(rows);
        }
    }
}

/// Each listed instance's children and its time since it started, `now`
/// being the wall clock and `uptime` the time since system startup, in ms.
/// A child is a later instance naming it as parent: a reused PID's earlier
/// owner is no parent of later processes. A creation time of 0 is system
/// startup; a negative one is unknown.
#[cfg(windows)]
pub(super) fn count_lineage(rows: &mut [ProcessRow], now: i64, uptime: u64) {
    // Only rows carrying the counters keep a count: for the details pane's
    // few, the lookup stays that small.
    let started: HashMap<u32, ProcessBirthMs> = rows
        .iter()
        .filter(|row| row.extra.is_some() && row.create_time.is_known())
        .map(|row| (row.pid, row.create_time))
        .collect();
    let mut children: HashMap<u32, u32> = HashMap::new();
    for row in rows
        .iter()
        .filter(|row| row.create_time.is_known() && row.ppid != row.pid)
    {
        if started
            .get(&row.ppid)
            .is_some_and(|&parent| parent <= row.create_time)
        {
            *children.entry(row.ppid).or_default() += 1;
        }
    }
    for row in rows {
        let created = row.create_time;
        let Some(extra) = row.extra.as_mut() else {
            continue;
        };
        extra.children = children.get(&row.pid).copied().unwrap_or(0);
        extra.runtime = match created.birth() {
            BirthTime::KernelBoot => Some(uptime),
            BirthTime::Verified(birth) => Some(now.saturating_sub(birth.get()).max(0) as u64),
            BirthTime::Pending => None,
        };
    }
}

#[cfg(windows)]
pub(super) fn process_cycles(process: HANDLE) -> Option<u64> {
    let mut cycles = 0;
    unsafe { QueryProcessCycleTime(process, &mut cycles) }
        .is_ok()
        .then_some(cycles)
}

#[cfg(windows)]
fn identity_time(pid: u32, sequence: u64) -> Option<ProcessBirthMs> {
    let handle =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    if roster::sequence(handle.0) != Some(sequence) {
        return None;
    }
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    Some(NtBirthTicks(filetime_ticks(created)).to_birth_ms())
}
