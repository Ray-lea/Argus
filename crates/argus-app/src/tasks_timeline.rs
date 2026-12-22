//! Local task timelines, process attribution and energy accounting.
//!
//! A task is a user- or AI-defined group of process instances. Descendants of
//! its roots are attached only while the parent instance is present in the
//! current process snapshot, so a reused PID cannot adopt unrelated children.
//! Counters are accumulated from consecutive samples only. When several tasks
//! contain the same instance at the same time, each task receives an equal
//! share of that interval's activity; memory peaks are not divided because
//! shared working set is not an additive resource.
//!
//! Energy figures have two deliberately separate meanings. `estimated*`
//! values allocate measured CPU/GPU energy by the task's share of all process
//! activity. `observed*` values are the whole machine's measured CPU package
//! and GPU board energy while the task was active; they are not process-local
//! measurements and must not be summed across tasks.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argus_core::Snapshot;
use serde::{Deserialize, Serialize};

mod detect;
mod integrity;

use integrity::{IntegrityBlock, IntegrityStatus};

/// Current independent task-store layout. This is not the v5/v6 history format.
/// v2 adds the signed integrity block; v1 files are read and upgraded on next save.
const TASK_STORE_VERSION: u32 = 2;
/// A long gap, including sleep or a stalled sampler, contributes no counters.
const MAX_INTERVAL_MS: i64 = 35_000;
/// Completed tasks are retained for 30 days and bounded in count.
const COMPLETED_RETENTION_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_COMPLETED_TASKS: usize = 50;
const MAX_PROCESSES_PER_TASK: usize = 512;
const MAX_PHASES_PER_TASK: usize = 1024;
const MAX_TASK_SAMPLES: usize = 2048;
const RECENT_TASK_SAMPLES: usize = 512;
const MAX_MACHINE_SAMPLES: usize = 4096;
const RECENT_MACHINE_SAMPLES: usize = 1024;
const SAVE_INTERVAL: Duration = Duration::from_secs(15);

/// A process instance identity. Creation time prevents PID reuse from joining
/// two unrelated program runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessInstance {
    pub pid: u32,
    pub create_time: i64,
}

impl ProcessInstance {
    pub fn new(pid: u32, create_time: i64) -> Option<Self> {
        (pid > 4 && create_time > 0).then_some(Self { pid, create_time })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskKind {
    #[default]
    Manual,
    Engineering,
    Ai,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskCategory {
    #[default]
    Conversation,
    Coding,
    Agent,
    Engineering,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskOrigin {
    #[default]
    Manual,
    Automatic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    #[default]
    Active,
    Ended,
    /// Argus stopped while this task was active. Its process lineage was not
    /// observed continuously across the restart, so it is not resumed silently.
    Interrupted,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskPhase {
    pub name: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrackedProcess {
    pub pid: u32,
    pub create_time: i64,
    pub name: String,
    pub path: Option<String>,
    pub root: bool,
    /// The verified parent instance when lineage was discovered. Explicitly
    /// attached roots and records loaded from older files have no parent.
    pub parent: Option<ProcessInstance>,
    pub first_seen: i64,
    pub last_seen: i64,
    /// Whether the instance was attached as an explicitly selected root.
    /// Descendant attribution is inferred from the live parent relationship.
    pub explicit: bool,
    pub cpu_ms: u64,
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_write_bytes: Option<u64>,
    pub network_received_bytes: Option<u64>,
    pub network_sent_bytes: Option<u64>,
    pub gpu_percent_seconds: f64,
    pub memory_peak_bytes: u64,
    /// This instance's share of measured package/GPU energy, estimated from
    /// its activity. These are allocations, not a process energy sensor.
    pub estimated_cpu_joules: f64,
    pub estimated_gpu_joules: f64,
    pub cpu_energy_measured: bool,
    pub gpu_energy_measured: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskEnergy {
    /// Estimated share of measured CPU package energy, in joules.
    pub estimated_cpu_joules: f64,
    /// Estimated share of measured GPU board energy, in joules.
    pub estimated_gpu_joules: f64,
    /// Whole-machine CPU package energy during the task, in joules.
    pub observed_cpu_joules: f64,
    /// Whole-machine GPU board energy during the task, in joules.
    pub observed_gpu_joules: f64,
    pub cpu_measured: bool,
    pub gpu_measured: bool,
}

/// One resource observation. The same shape describes the whole machine, a
/// task and a process. `None` means the source did not know that value for
/// this interval; it must not be charted as zero.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskResourceSample {
    pub at: i64,
    pub cpu_percent: Option<f32>,
    pub memory_bytes: Option<u64>,
    pub gpu_percent: Option<f32>,
    pub gpu_memory_bytes: Option<u64>,
    pub disk_bytes_per_second: Option<f64>,
    pub network_bytes_per_second: Option<f64>,
    pub cpu_watts: Option<f64>,
    pub gpu_watts: Option<f64>,
    /// Machine-wide sensor readings. Task and process samples leave these
    /// `None` because temperature is not attributable to one process.
    pub cpu_celsius: Option<f64>,
    pub gpu_celsius: Option<f64>,
    /// True after an invalid sampling interval. Decimation never bridges this
    /// boundary with an interpolated-looking continuous segment.
    #[serde(default)]
    pub gap_before: bool,
}

/// One tracked process instance's resource curve within a task.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskProcessSeries {
    pub pid: u32,
    pub create_time: i64,
    pub samples: Vec<TaskResourceSample>,
}

/// Resource curves for one time range. Map keys are task IDs; only tasks
/// with at least one point are present.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskSeriesView {
    pub machine: Vec<TaskResourceSample>,
    pub tasks: HashMap<u64, Vec<TaskResourceSample>>,
    pub processes: HashMap<u64, Vec<TaskProcessSeries>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "TaskRecordWire")]
pub struct TaskRecord {
    pub id: u64,
    pub title: String,
    pub kind: TaskKind,
    #[serde(default)]
    pub category: TaskCategory,
    pub status: TaskStatus,
    #[serde(default)]
    pub origin: TaskOrigin,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub phases: Vec<TaskPhase>,
    pub processes: Vec<TrackedProcess>,
    pub energy: TaskEnergy,
    /// Valid complete intervals. Older task files stored this as a numeric
    /// `samples`; new files use `sampleIntervals` and `samples` for the curve.
    pub sample_intervals: u64,
    pub gaps: u64,
    pub truncated: bool,
    pub samples: Vec<TaskResourceSample>,
    /// Process curves are persisted with the record but omitted from the
    /// overview response.
    pub process_samples: Vec<TaskProcessSeries>,
}

/// On-disk compatibility shape for [`TaskRecord`]. `samples` was once the
/// interval counter, so a number there is migrated while an array is read as
/// resource points.
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TaskRecordWire {
    id: u64,
    title: String,
    kind: TaskKind,
    category: TaskCategory,
    status: TaskStatus,
    origin: TaskOrigin,
    started_at: i64,
    ended_at: Option<i64>,
    phases: Vec<TaskPhase>,
    processes: Vec<TrackedProcess>,
    energy: TaskEnergy,
    sample_intervals: u64,
    gaps: u64,
    truncated: bool,
    samples: Option<TaskRecordSamplesWire>,
    process_samples: Vec<TaskProcessSeries>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TaskRecordSamplesWire {
    Count(u64),
    Points(Vec<TaskResourceSample>),
}

impl Default for TaskRecordWire {
    fn default() -> Self {
        let record = TaskRecord::default();
        Self {
            id: record.id,
            title: record.title,
            kind: record.kind,
            category: record.category,
            status: record.status,
            origin: record.origin,
            started_at: record.started_at,
            ended_at: record.ended_at,
            phases: record.phases,
            processes: record.processes,
            energy: record.energy,
            sample_intervals: record.sample_intervals,
            gaps: record.gaps,
            truncated: record.truncated,
            samples: None,
            process_samples: record.process_samples,
        }
    }
}

impl From<TaskRecordWire> for TaskRecord {
    fn from(wire: TaskRecordWire) -> Self {
        let mut sample_intervals = wire.sample_intervals;
        let mut samples = Vec::new();
        match wire.samples {
            Some(TaskRecordSamplesWire::Count(count)) => sample_intervals = count,
            Some(TaskRecordSamplesWire::Points(points)) => samples = points,
            None => {}
        }
        Self {
            id: wire.id,
            title: wire.title,
            kind: wire.kind,
            category: wire.category,
            status: wire.status,
            origin: wire.origin,
            started_at: wire.started_at,
            ended_at: wire.ended_at,
            phases: wire.phases,
            processes: wire.processes,
            energy: wire.energy,
            sample_intervals,
            gaps: wire.gaps,
            truncated: wire.truncated,
            samples,
            process_samples: wire.process_samples,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskResources {
    pub cpu_seconds: f64,
    pub memory_peak_bytes: u64,
    pub io_read_bytes: u64,
    pub io_write_bytes: u64,
    pub disk_read_bytes: Option<u64>,
    pub disk_write_bytes: Option<u64>,
    pub network_received_bytes: Option<u64>,
    pub network_sent_bytes: Option<u64>,
    pub gpu_percent_seconds: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskView {
    pub id: u64,
    pub title: String,
    pub kind: TaskKind,
    pub category: TaskCategory,
    pub status: TaskStatus,
    pub origin: TaskOrigin,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub duration_ms: i64,
    pub phases: Vec<TaskPhase>,
    pub processes: Vec<TrackedProcess>,
    pub resources: TaskResources,
    pub energy: TaskEnergy,
    pub samples: u64,
    pub gaps: u64,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GpuPower {
    pub id: String,
    pub name: String,
    pub watts: Option<f32>,
    pub limit_watts: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PowerStatus {
    pub cpu_package_watts: Option<f32>,
    pub cpu_cores_watts: Option<f32>,
    pub cpu_graphics_watts: Option<f32>,
    pub cpu_memory_watts: Option<f32>,
    pub gpus: Vec<GpuPower>,
    /// Negative while the battery discharges, in milliwatts.
    pub battery_rate_mw: Option<i32>,
    pub measured: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MachineEnergy {
    pub cpu_package_joules: f64,
    pub gpu_board_joules: f64,
    pub battery_discharge_joules: f64,
    #[serde(default)]
    pub cpu_measured: bool,
    #[serde(default)]
    pub gpu_measured: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationSettings {
    #[serde(default = "automatic_recording_default")]
    pub enabled: bool,
    #[serde(default)]
    pub custom_programs: Vec<String>,
}

impl Default for AutomationSettings {
    fn default() -> Self {
        Self {
            enabled: automatic_recording_default(),
            custom_programs: Vec::new(),
        }
    }
}

const fn automatic_recording_default() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationView {
    pub enabled: bool,
    pub custom_programs: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskOverview {
    pub tasks: Vec<TaskView>,
    /// First and last observed sampling time, including idle periods whose
    /// resource samples have already been decimated or pruned.
    #[serde(default)]
    pub monitor_range: Option<(i64, i64)>,
    pub active_count: usize,
    pub power: PowerStatus,
    pub machine_energy: MachineEnergy,
    pub storage_available: bool,
    pub automation: AutomationView,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TaskStore {
    version: u32,
    next_id: u64,
    tasks: Vec<TaskRecord>,
    /// First/last sampling time for the automatic range. Older stores omit
    /// this and derive an equivalent range from retained samples and tasks.
    #[serde(default)]
    monitor_range: Option<(i64, i64)>,
    machine_energy: MachineEnergy,
    #[serde(default)]
    machine_samples: Vec<TaskResourceSample>,
    #[serde(default)]
    automation: AutomationSettings,
    /// Signed integrity block. It is excluded from the bytes it signs (see
    /// `seal`): the block is computed over the store with this field blank,
    /// then filled in and written. `#[serde(default)]` keeps v1 files valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    integrity: Option<IntegrityBlock>,
}

#[derive(Clone, Copy, Debug, Default)]
struct PreviousProcess {
    cpu_ms: u64,
    at_ms: i64,
}

#[derive(Clone, Copy, Debug, Default)]
struct PreviousPower {
    at_ms: i64,
    cpu_package: Option<f32>,
    gpu_watts: f64,
    gpu_known: bool,
    battery_rate_mw: Option<i32>,
}

/// The mutable recorder is shared by the sampler and host command handlers.
/// All persistence is best effort on the sampling path; explicit commands
/// receive the write error instead of silently claiming success.
pub struct TaskTimeline {
    store: TaskStore,
    path: Option<PathBuf>,
    previous: HashMap<ProcessInstance, PreviousProcess>,
    previous_power: Option<PreviousPower>,
    last_sample_ms: Option<i64>,
    dirty: bool,
    last_periodic_save: Instant,
    gap_before_next_sample: bool,
    /// Latest values shown by the page; not persisted.
    latest_power: PowerStatus,
    /// When an automatic session's root was first found missing.
    automatic_missing_since: HashMap<u64, i64>,
}

impl Default for TaskTimeline {
    fn default() -> Self {
        Self {
            store: TaskStore {
                version: TASK_STORE_VERSION,
                next_id: 1,
                tasks: Vec::new(),
                monitor_range: None,
                machine_energy: MachineEnergy::default(),
                machine_samples: Vec::new(),
                automation: AutomationSettings::default(),
                integrity: None,
            },
            path: None,
            previous: HashMap::new(),
            previous_power: None,
            last_sample_ms: None,
            dirty: false,
            gap_before_next_sample: false,
            last_periodic_save: Instant::now(),
            latest_power: PowerStatus::default(),
            automatic_missing_since: HashMap::new(),
        }
    }
}

impl TaskTimeline {
    /// Loads the independent task file. A damaged file is preserved under a
    /// `.corrupt-<timestamp>` name rather than overwritten or discarded.
    pub fn load(path: PathBuf) -> Self {
        let mut timeline = Self {
            path: Some(path.clone()),
            ..Self::default()
        };
        match fs_read(&path) {
            Ok(bytes) => match serde_json::from_slice::<TaskStore>(&bytes) {
                // Accept both v2 (signed) and v1 (legacy, no integrity block)
                // so existing user data upgrades in place on next save.
                Ok(mut store) if store.version == TASK_STORE_VERSION || store.version == 1 => {
                    // Verify the integrity block. We must reproduce the exact
                    // bytes that were signed at save time: the store pretty-
                    // printed with the block field blank. Using the same
                    // serializer (`to_vec_pretty`) as `save_now` keeps the
                    // hash stable across the round-trip.
                    let verified = match store.integrity.clone() {
                        Some(block) => {
                            store.integrity = None;
                            match serde_json::to_vec_pretty(&store) {
                                Ok(unsigned) => integrity::verify(&block, &unsigned),
                                Err(_) => IntegrityStatus::Tampered,
                            }
                        }
                        // A v1 store upgraded in place has no block yet.
                        None => IntegrityStatus::Legacy,
                    };
                    match verified {
                        // Valid: use as-is. Legacy (v1, no block): accept, and
                        // the next save re-seals it into a signed v2 block.
                        IntegrityStatus::Valid | IntegrityStatus::Legacy => {}
                        IntegrityStatus::Tampered => {
                            // Main file failed verification. Try the backup
                            // copy before giving up.
                            let backup = backup_path_for(&path);
                            if let Ok(bbytes) = fs_read(&backup) {
                                if let Ok(mut bstore) = serde_json::from_slice::<TaskStore>(&bbytes)
                                {
                                    let ok = match bstore.integrity.clone() {
                                        Some(block) => {
                                            bstore.integrity = None;
                                            serde_json::to_vec_pretty(&bstore)
                                                .map(|u| integrity::verify(&block, &u))
                                                .unwrap_or(IntegrityStatus::Tampered)
                                        }
                                        None => IntegrityStatus::Legacy,
                                    };
                                    if ok == IntegrityStatus::Valid || ok == IntegrityStatus::Legacy
                                    {
                                        argus_core::diagnostics::warn(
                                            "task timeline",
                                            "task store failed integrity check; restored from backup",
                                        );
                                        store = bstore;
                                    } else {
                                        timeline.preserve_corrupt(
                                            &path,
                                            "integrity mismatch and backup unusable",
                                        );
                                    }
                                } else {
                                    timeline.preserve_corrupt(
                                        &path,
                                        "integrity mismatch and backup unreadable",
                                    );
                                }
                            } else {
                                timeline.preserve_corrupt(&path, "integrity mismatch");
                            }
                        }
                    }

                    store.tasks.retain(|task| {
                        task.id > 0
                            && !task.title.trim().is_empty()
                            && task.started_at > 0
                            && !is_empty_placeholder(task)
                    });
                    for task in &mut store.tasks {
                        if task.status == TaskStatus::Active {
                            let last_activity = task
                                .processes
                                .iter()
                                .map(|process| process.last_seen)
                                .chain(task.phases.iter().map(|phase| phase.started_at))
                                .max()
                                .unwrap_or(task.started_at)
                                .max(task.started_at);
                            let ended = task.ended_at.unwrap_or(last_activity);
                            task.status = TaskStatus::Interrupted;
                            task.ended_at = Some(ended);
                            if let Some(phase) = task.phases.last_mut() {
                                phase.ended_at.get_or_insert(ended);
                            }
                        }
                    }
                    store.next_id = store
                        .tasks
                        .iter()
                        .map(|task| task.id)
                        .max()
                        .unwrap_or(0)
                        .saturating_add(1)
                        .max(store.next_id);
                    timeline.store = store;
                    timeline.prune_completed(now_ms());
                }
                Ok(_) => {
                    timeline.preserve_corrupt(&path, "unsupported version");
                }
                Err(error) => {
                    timeline.preserve_corrupt(&path, &error.to_string());
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                argus_core::diagnostics::file_failure("task timeline read", &path, &error);
            }
        }
        timeline
    }

    fn preserve_corrupt(&mut self, path: &Path, reason: &str) {
        let stamp = now_ms();
        let corrupt = path.with_extension(format!("corrupt-{stamp}.json"));
        if let Err(error) = std::fs::rename(path, &corrupt) {
            argus_core::diagnostics::warn(
                "task timeline",
                format!("cannot preserve damaged task store: {reason}; rename failed: {error}"),
            );
        } else {
            argus_core::diagnostics::warn(
                "task timeline",
                format!("damaged task store preserved as {}", corrupt.display()),
            );
        }
    }

    pub fn set_path(&mut self, path: Option<PathBuf>) {
        self.path = path;
    }

    pub fn automatic_recording_enabled(&self) -> bool {
        self.store.automation.enabled
    }

    pub fn set_automatic_recording(&mut self, enabled: bool, now: i64) -> bool {
        if self.store.automation.enabled == enabled {
            return false;
        }
        self.store.automation.enabled = enabled;
        if !enabled {
            for task in self.store.tasks.iter_mut().filter(|task| {
                task.status == TaskStatus::Active && task.origin == TaskOrigin::Automatic
            }) {
                task.status = TaskStatus::Ended;
                task.ended_at = Some(now);
                if let Some(phase) = task.phases.last_mut() {
                    phase.ended_at.get_or_insert(now);
                }
            }
            self.automatic_missing_since.clear();
        }
        self.dirty = true;
        true
    }

    pub fn add_custom_program(&mut self, rule: &str) -> Result<bool, String> {
        let Some(rule) = detect::normalize_program_rule(rule) else {
            return Err("empty program rule".into());
        };
        if self.store.automation.custom_programs.len() >= 64 {
            return Err("too many program rules".into());
        }
        if self.store.automation.custom_programs.contains(&rule) {
            return Ok(false);
        }
        self.store.automation.custom_programs.push(rule);
        self.dirty = true;
        Ok(true)
    }

    pub fn remove_custom_program(&mut self, rule: &str) -> bool {
        let before = self.store.automation.custom_programs.len();
        self.store
            .automation
            .custom_programs
            .retain(|existing| existing != rule);
        let changed = before != self.store.automation.custom_programs.len();
        self.dirty |= changed;
        changed
    }

    /// Whether any task still needs consecutive samples and descendant discovery.
    pub fn active_count(&self) -> usize {
        self.store
            .tasks
            .iter()
            .filter(|task| task.status == TaskStatus::Active)
            .count()
    }

    pub fn overview(&self, now: i64) -> TaskOverview {
        let mut tasks: Vec<_> = self
            .store
            .tasks
            .iter()
            .map(|task| task_view(task, now))
            .collect();
        tasks.sort_by(|a, b| {
            let active = |status: TaskStatus| status == TaskStatus::Active;
            active(b.status)
                .cmp(&active(a.status))
                .then_with(|| b.started_at.cmp(&a.started_at))
        });
        TaskOverview {
            active_count: self
                .store
                .tasks
                .iter()
                .filter(|task| task.status == TaskStatus::Active)
                .count(),
            tasks,
            monitor_range: {
                let mut range = self.store.monitor_range;
                if let (Some(first), Some(last)) = (
                    self.store.machine_samples.first(),
                    self.store.machine_samples.last(),
                ) {
                    range = Some(match range {
                        Some((start, end)) => (start.min(first.at), end.max(last.at)),
                        None => (first.at, last.at),
                    });
                }
                range.map(|(start, end)| {
                    (start.max(now.saturating_sub(COMPLETED_RETENTION_MS)), end)
                })
            },
            power: self.current_power(),
            machine_energy: self.store.machine_energy.clone(),
            storage_available: self.path.is_some(),
            automation: AutomationView {
                enabled: self.store.automation.enabled,
                custom_programs: self.store.automation.custom_programs.clone(),
            },
        }
    }

    fn current_power(&self) -> PowerStatus {
        // The latest hardware readings are retained in `previous_power` only
        // in compressed form; full current values are updated by `observe`.
        self.latest_power.clone()
    }

    /// Returns the retained points whose `at` lies in the inclusive range.
    /// Tasks without any point in the range are omitted from both maps.
    pub fn series(&self, start_ms: i64, end_ms: i64) -> TaskSeriesView {
        fn in_range(
            samples: &[TaskResourceSample],
            start_ms: i64,
            end_ms: i64,
        ) -> Vec<TaskResourceSample> {
            samples
                .iter()
                .filter(|sample| sample.at >= start_ms && sample.at <= end_ms)
                .cloned()
                .collect()
        }

        let machine = in_range(&self.store.machine_samples, start_ms, end_ms);
        let mut tasks = HashMap::new();
        let mut processes = HashMap::new();
        for task in &self.store.tasks {
            let points = in_range(&task.samples, start_ms, end_ms);
            if !points.is_empty() {
                tasks.insert(task.id, points);
            }
            let process_points: Vec<TaskProcessSeries> = task
                .process_samples
                .iter()
                .filter_map(|process| {
                    let points = in_range(&process.samples, start_ms, end_ms);
                    (!points.is_empty()).then_some(TaskProcessSeries {
                        pid: process.pid,
                        create_time: process.create_time,
                        samples: points,
                    })
                })
                .collect();
            if !process_points.is_empty() {
                processes.insert(task.id, process_points);
            }
        }
        TaskSeriesView {
            machine,
            tasks,
            processes,
        }
    }

    pub fn start(
        &mut self,
        title: Option<String>,
        default_title: &str,
        default_phase: &str,
        kind: TaskKind,
        roots: Vec<ProcessInstance>,
        now: i64,
    ) -> u64 {
        let id = self.store.next_id;
        self.store.next_id = self.store.next_id.saturating_add(1);
        let title = title
            .map(|title| clean_title(&title))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| format!("{default_title} {id}"));
        let mut task = TaskRecord {
            id,
            title,
            kind,
            status: TaskStatus::Active,
            started_at: now,
            ..TaskRecord::default()
        };
        task.phases.push(TaskPhase {
            name: default_phase.into(),
            started_at: now,
            ended_at: None,
        });
        for root in roots.into_iter().take(32) {
            task.processes.push(TrackedProcess {
                pid: root.pid,
                create_time: root.create_time,
                name: String::new(),
                path: None,
                root: true,
                explicit: true,
                first_seen: now,
                last_seen: now,
                ..TrackedProcess::default()
            });
        }
        self.store.tasks.push(task);
        self.dirty = true;
        id
    }

    /// Attaches one verified process instance to an active task.
    pub fn attach(&mut self, task_id: u64, process: ProcessInstance, now: i64) -> bool {
        let Some(task) = self.active_task_mut(task_id) else {
            return false;
        };
        if task
            .processes
            .iter()
            .any(|p| p.pid == process.pid && p.create_time == process.create_time)
        {
            return true;
        }
        if task.processes.len() >= MAX_PROCESSES_PER_TASK {
            task.truncated = true;
            return false;
        }
        task.processes.push(TrackedProcess {
            pid: process.pid,
            create_time: process.create_time,
            root: false,
            explicit: true,
            first_seen: now,
            last_seen: now,
            ..TrackedProcess::default()
        });
        self.dirty = true;
        true
    }

    /// Opens the next phase, closing the preceding open phase at `now`.
    pub fn next_phase(
        &mut self,
        task_id: u64,
        name: Option<String>,
        default_name: &str,
        now: i64,
    ) -> bool {
        let Some(task) = self.active_task_mut(task_id) else {
            return false;
        };
        if let Some(phase) = task.phases.last_mut()
            && phase.ended_at.is_none()
        {
            phase.ended_at = Some(now);
        }
        let index = task.phases.len() + 1;
        if task.phases.len() >= MAX_PHASES_PER_TASK {
            return false;
        }
        task.phases.push(TaskPhase {
            name: name
                .map(|name| clean_title(&name))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| format!("{default_name} {index}")),
            started_at: now,
            ended_at: None,
        });
        self.dirty = true;
        true
    }

    pub fn end(&mut self, task_id: u64, now: i64) -> bool {
        let Some(task) = self
            .store
            .tasks
            .iter_mut()
            .find(|task| task.id == task_id && task.status == TaskStatus::Active)
        else {
            return false;
        };
        task.status = TaskStatus::Ended;
        task.ended_at = Some(now);
        if let Some(phase) = task.phases.last_mut()
            && phase.ended_at.is_none()
        {
            phase.ended_at = Some(now);
        }
        self.dirty = true;
        true
    }

    pub fn remove(&mut self, task_id: u64) -> bool {
        let before = self.store.tasks.len();
        self.store.tasks.retain(|task| task.id != task_id);
        let removed = before != self.store.tasks.len();
        self.dirty |= removed;
        removed
    }

    fn active_task_mut(&mut self, id: u64) -> Option<&mut TaskRecord> {
        self.store
            .tasks
            .iter_mut()
            .find(|task| task.id == id && task.status == TaskStatus::Active)
    }

    /// Applies one fresh native snapshot. The caller must invoke this after
    /// power and disk/network enrichment but before moving the snapshot to
    /// the UI thread.
    pub fn observe(&mut self, snapshot: &Snapshot) {
        let now = snapshot.timestamp;
        let retained_start = now.saturating_sub(COMPLETED_RETENTION_MS);
        let before = self.store.machine_samples.len();
        self.store
            .machine_samples
            .retain(|sample| sample.at >= retained_start);
        if self.store.machine_samples.len() != before {
            self.dirty = true;
        }
        match self.store.monitor_range {
            Some((start, end)) => {
                let next_start = start.min(now).max(retained_start);
                let next_end = end.max(now);
                if next_start != start || next_end != end {
                    self.dirty = true;
                }
                self.store.monitor_range = Some((next_start, next_end));
            }
            None => {
                self.store.monitor_range = Some((now, now));
                self.dirty = true;
            }
        }
        let interval_ms = self
            .last_sample_ms
            .map(|previous| now.saturating_sub(previous))
            .filter(|ms| *ms > 0 && *ms <= MAX_INTERVAL_MS);
        if self.last_sample_ms.is_some() && interval_ms.is_none() {
            self.gap_before_next_sample = true;
            for task in self
                .store
                .tasks
                .iter_mut()
                .filter(|task| task.status == TaskStatus::Active)
            {
                task.gaps = task.gaps.saturating_add(1);
            }
        }
        self.last_sample_ms = Some(now);
        self.prune_completed(now);
        self.update_power_status(snapshot);
        self.discover_automatic(snapshot);
        self.discover_descendants(snapshot);
        if interval_ms.is_some() {
            let mut point = machine_sample(snapshot);
            point.gap_before = self.gap_before_next_sample;
            push_bounded_sample(
                &mut self.store.machine_samples,
                point,
                MAX_MACHINE_SAMPLES,
                RECENT_MACHINE_SAMPLES,
            );
        }

        let active: Vec<usize> = self
            .store
            .tasks
            .iter()
            .enumerate()
            .filter_map(|(index, task)| (task.status == TaskStatus::Active).then_some(index))
            .collect();
        if active.is_empty() {
            self.previous.clear();
            self.previous_power = None;
            self.gap_before_next_sample = false;
            if interval_ms.is_some() {
                self.dirty = true;
                if self.last_periodic_save.elapsed() >= SAVE_INTERVAL {
                    self.persist_best_effort();
                    self.last_periodic_save = Instant::now();
                }
            }
            return;
        }

        let mut sharing: HashMap<ProcessInstance, usize> = HashMap::new();
        for index in &active {
            let task = &self.store.tasks[*index];
            let owns_interval =
                interval_ms.is_some_and(|ms| task.started_at <= now.saturating_sub(ms));
            if !owns_interval {
                continue;
            }
            for process in &task.processes {
                if interval_ms.is_some_and(|ms| process.first_seen > now.saturating_sub(ms)) {
                    continue;
                }
                let key = ProcessInstance {
                    pid: process.pid,
                    create_time: process.create_time,
                };
                *sharing.entry(key).or_insert(0) += 1;
            }
        }

        let mut deltas: HashMap<ProcessInstance, u64> = HashMap::new();
        let mut timed: HashSet<ProcessInstance> = HashSet::new();
        let mut total_cpu_delta = 0u64;
        let mut total_gpu_activity = 0.0f64;
        if let Some(ms) = interval_ms {
            let seconds = ms as f64 / 1000.0;
            let interval_started = now.saturating_sub(ms);
            for row in &snapshot.processes {
                let Some(key) = verified_key(row.pid, row.create_time.raw()) else {
                    continue;
                };
                let Some(previous) = self.previous.get(&key) else {
                    continue;
                };
                if previous.at_ms != interval_started {
                    continue;
                }
                if row.counters_pending {
                    continue;
                }
                let cpu = row.cpu_time.saturating_sub(previous.cpu_ms);
                total_cpu_delta = total_cpu_delta.saturating_add(cpu);
                if !row.stale && !row.sample_reused {
                    total_gpu_activity += f64::from(row.gpu.max(0.0)) * seconds;
                }
                deltas.insert(key, cpu);
                timed.insert(key);
            }

            let power_energy = self.integrate_machine_power(snapshot, ms);
            for index in &active {
                let task = &mut self.store.tasks[*index];
                // A task or a newly attached member does not own the part of
                // the interval before it existed. The next complete interval
                // is its first counted one.
                if task.started_at > interval_started {
                    continue;
                }
                task.sample_intervals = task.sample_intervals.saturating_add(1);
                if ms >= MAX_INTERVAL_MS {
                    task.gaps = task.gaps.saturating_add(1);
                }
                let mut task_cpu = 0u64;
                let mut task_gpu = 0.0;
                let mut cpu_known = false;
                let mut gpu_known = false;
                let mut task_memory = None;
                let mut task_gpu_memory = None;
                let mut task_disk = None;
                let mut task_network = None;
                let mut allocations: Vec<(usize, u64, f64)> = Vec::new();
                // Process points are collected while the tracked processes
                // are mutably borrowed, then appended to their curves.
                let mut process_points: Vec<(usize, u32, i64, TaskResourceSample)> = Vec::new();
                for (process_index, tracked) in task.processes.iter_mut().enumerate() {
                    let key = ProcessInstance {
                        pid: tracked.pid,
                        create_time: tracked.create_time,
                    };
                    let Some(row) = snapshot.processes.iter().find(|row| {
                        row.pid == tracked.pid && row.create_time.raw() == tracked.create_time
                    }) else {
                        // An absent instance has no current memory/GPU-memory
                        // reading and no interval point at all.
                        continue;
                    };
                    if tracked.name.is_empty() {
                        tracked.name = row.name.to_string();
                        tracked.path = row.path.as_deref().map(str::to_owned);
                    }
                    tracked.last_seen = now;
                    tracked.memory_peak_bytes = tracked.memory_peak_bytes.max(row.private_ws);
                    add_optional(&mut task_memory, Some(row.private_ws));
                    if let Some(gpu_dedicated) = row.gpu_dedicated {
                        add_optional(&mut task_gpu_memory, Some(gpu_dedicated));
                    }
                    let mut point = TaskResourceSample {
                        at: now,
                        memory_bytes: Some(row.private_ws),
                        gpu_memory_bytes: row.gpu_dedicated,
                        gap_before: self.gap_before_next_sample,
                        ..TaskResourceSample::default()
                    };
                    if tracked.first_seen > interval_started || !timed.contains(&key) {
                        process_points.push((
                            process_index,
                            tracked.pid,
                            tracked.create_time,
                            point,
                        ));
                        continue;
                    }
                    cpu_known = true;
                    let share = sharing.get(&key).copied().unwrap_or(1).max(1) as f64;
                    let cpu = deltas.get(&key).copied().unwrap_or(0);
                    let allocated_cpu = (cpu as f64 / share).round() as u64;
                    tracked.cpu_ms = tracked.cpu_ms.saturating_add(allocated_cpu);
                    task_cpu = task_cpu.saturating_add(allocated_cpu);
                    point.cpu_percent = Some((allocated_cpu as f64 / ms as f64 * 100.0) as f32);
                    let mut gpu = 0.0;
                    if !row.stale && !row.sample_reused && !row.counters_pending {
                        gpu_known = true;
                        let scale = seconds / share;
                        let io_read = (row.io_read as f64 * scale).round() as u64;
                        let io_write = (row.io_write as f64 * scale).round() as u64;
                        let disk_read = row
                            .disk_read
                            .map(|rate| (rate as f64 * scale).round() as u64);
                        let disk_write = row
                            .disk_write
                            .map(|rate| (rate as f64 * scale).round() as u64);
                        let network_known = snapshot.process_network;
                        let network_received =
                            network_known.then(|| (row.net_received as f64 * scale).round() as u64);
                        let network_sent =
                            network_known.then(|| (row.net_sent as f64 * scale).round() as u64);
                        tracked.io_read_bytes = tracked.io_read_bytes.saturating_add(io_read);
                        tracked.io_write_bytes = tracked.io_write_bytes.saturating_add(io_write);
                        add_optional(&mut tracked.disk_read_bytes, disk_read);
                        add_optional(&mut tracked.disk_write_bytes, disk_write);
                        add_optional(&mut tracked.network_received_bytes, network_received);
                        add_optional(&mut tracked.network_sent_bytes, network_sent);
                        gpu = f64::from(row.gpu.max(0.0)) * seconds / share;
                        tracked.gpu_percent_seconds += gpu;
                        task_gpu += gpu;

                        let mut process_disk = None;
                        add_optional(&mut process_disk, disk_read);
                        add_optional(&mut process_disk, disk_write);
                        point.disk_bytes_per_second =
                            process_disk.map(|bytes| bytes as f64 / seconds);
                        add_optional(&mut task_disk, disk_read);
                        add_optional(&mut task_disk, disk_write);

                        let mut process_network = None;
                        add_optional(&mut process_network, network_received);
                        add_optional(&mut process_network, network_sent);
                        point.network_bytes_per_second =
                            process_network.map(|bytes| bytes as f64 / seconds);
                        add_optional(&mut task_network, network_received);
                        add_optional(&mut task_network, network_sent);
                        point.gpu_percent = Some((gpu / seconds) as f32);
                    }
                    allocations.push((process_index, allocated_cpu, gpu));
                    process_points.push((process_index, tracked.pid, tracked.create_time, point));
                }

                let cpu_watts = (cpu_known && power_energy.cpu_measured && total_cpu_delta > 0)
                    .then_some(
                        power_energy.cpu_package_joules * task_cpu as f64
                            / total_cpu_delta as f64
                            / seconds,
                    );
                let gpu_watts =
                    (gpu_known && power_energy.gpu_measured && total_gpu_activity > 0.0).then_some(
                        power_energy.gpu_board_joules * task_gpu / total_gpu_activity / seconds,
                    );
                let sample = TaskResourceSample {
                    at: now,
                    cpu_percent: cpu_known.then_some((task_cpu as f64 / ms as f64 * 100.0) as f32),
                    memory_bytes: task_memory,
                    gpu_percent: gpu_known.then_some((task_gpu / seconds) as f32),
                    gpu_memory_bytes: task_gpu_memory,
                    disk_bytes_per_second: task_disk.map(|bytes| bytes as f64 / seconds),
                    network_bytes_per_second: task_network.map(|bytes| bytes as f64 / seconds),
                    cpu_watts,
                    gpu_watts,
                    cpu_celsius: None,
                    gpu_celsius: None,
                    gap_before: self.gap_before_next_sample,
                };
                push_bounded_sample(
                    &mut task.samples,
                    sample,
                    MAX_TASK_SAMPLES,
                    RECENT_TASK_SAMPLES,
                );

                if power_energy.cpu_measured && total_cpu_delta > 0 {
                    let joules = power_energy.cpu_package_joules;
                    task.energy.estimated_cpu_joules +=
                        joules * task_cpu as f64 / total_cpu_delta as f64;
                    for (process_index, cpu, _) in &allocations {
                        let process = &mut task.processes[*process_index];
                        process.estimated_cpu_joules +=
                            joules * *cpu as f64 / total_cpu_delta as f64;
                        process.cpu_energy_measured = true;
                    }
                }
                if power_energy.gpu_measured && total_gpu_activity > 0.0 {
                    let joules = power_energy.gpu_board_joules;
                    task.energy.estimated_gpu_joules += joules * task_gpu / total_gpu_activity;
                    for (process_index, _, gpu) in &allocations {
                        let process = &mut task.processes[*process_index];
                        process.estimated_gpu_joules += joules * *gpu / total_gpu_activity;
                        process.gpu_energy_measured = true;
                    }
                }
                for (process_index, _, _, point) in &mut process_points {
                    if point.cpu_percent.is_some()
                        && power_energy.cpu_measured
                        && total_cpu_delta > 0
                        && let Some((_, cpu, _)) = allocations
                            .iter()
                            .find(|(index, _, _)| index == process_index)
                    {
                        point.cpu_watts = Some(
                            power_energy.cpu_package_joules * *cpu as f64
                                / total_cpu_delta as f64
                                / seconds,
                        );
                    }
                    if point.gpu_percent.is_some()
                        && power_energy.gpu_measured
                        && total_gpu_activity > 0.0
                        && let Some((_, _, gpu)) = allocations
                            .iter()
                            .find(|(index, _, _)| index == process_index)
                    {
                        point.gpu_watts = Some(
                            power_energy.gpu_board_joules * *gpu / total_gpu_activity / seconds,
                        );
                    }
                }
                for (_, pid, create_time, point) in process_points {
                    let series = task
                        .process_samples
                        .iter_mut()
                        .find(|series| series.pid == pid && series.create_time == create_time);
                    if let Some(series) = series {
                        push_bounded_sample(
                            &mut series.samples,
                            point,
                            MAX_TASK_SAMPLES,
                            RECENT_TASK_SAMPLES,
                        );
                    } else {
                        let mut series = TaskProcessSeries {
                            pid,
                            create_time,
                            samples: Vec::new(),
                        };
                        push_bounded_sample(
                            &mut series.samples,
                            point,
                            MAX_TASK_SAMPLES,
                            RECENT_TASK_SAMPLES,
                        );
                        task.process_samples.push(series);
                    }
                }
                task.energy.observed_cpu_joules += power_energy.cpu_package_joules;
                task.energy.observed_gpu_joules += power_energy.gpu_board_joules;
                task.energy.cpu_measured |= power_energy.cpu_measured;
                task.energy.gpu_measured |= power_energy.gpu_measured;
            }
        }

        self.gap_before_next_sample = false;
        self.previous.clear();
        for row in &snapshot.processes {
            if let Some(key) = verified_key(row.pid, row.create_time.raw()) {
                self.previous.insert(
                    key,
                    PreviousProcess {
                        cpu_ms: row.cpu_time,
                        at_ms: snapshot.timestamp,
                    },
                );
            }
        }
        self.dirty = true;
        if self.last_periodic_save.elapsed() >= SAVE_INTERVAL {
            self.persist_best_effort();
            self.last_periodic_save = Instant::now();
        }
    }

    fn update_power_status(&mut self, snapshot: &Snapshot) {
        let power = &snapshot.hardware.power;
        let gpus = snapshot
            .hardware
            .gpus
            .iter()
            .map(|gpu| GpuPower {
                id: gpu.info.id.clone(),
                name: gpu.info.name.to_string(),
                watts: gpu.board_power,
                limit_watts: gpu.board_power_limit,
            })
            .collect::<Vec<_>>();
        let battery_rate_mw = battery_rate_mw(snapshot);
        self.latest_power = PowerStatus {
            cpu_package_watts: power.package,
            cpu_cores_watts: power.cores,
            cpu_graphics_watts: power.graphics,
            cpu_memory_watts: power.memory,
            gpus,
            battery_rate_mw,
            measured: power.package.is_some()
                || snapshot
                    .hardware
                    .gpus
                    .iter()
                    .any(|gpu| gpu.board_power.is_some()),
        };
    }

    /// Integrates measured power with the trapezoid rule. A missing reading on
    /// either side skips that domain instead of treating it as zero.
    fn integrate_machine_power(&mut self, snapshot: &Snapshot, ms: i64) -> MachineEnergy {
        let seconds = ms as f64 / 1000.0;
        let gpu_readings: Vec<f64> = snapshot
            .hardware
            .gpus
            .iter()
            .filter_map(|gpu| gpu.board_power.map(f64::from))
            .collect();
        let current = PreviousPower {
            at_ms: snapshot.timestamp,
            cpu_package: snapshot.hardware.power.package,
            gpu_watts: gpu_readings.iter().sum(),
            gpu_known: !gpu_readings.is_empty(),
            battery_rate_mw: battery_rate_mw(snapshot),
        };
        let mut added = MachineEnergy::default();
        if let Some(previous) = self.previous_power.filter(|previous| {
            previous.at_ms < current.at_ms && current.at_ms - previous.at_ms <= MAX_INTERVAL_MS
        }) {
            if let (Some(before), Some(after)) = (previous.cpu_package, current.cpu_package) {
                let joules = (f64::from(before) + f64::from(after)) * 0.5 * seconds;
                if joules.is_finite() && joules >= 0.0 {
                    added.cpu_package_joules = joules;
                    added.cpu_measured = true;
                    self.store.machine_energy.cpu_package_joules += joules;
                }
            }
            let gpu_joules = (previous.gpu_watts + current.gpu_watts) * 0.5 * seconds;
            if previous.gpu_known
                && current.gpu_known
                && gpu_joules.is_finite()
                && gpu_joules >= 0.0
            {
                added.gpu_board_joules = gpu_joules;
                added.gpu_measured = true;
                self.store.machine_energy.gpu_board_joules += gpu_joules;
            }
            if let (Some(before), Some(after)) = (previous.battery_rate_mw, current.battery_rate_mw)
            {
                // Only discharge is counted; charging and full/idle do not
                // subtract from energy already drawn by the computer.
                let before = (-before).max(0) as f64;
                let after = (-after).max(0) as f64;
                let joules = (before + after) * 0.5 * seconds;
                if joules.is_finite() {
                    added.battery_discharge_joules = joules;
                    self.store.machine_energy.battery_discharge_joules += joules;
                }
            }
        }
        self.previous_power = Some(current);
        added
    }

    fn discover_automatic(&mut self, snapshot: &Snapshot) {
        if self.store.automation.enabled {
            let rows = &snapshot.processes;
            let by_pid: HashMap<u32, &argus_core::ProcessRow> =
                rows.iter().map(|row| (row.pid, row)).collect();
            let monitored = |row: &argus_core::ProcessRow| {
                detect::built_in_ai(row)
                    || detect::custom_match(row, &self.store.automation.custom_programs)
            };
            let has_monitored_ancestor = |row: &argus_core::ProcessRow| {
                let mut current = row;
                let mut seen = HashSet::new();
                for _ in 0..32 {
                    if current.ppid == 0 || current.ppid == current.pid {
                        return false;
                    }
                    let Some(parent) = by_pid.get(&current.ppid).copied() else {
                        return false;
                    };
                    if parent.create_time.raw() > current.create_time.raw()
                        || !seen.insert((parent.pid, parent.create_time.raw()))
                    {
                        return false;
                    }
                    if monitored(parent) {
                        return true;
                    }
                    current = parent;
                }
                false
            };
            let mut candidates: Vec<(&argus_core::ProcessRow, TaskKind, TaskCategory, String)> =
                rows.iter()
                    .filter(|row| verified_key(row.pid, row.create_time.raw()).is_some())
                    .filter(|row| !has_monitored_ancestor(row))
                    .filter_map(|row| {
                        let built_in = detect::built_in_ai(row);
                        let custom =
                            detect::custom_match(row, &self.store.automation.custom_programs);
                        if !built_in && !custom {
                            return None;
                        }
                        let kind = if built_in {
                            TaskKind::Ai
                        } else {
                            TaskKind::Custom
                        };
                        let category = detect::category(row, !built_in && custom);
                        let title = row
                            .description
                            .as_deref()
                            .filter(|text| !text.trim().is_empty())
                            .unwrap_or(row.name.as_ref())
                            .to_owned();
                        Some((row, kind, category, title))
                    })
                    .collect();
            candidates.sort_by_key(|(row, _, _, _)| row.create_time.raw());
            for (row, kind, category, title) in candidates {
                let key = ProcessInstance::new(row.pid, row.create_time.raw()).expect("verified");
                let already_tracked = self.store.tasks.iter().any(|task| {
                    task.status == TaskStatus::Active
                        && task.origin == TaskOrigin::Automatic
                        && task.processes.iter().any(|process| {
                            process.pid == key.pid && process.create_time == key.create_time
                        })
                });
                if already_tracked {
                    continue;
                }
                let id = self.start(
                    Some(title),
                    "AI activity",
                    "Activity",
                    kind,
                    vec![key],
                    snapshot.timestamp,
                );
                if let Some(task) = self.store.tasks.iter_mut().find(|task| task.id == id) {
                    task.origin = TaskOrigin::Automatic;
                    task.category = category;
                    if let Some(process) = task.processes.first_mut() {
                        process.name = row.name.to_string();
                        process.path = row.path.as_deref().map(str::to_owned);
                        process.memory_peak_bytes = row.private_ws;
                    }
                }
            }
        }

        let live: HashSet<(u32, i64)> = snapshot
            .processes
            .iter()
            .map(|row| (row.pid, row.create_time.raw()))
            .collect();
        let automatic: Vec<u64> = self
            .store
            .tasks
            .iter()
            .filter(|task| {
                task.status == TaskStatus::Active && task.origin == TaskOrigin::Automatic
            })
            .map(|task| task.id)
            .collect();
        for id in automatic {
            let root = self
                .store
                .tasks
                .iter()
                .find(|task| task.id == id)
                .and_then(|task| {
                    task.processes
                        .iter()
                        .find(|process| process.root || process.explicit)
                });
            let Some(root) = root else { continue };
            let present = live.contains(&(root.pid, root.create_time));
            if present {
                self.automatic_missing_since.remove(&id);
                continue;
            }
            let missing_since = *self
                .automatic_missing_since
                .entry(id)
                .or_insert(snapshot.timestamp);
            if snapshot.timestamp.saturating_sub(missing_since) >= 15_000 {
                self.end(id, snapshot.timestamp);
                self.automatic_missing_since.remove(&id);
            }
        }
    }

    fn discover_descendants(&mut self, snapshot: &Snapshot) {
        for index in 0..self.store.tasks.len() {
            if self.store.tasks[index].status != TaskStatus::Active {
                continue;
            }
            // Deep process trees need several passes. The bound also limits
            // pathological parent loops; only a parent instance already in
            // the task and present in this snapshot can introduce a child.
            for _ in 0..32 {
                let known: HashSet<(u32, i64)> = self.store.tasks[index]
                    .processes
                    .iter()
                    .map(|p| (p.pid, p.create_time))
                    .collect();
                let mut additions = Vec::new();
                for row in &snapshot.processes {
                    let Some(key) = verified_key(row.pid, row.create_time.raw()) else {
                        continue;
                    };
                    if known.contains(&(key.pid, key.create_time)) {
                        continue;
                    }
                    let parent = snapshot.processes.iter().find_map(|parent| {
                        let parent_key = verified_key(parent.pid, parent.create_time.raw())?;
                        (parent.pid == row.ppid
                            && row.create_time.raw() >= parent.create_time.raw()
                            && known.contains(&(parent.pid, parent.create_time.raw())))
                        .then_some(parent_key)
                    });
                    if let Some(parent) = parent {
                        additions.push((row, parent));
                    }
                }
                if additions.is_empty() {
                    break;
                }
                for (row, parent) in additions {
                    let task = &mut self.store.tasks[index];
                    if task.processes.len() >= MAX_PROCESSES_PER_TASK {
                        task.truncated = true;
                        break;
                    }
                    task.processes.push(TrackedProcess {
                        pid: row.pid,
                        create_time: row.create_time.raw(),
                        name: row.name.to_string(),
                        path: row.path.as_deref().map(str::to_owned),
                        root: false,
                        parent: Some(parent),
                        explicit: false,
                        first_seen: snapshot.timestamp,
                        last_seen: snapshot.timestamp,
                        memory_peak_bytes: row.private_ws,
                        ..TrackedProcess::default()
                    });
                    self.dirty = true;
                }
            }
        }
    }

    fn prune_completed(&mut self, now: i64) {
        let cutoff = now.saturating_sub(COMPLETED_RETENTION_MS);
        self.store.tasks.retain(|task| {
            task.status == TaskStatus::Active || task.ended_at.is_none_or(|ended| ended >= cutoff)
        });
        let mut completed: Vec<usize> = self
            .store
            .tasks
            .iter()
            .enumerate()
            .filter(|(_, task)| task.status != TaskStatus::Active)
            .map(|(index, _)| index)
            .collect();
        if completed.len() <= MAX_COMPLETED_TASKS {
            return;
        }
        completed.sort_by_key(|index| self.store.tasks[*index].ended_at.unwrap_or(0));
        let excess = completed.len() - MAX_COMPLETED_TASKS;
        let remove: HashSet<usize> = completed.into_iter().take(excess).collect();
        let mut index = 0;
        self.store.tasks.retain(|_| {
            let keep = !remove.contains(&index);
            index += 1;
            keep
        });
        self.dirty = true;
    }

    pub fn persist_best_effort(&mut self) {
        if let Err(error) = self.save_now() {
            let path = self
                .path
                .as_deref()
                .unwrap_or_else(|| Path::new("tasks.json"));
            argus_core::diagnostics::file_failure("task timeline save", path, &error);
        }
    }

    /// Serializes and atomically replaces the task file, then signs it.
    ///
    /// The integrity block is computed over the store *with the block field
    /// blank*, so it never signs itself. The previous block's hash becomes
    /// the new block's `prevHash`, forming the chain. After the main file is
    /// replaced, the previous main file is copied to `<name>.bak` so a
    /// truncated write can be recovered. Explicit UI commands translate the
    /// I/O error instead of reporting success without saving.
    pub fn save_now(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        self.store.version = TASK_STORE_VERSION;

        // Chain head: the hash we are linking against. Reuse the on-disk
        // block's hash when present, else start a fresh all-zero chain.
        let prev_hash = self
            .store
            .integrity
            .as_ref()
            .map(|block| block.hash.clone())
            .unwrap_or_else(|| "0".repeat(64));

        // Serialize with the block blank to get the bytes being signed.
        let prior_block = self.store.integrity.take();
        let unsigned = serde_json::to_vec_pretty(&self.store)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        // Sign. If the key cannot be loaded, we still write the data (a
        // usage record must not be lost because DPAPI failed), but we log it.
        let key_path = key_path_for(&path);
        match integrity::signing_key(&key_path) {
            Ok(key) => {
                let block = integrity::seal(&unsigned, &prev_hash, now_ms(), &key);
                self.store.integrity = Some(block);
            }
            Err(error) => {
                argus_core::diagnostics::warn(
                    "task timeline",
                    format!("integrity key unavailable, saving unsigned: {error}"),
                );
                self.store.integrity = prior_block;
            }
        }

        let bytes = serde_json::to_vec_pretty(&self.store)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

        // Back up the *current* main file before replacing it, so the backup
        // always reflects the last known-good state (the rollback target).
        let backup = backup_path_for(&path);
        let had_main = path.exists();
        if had_main {
            let _ = std::fs::copy(&path, &backup);
        }

        let temporary = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&temporary, &bytes)?;
        std::fs::rename(&temporary, &path)?;
        self.dirty = false;
        Ok(())
    }

    pub fn shutdown(&mut self) {
        if self.dirty {
            self.persist_best_effort();
        }
    }

    #[cfg(test)]
    fn task_mut(&mut self, id: u64) -> &mut TaskRecord {
        self.store
            .tasks
            .iter_mut()
            .find(|task| task.id == id)
            .expect("task")
    }
}

/// Keeps only verified creation times. Pending or unknown identities cannot be
/// used as roots or lineage links.
fn verified_key(pid: u32, create_time: i64) -> Option<ProcessInstance> {
    (pid > 4 && create_time > 0).then_some(ProcessInstance { pid, create_time })
}

/// Total battery power is unknown unless every present battery reports it.
/// A missing battery is not a zero-watt battery.
fn battery_rate_mw(snapshot: &Snapshot) -> Option<i32> {
    if snapshot.hardware.batteries.is_empty()
        || snapshot
            .hardware
            .batteries
            .iter()
            .any(|battery| battery.rate.is_none())
    {
        return None;
    }
    snapshot
        .hardware
        .batteries
        .iter()
        .map(|battery| battery.rate.unwrap_or(0))
        .try_fold(0i32, |total, rate| total.checked_add(rate))
}

fn add_optional(total: &mut Option<u64>, value: Option<u64>) {
    if let Some(value) = value {
        *total = Some(total.unwrap_or(0).saturating_add(value));
    }
}

fn add_optional_f64(total: &mut Option<f64>, value: Option<f64>) {
    if let Some(value) = value.filter(|value| value.is_finite() && *value >= 0.0) {
        *total = Some(total.unwrap_or(0.0) + value);
    }
}

/// Appends one point and keeps the curve bounded. Once over the limit, the
/// older prefix is pairwise averaged while the newest `recent` raw points
/// are preserved verbatim.
fn push_bounded_sample(
    samples: &mut Vec<TaskResourceSample>,
    sample: TaskResourceSample,
    max_points: usize,
    recent_points: usize,
) {
    samples.push(sample);
    if samples.len() > max_points {
        decimate_samples(samples, max_points, recent_points);
    }
}

fn decimate_samples(
    samples: &mut Vec<TaskResourceSample>,
    max_points: usize,
    recent_points: usize,
) {
    if samples.len() <= max_points {
        return;
    }
    let recent = recent_points.min(samples.len());
    let old_len = samples.len() - recent;
    let mut merged = Vec::with_capacity(old_len / 2 + old_len % 2 + recent);
    let mut index = 0;
    while index + 1 < old_len {
        if samples[index + 1].gap_before {
            // Keep both sides of a real observation gap instead of averaging
            // them into a point that visually closes the break.
            merged.push(samples[index].clone());
            index += 1;
        } else {
            merged.push(merge_sample_pair(&samples[index], &samples[index + 1]));
            index += 2;
        }
    }
    // An unpaired oldest point is kept rather than dropped.
    if index < old_len {
        merged.push(samples[index].clone());
    }
    merged.extend_from_slice(&samples[old_len..]);
    if merged.len() > max_points {
        // Pathological records full of gaps cannot pair across the breaks.
        // Drop the oldest already-merged prefix first; recent raw points and
        // every gap marker that remains are preserved.
        let remove = merged.len() - max_points;
        merged.drain(..remove);
    }
    *samples = merged;
}

fn merge_optional_f32(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(a), Some(b)) if a.is_finite() && b.is_finite() => Some((a + b) * 0.5),
        _ => None,
    }
}

fn merge_optional_f64(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) if a.is_finite() && b.is_finite() => Some((a + b) * 0.5),
        _ => None,
    }
}

fn merge_optional_u64(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => {
            // Round half up without overflowing either input.
            let sum = a as u128 + b as u128;
            Some(sum.div_ceil(2) as u64)
        }
        _ => None,
    }
}

fn merge_sample_pair(a: &TaskResourceSample, b: &TaskResourceSample) -> TaskResourceSample {
    TaskResourceSample {
        at: a.at.min(b.at),
        cpu_percent: merge_optional_f32(a.cpu_percent, b.cpu_percent),
        memory_bytes: merge_optional_u64(a.memory_bytes, b.memory_bytes),
        gpu_percent: merge_optional_f32(a.gpu_percent, b.gpu_percent),
        gpu_memory_bytes: merge_optional_u64(a.gpu_memory_bytes, b.gpu_memory_bytes),
        disk_bytes_per_second: merge_optional_f64(a.disk_bytes_per_second, b.disk_bytes_per_second),
        network_bytes_per_second: merge_optional_f64(
            a.network_bytes_per_second,
            b.network_bytes_per_second,
        ),
        cpu_watts: merge_optional_f64(a.cpu_watts, b.cpu_watts),
        gpu_watts: merge_optional_f64(a.gpu_watts, b.gpu_watts),
        cpu_celsius: merge_optional_f64(a.cpu_celsius, b.cpu_celsius),
        gpu_celsius: merge_optional_f64(a.gpu_celsius, b.gpu_celsius),
        gap_before: a.gap_before,
    }
}

fn machine_sample(snapshot: &Snapshot) -> TaskResourceSample {
    let hardware = &snapshot.hardware;
    let gpu_percent = hardware
        .gpus
        .iter()
        .map(|gpu| gpu.util)
        .filter(|util| util.is_finite())
        .reduce(f32::max);
    let gpu_memory_bytes = Some(
        hardware
            .gpus
            .iter()
            .map(|gpu| gpu.dedicated_used)
            .fold(0u64, u64::saturating_add),
    );
    let mut disk_bytes_per_second = None;
    for disk in &hardware.disks {
        add_optional_f64(
            &mut disk_bytes_per_second,
            disk.read.map(|value| value as f64),
        );
        add_optional_f64(
            &mut disk_bytes_per_second,
            disk.write.map(|value| value as f64),
        );
    }
    let network_bytes_per_second = Some(hardware.nics.iter().fold(0.0f64, |total, nic| {
        total + nic.rx.saturating_add(nic.tx) as f64
    }));
    let mut gpu_watts = None;
    for watts in hardware.gpus.iter().filter_map(|gpu| gpu.board_power) {
        add_optional_f64(&mut gpu_watts, Some(f64::from(watts)));
    }
    let gpu_celsius = hardware
        .gpus
        .iter()
        .filter_map(|gpu| gpu.temperature)
        .filter(|value| value.is_finite())
        .map(f64::from)
        .reduce(f64::max);
    let cpu_celsius = hardware.cpu_sensors.as_ref().and_then(|sensors| {
        sensors
            .package_celsius
            .or(sensors.control_celsius)
            .filter(|value| value.is_finite())
            .map(f64::from)
    });
    TaskResourceSample {
        at: snapshot.timestamp,
        cpu_percent: Some(snapshot.system.cpu),
        memory_bytes: Some(snapshot.system.mem_used),
        gpu_percent,
        gpu_memory_bytes,
        disk_bytes_per_second,
        network_bytes_per_second,
        cpu_watts: hardware.power.package.map(f64::from),
        gpu_watts,
        cpu_celsius,
        gpu_celsius,
        gap_before: false,
    }
}

fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn task_view(task: &TaskRecord, now: i64) -> TaskView {
    let mut resources = TaskResources::default();
    for process in &task.processes {
        resources.cpu_seconds += process.cpu_ms as f64 / 1000.0;
        resources.memory_peak_bytes = resources.memory_peak_bytes.max(process.memory_peak_bytes);
        resources.io_read_bytes = resources
            .io_read_bytes
            .saturating_add(process.io_read_bytes);
        resources.io_write_bytes = resources
            .io_write_bytes
            .saturating_add(process.io_write_bytes);
        add_optional(&mut resources.disk_read_bytes, process.disk_read_bytes);
        add_optional(&mut resources.disk_write_bytes, process.disk_write_bytes);
        add_optional(
            &mut resources.network_received_bytes,
            process.network_received_bytes,
        );
        add_optional(
            &mut resources.network_sent_bytes,
            process.network_sent_bytes,
        );
        resources.gpu_percent_seconds += process.gpu_percent_seconds;
    }
    let end = task.ended_at.unwrap_or(now);
    TaskView {
        id: task.id,
        title: task.title.clone(),
        kind: task.kind,
        category: task.category,
        status: task.status,
        origin: task.origin,
        started_at: task.started_at,
        ended_at: task.ended_at,
        duration_ms: end.saturating_sub(task.started_at).max(0),
        phases: task.phases.clone(),
        processes: task.processes.clone(),
        resources,
        energy: task.energy.clone(),
        samples: task.sample_intervals,
        gaps: task.gaps,
        truncated: task.truncated,
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or_default()
}

#[cfg(not(test))]
fn fs_read(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
}

#[cfg(test)]
fn fs_read(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Detects an auto-created placeholder task that never captured any process.
///
/// Earlier builds could emit a burst of "任务 N" tasks at the same instant
/// (started == ended, no processes attached). They carry no usage data and
/// only clutter the timeline, so they are dropped on load. A task with a
/// real title, any process, or a non-zero duration is kept untouched — this
/// must not remove a user's manual task that happens to be empty.
fn is_empty_placeholder(task: &TaskRecord) -> bool {
    let zero_duration = match task.ended_at {
        Some(ended) => ended <= task.started_at,
        None => false,
    };
    let no_processes = task.processes.is_empty();
    let auto_title = task
        .title
        .trim()
        .strip_prefix("任务 ")
        .or_else(|| task.title.trim().strip_prefix("Task "))
        .and_then(|rest| rest.trim().parse::<u64>().ok())
        .is_some();
    zero_duration && no_processes && auto_title
}

/// Where the DPAPI-sealed ed25519 signing key lives, beside the task file.
fn key_path_for(task_path: &Path) -> PathBuf {
    task_path.with_extension("key")
}

/// The rollback snapshot of the previous good task file.
fn backup_path_for(task_path: &Path) -> PathBuf {
    task_path.with_extension("json.bak")
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::ProcessBirthMs;
    use argus_core::hardware::{CpuPower, Hardware};
    use argus_core::process::ProcessRow;

    fn row(pid: u32, ppid: u32, created: i64, cpu_time: u64) -> ProcessRow {
        ProcessRow {
            pid,
            ppid,
            create_time: ProcessBirthMs::from_raw(created),
            name: format!("p{pid}.exe").into(),
            cpu_time,
            private_ws: 1024 * pid as u64,
            ..ProcessRow::default()
        }
    }

    fn snapshot(at: i64, processes: Vec<ProcessRow>, watts: f32) -> Snapshot {
        Snapshot {
            timestamp: at,
            processes,
            process_network: true,
            hardware: Hardware {
                power: CpuPower {
                    package: Some(watts),
                    ..CpuPower::default()
                },
                ..Hardware::default()
            },
            ..Snapshot::default()
        }
    }

    #[test]
    fn accumulates_cpu_and_discovers_children_only_while_parent_instance_is_live() {
        let mut timeline = TaskTimeline::default();
        let root = ProcessInstance::new(100, 1000).unwrap();
        let id = timeline.start(
            Some("仿真".into()),
            "任务",
            "阶段",
            TaskKind::Engineering,
            vec![root],
            1000,
        );
        timeline.observe(&snapshot(
            1000,
            vec![row(100, 10, 1000, 1000), row(200, 100, 1100, 0)],
            40.0,
        ));
        let mut parent = row(100, 10, 1000, 2000);
        parent.cpu = 10.0;
        let mut child = row(200, 100, 1100, 500);
        child.net_received = 1000;
        timeline.observe(&snapshot(2000, vec![parent, child], 60.0));
        let task = timeline.task_mut(id);
        assert_eq!(task.processes.len(), 2);
        let root = task.processes.iter().find(|p| p.pid == 100).unwrap();
        assert_eq!(root.cpu_ms, 1000);
        let child = task.processes.iter().find(|p| p.pid == 200).unwrap();
        assert_eq!(child.cpu_ms, 500);
        assert_eq!(
            child.parent,
            Some(ProcessInstance {
                pid: 100,
                create_time: 1000
            })
        );
        assert_eq!(child.network_received_bytes, Some(1000));
        let mut parent = row(100, 10, 1000, 3000);
        parent.cpu = 10.0;
        let mut child = row(200, 100, 1100, 1500);
        child.net_received = 1000;
        timeline.observe(&snapshot(3000, vec![parent, child], 80.0));
        let task = timeline.task_mut(id);
        assert!(task.energy.estimated_cpu_joules > 0.0);
        assert!(task.energy.observed_cpu_joules > 0.0);

        // A different process reusing the parent PID must not adopt a child.
        timeline.end(id, 3000);
        let id2 = timeline.start(None, "任务", "阶段", TaskKind::Manual, vec![], 3000);
        timeline.attach(id2, ProcessInstance::new(100, 9000).unwrap(), 3000);
        timeline.observe(&snapshot(
            4000,
            vec![row(100, 10, 9000, 0), row(300, 100, 4100, 0)],
            50.0,
        ));
        assert_eq!(timeline.task_mut(id2).processes.len(), 1);
    }

    #[test]
    fn simultaneous_tasks_share_activity_without_double_counting_it() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let a = timeline.start(
            Some("A".into()),
            "任务",
            "阶段",
            TaskKind::Ai,
            vec![process],
            0,
        );
        let b = timeline.start(
            Some("B".into()),
            "任务",
            "阶段",
            TaskKind::Ai,
            vec![process],
            0,
        );
        timeline.observe(&snapshot(1000, vec![row(100, 10, 1000, 0)], 40.0));
        timeline.observe(&snapshot(2000, vec![row(100, 10, 1000, 1000)], 60.0));
        timeline.observe(&snapshot(3000, vec![row(100, 10, 1000, 2000)], 80.0));
        let cpu_a = timeline.task_mut(a).processes[0].cpu_ms;
        let cpu_b = timeline.task_mut(b).processes[0].cpu_ms;
        assert_eq!((cpu_a, cpu_b), (1000, 1000));
        assert!(timeline.task_mut(a).energy.estimated_cpu_joules > 0.0);
        let energy_a = timeline.task_mut(a).energy.estimated_cpu_joules;
        let energy_b = timeline.task_mut(b).energy.estimated_cpu_joules;
        assert_eq!(energy_a, energy_b);
    }

    #[test]
    fn automatic_ai_and_custom_programs_create_separate_sessions_and_switch_off() {
        let mut timeline = TaskTimeline::default();
        assert!(timeline.automatic_recording_enabled());
        let mut ai = row(100, 10, 1000, 0);
        ai.name = "Claude.exe".into();
        let mut custom = row(200, 20, 1100, 0);
        custom.name = "Contoso.Agent.exe".into();
        timeline.add_custom_program("Contoso.Agent.exe").unwrap();
        timeline.observe(&snapshot(1000, vec![ai.clone(), custom.clone()], 40.0));
        assert_eq!(timeline.active_count(), 2);
        let automatic: Vec<_> = timeline
            .store
            .tasks
            .iter()
            .filter(|task| task.origin == TaskOrigin::Automatic)
            .collect();
        assert_eq!(automatic.len(), 2);
        assert!(
            automatic
                .iter()
                .any(|task| task.category == TaskCategory::Agent)
        );
        assert!(
            automatic
                .iter()
                .any(|task| task.category == TaskCategory::Custom)
        );

        timeline.observe(&snapshot(2000, vec![ai, custom], 50.0));
        assert_eq!(timeline.active_count(), 2);
        assert!(timeline.set_automatic_recording(false, 3000));
        assert_eq!(timeline.active_count(), 0);
        assert!(
            timeline
                .store
                .tasks
                .iter()
                .all(|task| task.status == TaskStatus::Ended)
        );

        timeline.observe(&snapshot(4000, vec![row(300, 30, 4000, 0)], 50.0));
        assert_eq!(timeline.store.tasks.len(), 2);
        assert!(timeline.set_automatic_recording(true, 5000));

        let mut root = row(400, 40, 5000, 0);
        root.name = "Cursor.exe".into();
        let mut helper = row(401, 400, 5001, 0);
        helper.name = "Cursor.exe".into();
        timeline.observe(&snapshot(6000, vec![root, helper], 50.0));
        let cursor_sessions = timeline
            .store
            .tasks
            .iter()
            .filter(|task| task.title.contains("Cursor"))
            .count();
        assert_eq!(cursor_sessions, 1);
        let cursor = timeline
            .store
            .tasks
            .iter()
            .find(|task| task.title.contains("Cursor"))
            .unwrap();
        assert_eq!(cursor.processes.len(), 2);
    }

    #[test]
    fn long_gaps_and_pid_reuse_do_not_add_counters() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let id = timeline.start(None, "任务", "阶段", TaskKind::Manual, vec![process], 0);
        timeline.observe(&snapshot(1000, vec![row(100, 10, 1000, 0)], 40.0));
        timeline.observe(&snapshot(60_000, vec![row(100, 10, 1000, 9000)], 40.0));
        assert_eq!(timeline.task_mut(id).processes[0].cpu_ms, 0);
        assert_eq!(timeline.task_mut(id).gaps, 1);

        timeline.observe(&snapshot(61_000, vec![row(100, 10, 2000, 9000)], 40.0));
        assert_eq!(timeline.task_mut(id).processes[0].cpu_ms, 0);
    }

    #[test]
    fn unavailable_network_is_not_zero_and_legacy_optional_fields_read_as_unknown() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let id = timeline.start(None, "任务", "阶段", TaskKind::Ai, vec![process], 1000);
        let mut first = snapshot(1000, vec![row(100, 10, 1000, 0)], 40.0);
        first.process_network = false;
        let mut second = snapshot(2000, vec![row(100, 10, 1000, 1000)], 60.0);
        second.process_network = false;
        timeline.observe(&first);
        timeline.observe(&second);
        let task = timeline.task_mut(id);
        assert_eq!(task.processes[0].network_received_bytes, None);
        assert_eq!(task.processes[0].network_sent_bytes, None);

        let legacy: TaskRecord = serde_json::from_value(serde_json::json!({
            "id": 9,
            "title": "legacy",
            "startedAt": 1,
            "processes": [{"pid": 100, "createTime": 1000}]
        }))
        .unwrap();
        assert_eq!(legacy.processes[0].disk_read_bytes, None);
        assert!(!legacy.energy.cpu_measured);
        assert_eq!(legacy.sample_intervals, 0);
        assert!(legacy.samples.is_empty());

        let legacy_with_count: TaskRecord = serde_json::from_value(serde_json::json!({
            "id": 10,
            "title": "legacy count",
            "startedAt": 1,
            "samples": 744
        }))
        .unwrap();
        assert_eq!(legacy_with_count.sample_intervals, 744);
        assert!(legacy_with_count.samples.is_empty());

        let with_points: TaskRecord = serde_json::from_value(serde_json::json!({
            "id": 11,
            "title": "points",
            "startedAt": 1,
            "sampleIntervals": 2,
            "samples": [{"at": 1000, "cpuPercent": 12.5}, {"at": 2000}]
        }))
        .unwrap();
        assert_eq!(with_points.sample_intervals, 2);
        assert_eq!(with_points.samples.len(), 2);
        assert_eq!(with_points.samples[0].cpu_percent, Some(12.5));
        assert_eq!(with_points.samples[1].memory_bytes, None);

        let old_store: TaskStore = serde_json::from_value(serde_json::json!({
            "version": 1,
            "nextId": 10,
            "tasks": [{"id": 9, "title": "old store", "startedAt": 1, "samples": 744}]
        }))
        .unwrap();
        assert!(old_store.machine_samples.is_empty());
        assert!(old_store.tasks[0].samples.is_empty());
        assert_eq!(old_store.tasks[0].sample_intervals, 744);
    }

    #[test]
    fn task_started_between_samples_skips_the_earlier_part_of_the_interval() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let observer = timeline.start(
            Some("observer".into()),
            "任务",
            "阶段",
            TaskKind::Manual,
            vec![process],
            0,
        );
        timeline.observe(&snapshot(1000, vec![row(100, 10, 1000, 1000)], 40.0));

        let started = timeline.start(
            Some("started later".into()),
            "任务",
            "阶段",
            TaskKind::Engineering,
            vec![process],
            1500,
        );
        timeline.observe(&snapshot(2000, vec![row(100, 10, 1000, 3000)], 60.0));
        assert_eq!(timeline.task_mut(started).processes[0].cpu_ms, 0);
        assert_eq!(timeline.task_mut(started).sample_intervals, 0);
        assert!(timeline.task_mut(observer).processes[0].cpu_ms > 0);

        timeline.observe(&snapshot(3000, vec![row(100, 10, 1000, 5000)], 80.0));
        assert_eq!(timeline.task_mut(started).processes[0].cpu_ms, 1000);
        assert_eq!(timeline.task_mut(started).sample_intervals, 1);
    }

    #[test]
    fn monitor_range_tracks_idle_time_and_its_retention_cutoff() {
        let mut timeline = TaskTimeline::default();
        timeline.observe(&snapshot(10_000, Vec::new(), 10.0));
        timeline.observe(&snapshot(20_000, Vec::new(), 10.0));
        assert_eq!(
            timeline.overview(20_000).monitor_range,
            Some((10_000, 20_000))
        );

        let later = 10_000 + COMPLETED_RETENTION_MS + 60_000;
        timeline.observe(&snapshot(later, Vec::new(), 10.0));
        assert_eq!(
            timeline.overview(later).monitor_range,
            Some((later - COMPLETED_RETENTION_MS, later))
        );
    }

    #[test]
    fn observe_records_real_task_process_and_machine_samples() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let id = timeline.start(
            Some("sampled".into()),
            "任务",
            "阶段",
            TaskKind::Engineering,
            vec![process],
            1000,
        );
        timeline.observe(&snapshot(1000, vec![row(100, 10, 1000, 0)], 40.0));

        let mut second = row(100, 10, 1000, 2000);
        second.private_ws = 4096;
        second.gpu = 25.0;
        second.gpu_dedicated = Some(8192);
        second.disk_read = Some(300);
        second.disk_write = Some(100);
        second.net_received = 500;
        second.net_sent = 250;
        let mut second_snapshot = snapshot(2000, vec![second], 60.0);
        second_snapshot.system.cpu = 37.5;
        second_snapshot.system.mem_used = 16_384;
        second_snapshot.hardware.gpus = vec![argus_core::hardware::GpuStats {
            util: 42.0,
            dedicated_used: 65_536,
            board_power: Some(30.0),
            ..Default::default()
        }];
        second_snapshot.hardware.disks = vec![argus_core::hardware::DiskStats {
            read: Some(1000),
            write: Some(500),
            ..Default::default()
        }];
        second_snapshot.hardware.nics = vec![argus_core::hardware::NicStats {
            rx: 2000,
            tx: 1000,
            ..Default::default()
        }];
        timeline.observe(&second_snapshot);

        let task = timeline.task_mut(id);
        assert_eq!(task.samples.len(), 1);
        let point = &task.samples[0];
        assert_eq!(point.at, 2000);
        assert_eq!(point.cpu_percent, Some(200.0));
        assert_eq!(point.memory_bytes, Some(4096));
        assert_eq!(point.gpu_percent, Some(25.0));
        assert_eq!(point.gpu_memory_bytes, Some(8192));
        assert_eq!(point.disk_bytes_per_second, Some(400.0));
        assert_eq!(point.network_bytes_per_second, Some(750.0));
        assert!(
            point.cpu_watts.is_none(),
            "the first interval has no previous power reading"
        );
        assert!(point.gpu_watts.is_none());

        assert_eq!(task.process_samples.len(), 1);
        let process_series = &task.process_samples[0];
        assert_eq!(process_series.pid, 100);
        assert_eq!(process_series.create_time, 1000);
        assert_eq!(process_series.samples.len(), 1);
        let process_point = &process_series.samples[0];
        assert_eq!(process_point.cpu_percent, Some(200.0));
        assert_eq!(process_point.memory_bytes, Some(4096));
        assert_eq!(process_point.gpu_percent, Some(25.0));
        assert_eq!(process_point.gpu_memory_bytes, Some(8192));
        assert_eq!(process_point.disk_bytes_per_second, Some(400.0));
        assert_eq!(process_point.network_bytes_per_second, Some(750.0));

        // Power integration needs a reading on both sides of an interval.
        let mut third = row(100, 10, 1000, 3000);
        third.gpu = 25.0;
        let mut third_snapshot = snapshot(3000, vec![third], 80.0);
        third_snapshot.hardware.gpus = vec![argus_core::hardware::GpuStats {
            board_power: Some(40.0),
            ..Default::default()
        }];
        timeline.observe(&third_snapshot);
        let task = timeline.task_mut(id);
        let cpu_watts = task.samples[1].cpu_watts.expect("allocated CPU energy");
        assert!((cpu_watts - 70.0).abs() < 1e-6);
        let gpu_watts = task.samples[1].gpu_watts.expect("allocated GPU energy");
        assert!((gpu_watts - 35.0).abs() < 1e-6);
        let process_point = &task.process_samples[0].samples[1];
        assert!((process_point.cpu_watts.unwrap() - 70.0).abs() < 1e-6);
        assert!((process_point.gpu_watts.unwrap() - 35.0).abs() < 1e-6);

        let machine = &timeline.store.machine_samples;
        assert_eq!(machine.len(), 2);
        assert_eq!(machine[0].at, 2000);
        assert_eq!(machine[0].cpu_percent, Some(37.5));
        assert_eq!(machine[0].memory_bytes, Some(16_384));
        assert_eq!(machine[0].gpu_percent, Some(42.0));
        assert_eq!(machine[0].gpu_memory_bytes, Some(65_536));
        assert_eq!(machine[0].disk_bytes_per_second, Some(1500.0));
        assert_eq!(machine[0].network_bytes_per_second, Some(3000.0));
        assert_eq!(machine[0].cpu_watts, Some(60.0));
        assert_eq!(machine[0].gpu_watts, Some(30.0));
    }

    #[test]
    fn task_series_filters_inclusively_and_omits_empty_tasks() {
        let mut timeline = TaskTimeline::default();
        let process = ProcessInstance::new(100, 1000).unwrap();
        let id = timeline.start(None, "任务", "阶段", TaskKind::Manual, vec![process], 0);
        timeline.observe(&snapshot(1000, vec![row(100, 10, 1000, 0)], 40.0));
        timeline.observe(&snapshot(2000, vec![row(100, 10, 1000, 1000)], 60.0));
        // This task does not own the interval ending at 3000, so no point is
        // generated for it yet and it stays out of both maps.
        let other = timeline.start(None, "新任务", "阶段", TaskKind::Manual, vec![], 2500);
        timeline.observe(&snapshot(3000, vec![row(100, 10, 1000, 2000)], 80.0));

        let all = timeline.series(i64::MIN, i64::MAX);
        assert_eq!(all.machine.len(), 2);
        assert_eq!(all.tasks[&id].len(), 2);
        assert!(!all.tasks.contains_key(&other));
        assert_eq!(all.processes[&id][0].samples.len(), 2);

        let window = timeline.series(2000, 2000);
        assert_eq!(window.machine.len(), 1);
        assert_eq!(window.machine[0].at, 2000);
        assert_eq!(window.tasks[&id].len(), 1);
        assert_eq!(window.tasks[&id][0].at, 2000);
        assert_eq!(window.processes[&id][0].samples.len(), 1);
        assert_eq!(window.processes[&id][0].samples[0].at, 2000);
        assert!(timeline.series(1500, 1999).tasks.is_empty());
    }

    #[test]
    fn decimation_keeps_recent_points_and_unknown_fields_unknown() {
        let sample = |at: i64, cpu: Option<f32>, memory: Option<u64>| TaskResourceSample {
            at,
            cpu_percent: cpu,
            memory_bytes: memory,
            ..TaskResourceSample::default()
        };
        let mut samples: Vec<_> = (0..10)
            .map(|index| {
                let index = index as i64;
                sample(index * 1000, Some(index as f32), Some(index as u64 * 10))
            })
            .collect();
        samples[0].cpu_percent = None;
        samples[1].cpu_percent = Some(1.0);
        // Both memory values are known and average with rounding.
        decimate_samples(&mut samples, 8, 4);
        assert_eq!(samples.len(), 7);
        assert_eq!(samples[0].at, 0);
        assert_eq!(samples[0].cpu_percent, None);
        assert_eq!(samples[0].memory_bytes, Some(5));
        // The four newest points were not merged.
        let recent: Vec<i64> = samples[samples.len() - 4..]
            .iter()
            .map(|point| point.at)
            .collect();
        assert_eq!(recent, vec![6000, 7000, 8000, 9000]);

        let mut odd = vec![
            sample(0, Some(0.0), Some(1)),
            sample(1000, Some(10.0), None),
            sample(2000, Some(20.0), Some(3)),
            sample(3000, Some(30.0), Some(4)),
        ];
        decimate_samples(&mut odd, 3, 1);
        assert_eq!(odd.len(), 3);
        assert_eq!(odd[0].at, 0);
        assert_eq!(odd[0].memory_bytes, None);
        assert_eq!(odd[1].at, 2000, "an unpaired oldest point is retained");
        assert_eq!(odd[1].memory_bytes, Some(3));
        assert_eq!(odd[2].at, 3000);

        let mut all_old: Vec<_> = (0..8).map(|index| sample(index, None, None)).collect();
        decimate_samples(&mut all_old, 4, 0);
        assert_eq!(all_old.len(), 4, "the old prefix is halved");

        let mut interrupted: Vec<_> = (0..6)
            .map(|index| sample(index * 1000, Some(10.), Some(100)))
            .collect();
        interrupted[3].gap_before = true;
        decimate_samples(&mut interrupted, 4, 1);
        assert!(
            interrupted.windows(2).any(|pair| pair[1].gap_before),
            "the point after a real observation gap keeps its marker"
        );
        let gap_index = interrupted
            .iter()
            .position(|point| point.gap_before)
            .unwrap();
        assert!(gap_index > 0);
    }

    #[test]
    fn resource_curves_survive_save_and_load_with_store_version_one() {
        let dir = std::env::temp_dir().join(format!(
            "argus-task-curves-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        let base = now_ms();
        let mut timeline = TaskTimeline::load(path.clone());
        let identity = ProcessInstance::new(100, base).unwrap();
        let id = timeline.start(
            Some("曲线".into()),
            "任务",
            "阶段",
            TaskKind::Manual,
            vec![identity],
            base,
        );
        timeline.observe(&snapshot(base, vec![row(100, 10, base, 0)], 40.0));
        timeline.observe(&snapshot(base + 1000, vec![row(100, 10, base, 1000)], 60.0));
        timeline.save_now().unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        // Saves always write the signed v2 layout now.
        assert_eq!(raw["version"], 2);
        // A fresh save carries a signed integrity block.
        assert!(raw["integrity"]["hash"].as_str().unwrap().len() == 64);
        assert!(!raw["integrity"]["signature"].as_str().unwrap().is_empty());
        assert!(raw["machineSamples"].as_array().unwrap().len() == 1);
        let task_json = &raw["tasks"][0];
        assert_eq!(task_json["sampleIntervals"], 1);
        assert!(task_json["samples"].is_array());
        assert!(task_json["processSamples"].is_array());
        drop(timeline);

        let loaded = TaskTimeline::load(path.clone());
        let task = loaded
            .store
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap();
        assert_eq!(task.sample_intervals, 1);
        assert_eq!(task.samples.len(), 1);
        assert_eq!(task.process_samples[0].samples.len(), 1);
        assert_eq!(loaded.store.machine_samples.len(), 1);
        let series = loaded.series(base, base + 1000);
        assert_eq!(series.tasks[&id].len(), 1);
        assert_eq!(series.processes[&id][0].pid, 100);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn legacy_v1_store_loads_then_upgrades_to_signed_v2() {
        let dir = std::env::temp_dir().join(format!(
            "argus-task-legacy-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        // A hand-written v1 file with no integrity block, like the ones
        // existing users already have on disk. Timestamps are recent so the
        // load-time prune (completed tasks older than 30 days are dropped)
        // does not remove the fixture task.
        let now = now_ms();
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "version": 1,
                "nextId": 5,
                "tasks": [{
                    "id": 3,
                    "title": "old",
                    "kind": "manual",
                    "status": "ended",
                    "startedAt": now - 60_000,
                    "endedAt": now - 30_000
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        // v1 must be accepted, not treated as corrupt.
        let mut timeline = TaskTimeline::load(path.clone());
        assert_eq!(timeline.store.tasks.len(), 1);
        assert_eq!(timeline.store.tasks[0].title, "old");
        assert!(timeline.store.integrity.is_none());

        // Next save seals it into a signed v2 block.
        timeline.save_now().unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["version"], 2);
        assert_eq!(raw["integrity"]["hash"].as_str().unwrap().len(), 64);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tampered_v2_store_falls_back_to_backup() {
        let dir = std::env::temp_dir().join(format!(
            "argus-task-tamper-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        let base = now_ms();
        let mut timeline = TaskTimeline::load(path.clone());
        let identity = ProcessInstance::new(200, base).unwrap();
        let id = timeline.start(
            Some("保护".into()),
            "任务",
            "阶段",
            TaskKind::Manual,
            vec![identity],
            base,
        );
        timeline.observe(&snapshot(base, vec![row(200, 10, base, 0)], 40.0));
        timeline.save_now().unwrap();
        // A second save snapshots the good main file into the .bak copy, so
        // we have a rollback target before tampering.
        timeline.save_now().unwrap();

        // Corrupt a task title in the main file. Its integrity block now
        // no longer matches the (modified) content.
        let mut raw: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        raw["tasks"][0]["title"] = serde_json::json!("被篡改的标题");
        std::fs::write(&path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();

        // Load must detect the mismatch and recover from the backup copy,
        // which still holds the original (pre-tamper) title.
        let loaded = TaskTimeline::load(path.clone());
        let recovered = loaded
            .store
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap();
        assert_ne!(recovered.title, "被篡改的标题");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_placeholder_tasks_are_dropped_on_load() {
        let dir = std::env::temp_dir().join(format!(
            "argus-task-placeholder-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        let now = now_ms();
        // Two placeholder tasks ("任务 5"/"任务 6", zero duration, no
        // processes) plus one real task that must survive.
        std::fs::write(
            &path,
            serde_json::to_vec_pretty(&serde_json::json!({
                "version": 2,
                "nextId": 3,
                "tasks": [
                    {"id": 1, "title": "任务 5", "kind": "ai", "status": "interrupted",
                     "startedAt": now, "endedAt": now},
                    {"id": 2, "title": "任务 6", "kind": "ai", "status": "interrupted",
                     "startedAt": now, "endedAt": now},
                    {"id": 3, "title": "真实工作", "kind": "manual", "status": "ended",
                     "startedAt": now - 10_000, "endedAt": now}
                ]
            }))
            .unwrap(),
        )
        .unwrap();

        let loaded = TaskTimeline::load(path.clone());
        let titles: Vec<&str> = loaded
            .store
            .tasks
            .iter()
            .map(|t| t.title.as_str())
            .collect();
        assert_eq!(titles, vec!["真实工作"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn restart_marks_active_tasks_interrupted_and_preserves_history() {
        let dir = std::env::temp_dir().join(format!(
            "argus-task-test-{}-{}",
            std::process::id(),
            now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tasks.json");
        let mut timeline = TaskTimeline::load(path.clone());
        let started = now_ms();
        let id = timeline.start(
            Some("任务".into()),
            "任务",
            "阶段",
            TaskKind::Ai,
            vec![],
            started,
        );
        timeline.task_mut(id).processes.push(TrackedProcess {
            pid: 100,
            create_time: started,
            first_seen: started,
            last_seen: started + 60_000,
            ..TrackedProcess::default()
        });
        timeline.save_now().unwrap();
        drop(timeline);
        let loaded = TaskTimeline::load(path);
        let task = loaded
            .store
            .tasks
            .iter()
            .find(|task| task.id == id)
            .unwrap();
        assert_eq!(task.status, TaskStatus::Interrupted);
        assert_eq!(task.ended_at, Some(started + 60_000));
        assert_eq!(task.phases[0].ended_at, Some(started + 60_000));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
