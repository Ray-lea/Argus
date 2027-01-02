//! Per-disk background workers isolated from the sampling thread.
//!
//! Each discovered storage interface (or legacy `PhysicalDriveN` symlink) runs
//! its handle opens, `IOCTL_DISK_GET_DRIVE_GEOMETRY_EX`, `IOCTL_DISK_PERFORMANCE`,
//! optional volume fallback, and temperature queries on its own thread. A hung
//! USB or failing SATA drive therefore blocks only its own worker while healthy
//! disks and the sampler continue at full cadence.

use std::sync::mpsc::{self, Sender, SyncSender, TrySendError};
use std::time::{Duration, Instant};

use super::access::{DeviceHandle, PhaseWatch};
use super::discovery;
use super::volumes;
use super::{
    Backoff, Disk, DiskInfo, DiskStats, ERROR_SEM_TIMEOUT, SLOW_STALL_THRESHOLD, describe,
    performance,
};

/// Maximum time a delayed disk keeps its previous readings before rates and
/// temperature are cleared so neither the UI nor history show frozen numbers.
pub(super) const STALE_AFTER: Duration = Duration::from_secs(10);
/// Retry interval for fast non-timeout init/geometry failures (e.g. empty card
/// readers or transient `ERROR_NOT_READY`).
const FAST_RETRY_AFTER: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DiskTarget {
    /// Discovered from SetupDi `GUID_DEVINTERFACE_DISK` without device I/O.
    Interface {
        key: String,
        path: String,
        controller: Option<String>,
    },
    /// Legacy `PhysicalDrive{index}` symlink with no matching SetupDi interface.
    Legacy { index: u32, dos_target: String },
}

impl DiskTarget {
    pub(super) fn slot_key(&self) -> String {
        match self {
            Self::Interface { key, .. } => key.clone(),
            Self::Legacy { index, .. } => format!("legacy:{index}"),
        }
    }

    pub(super) fn known_index(&self) -> Option<u32> {
        match self {
            Self::Interface { .. } => None,
            Self::Legacy { index, .. } => Some(*index),
        }
    }

    pub(super) fn thread_label(&self) -> String {
        match self {
            Self::Interface { controller, .. } => match controller.as_deref() {
                Some(name) if !name.is_empty() => {
                    let short: String = super::controller::label(Some(name))
                        .chars()
                        .take(12)
                        .collect();
                    format!("argus-disk-{short}")
                }
                _ => "argus-disk".into(),
            },
            Self::Legacy { index, .. } => format!("argus-disk-{index}"),
        }
    }
}

pub(super) struct InitSuccess {
    pub(super) index: u32,
    pub(super) info: Box<DiskInfo>,
    pub(super) geometry_error: Option<u32>,
    pub(super) phase: Option<PhaseWatch>,
    pub(super) controller: Option<String>,
    pub(super) temperature_supported: bool,
}

pub(super) enum InitOutcome {
    Ready(Box<InitSuccess>),
    Failed {
        index: Option<u32>,
        stage: &'static str,
        code: u32,
    },
}

pub(super) struct InitReply {
    pub(super) outcome: InitOutcome,
    pub(super) elapsed: Duration,
    pub(super) finished_at: Instant,
}

pub(super) enum DescribeOutcome {
    Updated {
        info: Box<DiskInfo>,
        geometry_error: Option<u32>,
        temperature_supported: bool,
    },
    Failed {
        code: u32,
    },
}

pub(super) struct DescribeReply {
    pub(super) outcome: DescribeOutcome,
    pub(super) elapsed: Duration,
    pub(super) finished_at: Instant,
}

#[derive(Default)]
pub(super) struct SampleOutput {
    pub(super) capacity: Option<Result<u64, u32>>,
    pub(super) active: Option<f32>,
    pub(super) read: Option<u64>,
    pub(super) write: Option<u64>,
    pub(super) response_ms: Option<f32>,
    pub(super) temperature: Option<f32>,
    pub(super) temperature_warning: Option<f32>,
    pub(super) performance_volumes: Option<Vec<String>>,
    /// Error code from the counter read (if any), used for stall backoff.
    pub(super) error: Option<u32>,
}

impl SampleOutput {
    pub(super) fn apply(&mut self, rates: super::Rates) {
        self.active = rates.active;
        self.read = Some(rates.read);
        self.write = Some(rates.write);
        self.response_ms = Some(if rates.transfers == 0 {
            0.
        } else {
            (rates.io_time / rates.transfers as f64 / 10_000.) as f32
        });
    }

    pub(super) fn into_stats(self, info: std::sync::Arc<DiskInfo>) -> DiskStats {
        DiskStats {
            info,
            active: self.active,
            read: self.read,
            write: self.write,
            response_ms: self.response_ms,
            temperature: self.temperature,
            temperature_warning: self.temperature_warning,
            performance_volumes: self.performance_volumes,
        }
    }
}

pub(super) struct SampleReply {
    pub(super) output: SampleOutput,
    pub(super) elapsed: Duration,
    pub(super) observed: Instant,
}

pub(super) enum WorkerCommand {
    Sample {
        fallback_volumes: Option<Vec<String>>,
        arm_temperature: bool,
        priming: bool,
    },
    RefreshDescribe,
}

pub(super) enum WorkerMessage {
    Init(InitReply),
    Describe(DescribeReply),
    PrimingTemperature,
    Sample(SampleReply),
}

pub(super) trait DiskWorkerOps: Send + 'static {
    fn init(&mut self) -> InitOutcome;
    fn refresh_describe(&mut self) -> DescribeOutcome;
    fn sample(
        &mut self,
        fallback_volumes: Option<&[String]>,
        arm_temperature: bool,
        before_temperature: Option<&dyn Fn()>,
    ) -> SampleOutput;
    fn reset_baseline(&mut self);
}

pub(super) struct NativeDiskOps {
    target: DiskTarget,
    disk: Option<Disk>,
    capacity: Capacity,
}

/// Sleeping disks keep sampling counters instead of retrying missing media.
#[derive(Default)]
pub(super) struct Capacity {
    deferred: Option<Instant>,
}

impl Capacity {
    pub(super) fn query(
        &mut self,
        awake: Option<bool>,
        read: impl FnOnce() -> Result<u64, u32>,
    ) -> Option<Result<u64, u32>> {
        // Keep the initial query on devices without power reporting. Once
        // observed asleep, wait for a positive wake indication.
        if !awake.unwrap_or(self.deferred.is_none()) {
            self.deferred = Some(Instant::now());
            return None;
        }
        self.deferred = None;
        Some(read())
    }

    pub(super) fn due(&self) -> bool {
        self.deferred
            .is_some_and(|at| at.elapsed() >= super::TEMPERATURE_EVERY)
    }
}

impl NativeDiskOps {
    pub(super) fn new(target: DiskTarget) -> Self {
        Self {
            target,
            disk: None,
            capacity: Capacity::default(),
        }
    }
}

impl DiskWorkerOps for NativeDiskOps {
    fn init(&mut self) -> InitOutcome {
        match &self.target {
            DiskTarget::Interface {
                path, controller, ..
            } => {
                let interface = match DeviceHandle::open(path) {
                    Ok(handle) => handle,
                    Err(code) => {
                        return InitOutcome::Failed {
                            index: None,
                            stage: "disk.interface.open",
                            code,
                        };
                    }
                };
                let index = match interface.read(|raw, _| discovery::device_number(raw)) {
                    Ok(index) => index,
                    Err(code) => {
                        return InitOutcome::Failed {
                            index: None,
                            stage: "disk.interface.number",
                            code,
                        };
                    }
                };
                let handle =
                    DeviceHandle::open(&format!(r"\\.\PhysicalDrive{index}")).unwrap_or(interface);
                let (mut info, geometry_error) = match handle
                    .read(|raw, _| Ok(describe(raw, index, Vec::new(), &mut self.capacity)))
                {
                    Ok(result) => result,
                    Err(code) => (super::unknown_disk(index, Vec::new()), Some(code)),
                };
                if !path.is_empty() {
                    info.history_id = path.clone();
                    super::model::complete(&mut info, path);
                }
                info.driver = super::controller::shown(controller.as_deref());
                let phase = Some(handle.phase_watch());
                let disk = Disk::new(Some(handle), info.clone(), controller.clone());
                let temperature_supported = disk.temperature_supported;
                self.disk = Some(disk);
                InitOutcome::Ready(Box::new(InitSuccess {
                    index,
                    info: Box::new(info),
                    geometry_error,
                    phase,
                    controller: controller.clone(),
                    temperature_supported,
                }))
            }
            DiskTarget::Legacy { index, .. } => {
                let index = *index;
                let handle = match DeviceHandle::open(&format!(r"\\.\PhysicalDrive{index}")) {
                    Ok(handle) => handle,
                    Err(code) => {
                        return InitOutcome::Failed {
                            index: Some(index),
                            stage: "disk.open",
                            code,
                        };
                    }
                };
                let (info, geometry_error) = match handle
                    .read(|raw, _| Ok(describe(raw, index, Vec::new(), &mut self.capacity)))
                {
                    Ok(result) => result,
                    Err(code) => (super::unknown_disk(index, Vec::new()), Some(code)),
                };
                let phase = Some(handle.phase_watch());
                let disk = Disk::new(Some(handle), info.clone(), None);
                let temperature_supported = disk.temperature_supported;
                self.disk = Some(disk);
                InitOutcome::Ready(Box::new(InitSuccess {
                    index,
                    info: Box::new(info),
                    geometry_error,
                    phase,
                    controller: None,
                    temperature_supported,
                }))
            }
        }
    }

    fn refresh_describe(&mut self) -> DescribeOutcome {
        let Some(disk) = self.disk.as_mut() else {
            return DescribeOutcome::Failed { code: 0 };
        };
        let index = disk.info.index;
        let Some(handle) = disk.handle.as_ref() else {
            return DescribeOutcome::Failed { code: 0 };
        };
        let (mut info, geometry_error) =
            match handle.read(|raw, _| Ok(describe(raw, index, Vec::new(), &mut self.capacity))) {
                Ok(result) => result,
                Err(code) => return DescribeOutcome::Failed { code },
            };
        if !disk.info.history_id.is_empty() {
            info.history_id = disk.info.history_id.clone();
        }
        if let DiskTarget::Interface { path, .. } = &self.target {
            super::model::complete(&mut info, path);
        }
        info.driver = super::controller::shown(disk.controller.as_deref());
        disk.info = std::sync::Arc::new(info.clone());
        disk.arm_temperature();
        let temperature_supported = disk.temperature_supported;
        if !temperature_supported {
            disk.temperature_at = None;
            disk.temperature_transfers = None;
        }
        DescribeOutcome::Updated {
            info: Box::new(info),
            geometry_error,
            temperature_supported,
        }
    }

    fn sample(
        &mut self,
        fallback_volumes: Option<&[String]>,
        arm_temperature: bool,
        before_temperature: Option<&dyn Fn()>,
    ) -> SampleOutput {
        let Some(disk) = self.disk.as_mut() else {
            return SampleOutput::default();
        };
        if arm_temperature {
            disk.arm_temperature();
        }
        let mut output = disk.sample_one(
            performance,
            volumes::read,
            fallback_volumes,
            before_temperature,
        );
        if self.capacity.due()
            && let Some(handle) = &disk.handle
            && let Ok(result) = handle.read(|raw, _| {
                Ok(self
                    .capacity
                    .query(super::ops::power_state(raw), || super::ops::geometry(raw)))
            })
        {
            output.capacity = result;
            if let Some(Ok(size)) = result {
                std::sync::Arc::make_mut(&mut disk.info).size = size;
            }
        }
        output
    }

    fn reset_baseline(&mut self) {
        if let Some(disk) = self.disk.as_mut() {
            disk.prev = None;
            disk.fallback.clear();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SlotPhase {
    InitInFlight,
    InitDelayed,
    /// Init failed; eligible for retry once backoff / retry timer expires.
    InitFailed,
    Idle,
    InFlight,
    Delayed,
    Stopped,
}

/// Host-side handle to one per-disk background worker.
pub(super) struct DiskSlot {
    pub(super) id: u64,
    pub(super) key: String,
    pub(super) target: DiskTarget,
    requests: SyncSender<WorkerCommand>,
    pub(super) state: SlotPhase,
    pub(super) index: Option<u32>,
    pub(super) info: Option<std::sync::Arc<DiskInfo>>,
    pub(super) geometry_error: Option<u32>,
    pub(super) controller: Option<String>,
    pub(super) temperature_supported: bool,
    pub(super) logged: bool,
    pub(super) phase: Option<PhaseWatch>,
    pub(super) backoff: Backoff,
    pub(super) next_retry: Option<Instant>,
    pub(super) last_stats: Option<DiskStats>,
    pub(super) last_observed: Option<Instant>,
    pub(super) last_armed_at: Instant,
    pub(super) delay_logged: bool,
    pub(super) needs_describe: bool,
    pub(super) pnp_seen_while_delayed: bool,
}

impl DiskSlot {
    pub(super) fn spawn<E: Send + 'static>(
        id: u64,
        target: DiskTarget,
        mut ops: Box<dyn DiskWorkerOps>,
        sink: Sender<E>,
        wrap: fn(u64, WorkerMessage) -> E,
    ) -> std::io::Result<Self> {
        let (requests, rx) = mpsc::sync_channel::<WorkerCommand>(1);
        let thread_name = target.thread_label();
        let key = target.slot_key();
        let initial_index = target.known_index();
        std::thread::Builder::new()
            .name(thread_name)
            .spawn(move || {
                let init_started = Instant::now();
                let outcome = ops.init();
                let initialized = matches!(outcome, InitOutcome::Ready(_));
                let finished_at = Instant::now();
                let elapsed = finished_at.saturating_duration_since(init_started);
                if sink
                    .send(wrap(
                        id,
                        WorkerMessage::Init(InitReply {
                            outcome,
                            elapsed,
                            finished_at,
                        }),
                    ))
                    .is_err()
                {
                    return;
                }
                let mut has_disk = initialized;
                while let Ok(command) = rx.recv() {
                    match command {
                        WorkerCommand::RefreshDescribe => {
                            let started = Instant::now();
                            if !has_disk {
                                let outcome = ops.init();
                                has_disk = matches!(outcome, InitOutcome::Ready(_));
                                let finished_at = Instant::now();
                                let elapsed = finished_at.saturating_duration_since(started);
                                if sink
                                    .send(wrap(
                                        id,
                                        WorkerMessage::Init(InitReply {
                                            outcome,
                                            elapsed,
                                            finished_at,
                                        }),
                                    ))
                                    .is_err()
                                {
                                    break;
                                }
                            } else {
                                let outcome = ops.refresh_describe();
                                let finished_at = Instant::now();
                                let elapsed = finished_at.saturating_duration_since(started);
                                if sink
                                    .send(wrap(
                                        id,
                                        WorkerMessage::Describe(DescribeReply {
                                            outcome,
                                            elapsed,
                                            finished_at,
                                        }),
                                    ))
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        }
                        WorkerCommand::Sample {
                            fallback_volumes,
                            arm_temperature,
                            priming,
                        } => {
                            let started = Instant::now();
                            let ready = || {
                                let _ = sink.send(wrap(id, WorkerMessage::PrimingTemperature));
                            };
                            let mut output = crate::standby::read(|| {
                                ops.sample(
                                    fallback_volumes.as_deref(),
                                    arm_temperature,
                                    priming.then_some(&ready as &dyn Fn()),
                                )
                            })
                            .unwrap_or_default();
                            let observed = Instant::now();
                            let elapsed = observed.saturating_duration_since(started);
                            // A stalled read must never compute rates across a long
                            // outage or keep stale counter baselines.
                            if elapsed >= STALE_AFTER || output.error == Some(ERROR_SEM_TIMEOUT) {
                                ops.reset_baseline();
                                output.active = None;
                                output.read = None;
                                output.write = None;
                                output.response_ms = None;
                                output.temperature = None;
                                output.temperature_warning = None;
                                output.performance_volumes = None;
                            }
                            if sink
                                .send(wrap(
                                    id,
                                    WorkerMessage::Sample(SampleReply {
                                        output,
                                        elapsed,
                                        observed,
                                    }),
                                ))
                                .is_err()
                            {
                                break;
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            id,
            key,
            target,
            requests,
            state: SlotPhase::InitInFlight,
            index: initial_index,
            info: None,
            geometry_error: None,
            controller: None,
            temperature_supported: false,
            logged: false,
            phase: None,
            backoff: Backoff::default(),
            next_retry: None,
            last_stats: None,
            last_observed: None,
            last_armed_at: Instant::now(),
            delay_logged: false,
            needs_describe: false,
            pnp_seen_while_delayed: false,
        })
    }

    pub(super) fn suspended(&self) -> bool {
        self.phase.as_ref().is_some_and(PhaseWatch::suspended)
    }

    pub(super) fn removed(&self) -> bool {
        self.phase.as_ref().is_some_and(PhaseWatch::removed)
    }

    pub(super) fn unresolved(&self) -> bool {
        self.index.is_none()
            && matches!(
                self.state,
                SlotPhase::InitInFlight | SlotPhase::InitDelayed | SlotPhase::InitFailed
            )
    }

    pub(super) fn reset_cooldown(&mut self) {
        self.backoff.reset();
        self.next_retry = None;
    }

    pub(super) fn dispatch(&mut self, command: WorkerCommand) -> bool {
        match self.requests.try_send(command) {
            Ok(()) => {
                self.state = match self.state {
                    SlotPhase::InitFailed => SlotPhase::InitInFlight,
                    _ => SlotPhase::InFlight,
                };
                self.delay_logged = false;
                true
            }
            Err(TrySendError::Full(_)) => {
                self.state = SlotPhase::Delayed;
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.state = SlotPhase::Stopped;
                false
            }
        }
    }

    pub(super) fn apply_init(&mut self, reply: InitReply) {
        self.delay_logged = false;
        match reply.outcome {
            InitOutcome::Ready(mut ready) => {
                ready.info.instance = self.id;
                self.needs_describe = ready.info.size == 0 && ready.geometry_error.is_some();
                self.index = Some(ready.index);
                self.info = Some(std::sync::Arc::new(*ready.info));
                self.geometry_error = ready.geometry_error;
                self.phase = ready.phase;
                self.controller = ready.controller;
                self.temperature_supported = ready.temperature_supported;
                self.state = SlotPhase::Idle;
                let cooldown =
                    self.backoff
                        .observe(reply.finished_at, reply.elapsed, ready.geometry_error);
                if let Some(backoff) = cooldown {
                    self.next_retry = None;
                    log_stall(
                        Some(ready.index),
                        "init",
                        reply.elapsed,
                        backoff,
                        ready.geometry_error,
                    );
                } else {
                    if reply.elapsed >= SLOW_STALL_THRESHOLD {
                        log_slow(Some(ready.index), "init", reply.elapsed);
                    }
                    self.next_retry = ready
                        .geometry_error
                        .map(|_| reply.finished_at + FAST_RETRY_AFTER);
                }
            }
            InitOutcome::Failed { index, stage, code } => {
                if let Some(idx) = index {
                    self.index = Some(idx);
                }
                self.state = SlotPhase::InitFailed;
                let cooldown = self
                    .backoff
                    .observe(reply.finished_at, reply.elapsed, Some(code));
                if let Some(backoff) = cooldown {
                    self.next_retry = None;
                    log_stall(self.index, stage, reply.elapsed, backoff, Some(code));
                } else {
                    self.next_retry = Some(reply.finished_at + FAST_RETRY_AFTER);
                    if !matches!(code, 2 | 3 | 21 | 1112) {
                        if let Some(idx) = self.index {
                            super::failure(stage, idx, code);
                        } else {
                            crate::diagnostics::warn(stage, crate::diagnostics::code(code));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn apply_describe(&mut self, reply: DescribeReply) {
        self.delay_logged = false;
        self.state = SlotPhase::Idle;
        let error = match reply.outcome {
            DescribeOutcome::Updated {
                mut info,
                geometry_error,
                temperature_supported,
            } => {
                info.instance = self.id;
                if let Some(existing) = self.info.as_deref() {
                    info.volumes = existing.volumes.clone();
                    info.folders = existing.folders.clone();
                }
                self.needs_describe = info.size == 0 && geometry_error.is_some();
                if super::no_media(&info, geometry_error) {
                    self.last_stats = None;
                    self.last_observed = None;
                }
                self.info = Some(std::sync::Arc::new(*info));
                self.geometry_error = geometry_error;
                self.temperature_supported = temperature_supported;
                geometry_error
            }
            DescribeOutcome::Failed { code } => {
                // Keep existing metadata and geometry_error intact so transient
                // failures (e.g. QueryRemove) do not clear incomplete retries or
                // expose empty removable readers as 0 B drives.
                self.needs_describe = true;
                (code != 0).then_some(code)
            }
        };
        let cooldown = self
            .backoff
            .observe(reply.finished_at, reply.elapsed, error);
        if let Some(backoff) = cooldown {
            self.next_retry = None;
            log_stall(self.index, "describe", reply.elapsed, backoff, error);
        } else {
            if reply.elapsed >= SLOW_STALL_THRESHOLD {
                log_slow(self.index, "describe", reply.elapsed);
            }
            self.next_retry = if self.needs_describe {
                Some(reply.finished_at + FAST_RETRY_AFTER)
            } else {
                None
            };
        }
    }

    pub(super) fn apply_sample(&mut self, reply: SampleReply) {
        self.delay_logged = false;
        self.state = SlotPhase::Idle;
        if let Some(result) = reply.output.capacity {
            match result {
                Ok(size) => {
                    if let Some(info) = &mut self.info {
                        std::sync::Arc::make_mut(info).size = size;
                    }
                }
                Err(code) => {
                    self.geometry_error = Some(code);
                    self.needs_describe = true;
                    self.next_retry = Some(reply.observed + FAST_RETRY_AFTER);
                }
            }
        }
        let error = reply
            .output
            .error
            .or_else(|| reply.output.capacity.and_then(Result::err));
        let cooldown = self.backoff.observe(reply.observed, reply.elapsed, error);
        if let Some(backoff) = cooldown {
            log_stall(self.index, "sample", reply.elapsed, backoff, error);
        } else if reply.elapsed >= SLOW_STALL_THRESHOLD {
            log_slow(self.index, "sample", reply.elapsed);
        }
        // Removable media ejection keeps the PnP disk interface present; trigger
        // RefreshDescribe so `no_media` hides the empty reader without polling
        // fixed disks.
        if matches!(reply.output.error, Some(21 | 1112))
            && self.info.as_deref().is_some_and(|i| i.removable)
        {
            self.needs_describe = true;
            self.next_retry = Some(reply.observed);
            self.last_stats = None;
            self.last_observed = None;
            return;
        }
        if let Some(info) = self.info.clone() {
            let timed_out =
                reply.elapsed >= STALE_AFTER || reply.output.error == Some(ERROR_SEM_TIMEOUT);
            let stats = reply.output.into_stats(info);
            let has_rates = stats.read.is_some() || stats.write.is_some() || stats.active.is_some();
            if has_rates || !timed_out {
                self.last_stats = Some(stats);
                self.last_observed = Some(reply.observed);
            } else {
                self.last_stats = None;
                self.last_observed = None;
            }
        }
    }

    /// Updates `info.volumes` and `info.folders` in place when the
    /// asynchronous volume maps change.
    pub(super) fn sync_volumes(&mut self, volumes: &[String], folders: &[String]) {
        let Some(current) = self.info.as_deref() else {
            return;
        };
        if current.volumes.as_slice() != volumes || current.folders.as_slice() != folders {
            let mut updated = current.clone();
            updated.volumes = volumes.to_vec();
            updated.folders = folders.to_vec();
            let updated = std::sync::Arc::new(updated);
            self.info = Some(updated.clone());
            if let Some(stats) = self.last_stats.as_mut() {
                stats.info = updated;
            }
        }
    }

    /// Updates pool membership on both `info` and any cached `last_stats`
    /// snapshot when the pool map changes, so snapshots never publish a
    /// stale pool id for a slot. A virtual disk (`spaces`) keeps the pool id
    /// from its own device descriptor.
    pub(super) fn sync_pool(&mut self, pool: Option<&str>) {
        let Some(current) = self.info.as_deref() else {
            return;
        };
        if current.bus == "spaces" {
            return;
        }
        let pool = pool.filter(|id| !id.is_empty());
        let is_member = pool.is_some();
        let pool_id = pool.unwrap_or("");
        let updated = if current.storage_pool == is_member && current.pool_id == pool_id {
            std::sync::Arc::clone(self.info.as_ref().unwrap())
        } else {
            let mut updated = current.clone();
            updated.storage_pool = is_member;
            updated.pool_id = pool_id.to_owned();
            let updated = std::sync::Arc::new(updated);
            self.info = Some(updated.clone());
            updated
        };
        // Keep the cached sample snapshot in step with the authoritative
        // metadata even when `info` already matched: a delayed describe reply
        // resets `info` to default pool fields while `last_stats` still holds
        // the old membership, so a cleared map leaves the two out of sync.
        if let Some(stats) = self.last_stats.as_mut()
            && !std::sync::Arc::ptr_eq(&stats.info, &updated)
        {
            stats.info = updated;
        }
    }

    /// Snapshot entry for this disk at `now`, clearing stale live rates while
    /// keeping the disk visible if its worker is stalled or in cooldown.
    pub(super) fn snapshot(&self, now: Instant) -> Option<DiskStats> {
        let info = self.info.as_ref()?;
        if super::no_media(info, self.geometry_error) {
            return None;
        }
        if self.suspended() || self.backoff.active(now) {
            return Some(empty_stats(info.clone()));
        }
        let fresh = self
            .last_observed
            .is_some_and(|at| now.saturating_duration_since(at) <= STALE_AFTER);
        if fresh && let Some(stats) = &self.last_stats {
            return Some(stats.clone());
        }
        Some(empty_stats(info.clone()))
    }
}

pub(super) fn empty_stats(info: std::sync::Arc<DiskInfo>) -> DiskStats {
    DiskStats {
        info,
        active: None,
        read: None,
        write: None,
        response_ms: None,
        temperature: None,
        temperature_warning: None,
        performance_volumes: None,
    }
}

fn log_slow(index: Option<u32>, stage: &'static str, elapsed: Duration) {
    let disk = index.map_or_else(|| "unknown".into(), |i| i.to_string());
    crate::diagnostics::warn_with_detail(
        "disk.slow",
        format!("disk={disk}; stage={stage}"),
        format!("; elapsed_ms={}", elapsed.as_millis()),
    );
}

fn log_stall(
    index: Option<u32>,
    stage: &'static str,
    elapsed: Duration,
    backoff: Duration,
    error: Option<u32>,
) {
    let disk = index.map_or_else(|| "unknown".into(), |i| i.to_string());
    let facts = match error {
        Some(code) => format!(
            "disk={disk}; stage={stage}; backoff_s={}; {}",
            backoff.as_secs(),
            crate::diagnostics::code(code),
        ),
        None => format!(
            "disk={disk}; stage={stage}; backoff_s={}",
            backoff.as_secs()
        ),
    };
    crate::diagnostics::warn_with_detail(
        "disk.stall",
        facts,
        format!("; elapsed_ms={}", elapsed.as_millis()),
    );
}
