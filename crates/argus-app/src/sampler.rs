//! The sampling thread: produces snapshots on a fixed cadence and streams them
//! to renderer subscribers through a local channel.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(any(windows, test))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;
#[cfg(any(windows, test))]
use std::time::Instant;

use crate::channel::Channel;
use crate::tasks_timeline::TaskTimeline;
#[cfg(windows)]
use argus_core::Collector;
use argus_core::Snapshot;
use argus_core::history;
#[cfg(any(windows, test))]
use argus_core::history::HistoryRecorder;
#[cfg(windows)]
use argus_core::power::PowerTracker;
use argus_core::watch::{WatchAction, WatchError, WatchRecorder, WatchView};
#[cfg(windows)]
use argus_service::{DiskClient, NetworkClient, RuleRunner, SensorClient};

/// Shortest window over which CPU percentages are still meaningful.
#[cfg(any(windows, test))]
const MIN_SAMPLE_GAP: Duration = Duration::from_millis(250);
/// Cadence while the window is minimized or in the tray until the settings
/// say otherwise: history and the process rules keep going, and the first
/// frame after showing is fresh, at a fraction of the cost.
pub const BACKGROUND_INTERVAL: Duration = Duration::from_secs(5);
/// Cadence while the view is paused, for history and the rules.
#[cfg(any(windows, test))]
const PAUSED_INTERVAL: Duration = Duration::from_secs(5);
pub const DEFAULT_INTERVAL: Duration = Duration::from_millis(1000);

/// What the window is doing, as far as the cadence goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Shown,
    Minimized,
    /// Hidden in the tray, or not shown yet (started with --hidden).
    Hidden,
}

type Probe = Box<dyn Fn() -> WindowState + Send>;

/// Last completed sample, including ticks that were not sent to a paused UI.
#[cfg(windows)]
#[derive(Clone, Copy, Default)]
pub struct Activity {
    pub samples: u64,
    pub interval_ms: u64,
    pub state: Option<WindowState>,
    pub paused: bool,
    pub threads: Option<u32>,
    pub at: Option<Instant>,
}

#[cfg(windows)]
mod away;
#[cfg(windows)]
pub use away::{begin_away, end_away};

#[cfg(windows)]
struct Published {
    last: Option<Activity>,
    away: Option<away::Period>,
}

#[cfg(windows)]
static ACTIVITY: std::sync::Mutex<Published> = std::sync::Mutex::new(Published {
    last: None,
    away: None,
});

#[cfg(windows)]
static SAMPLES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(windows)]
pub fn activity() -> Activity {
    Activity {
        samples: SAMPLES.load(std::sync::atomic::Ordering::Relaxed),
        ..ACTIVITY
            .try_lock()
            .ok()
            .and_then(|info| info.last)
            .unwrap_or_default()
    }
}

/// Publish an action's refresh once a native process query that started after
/// it is accepted. Cached rows and late pre-action replies
/// must not consume it, even when their enclosing snapshot is newly built.
#[cfg(any(windows, test))]
fn publish_refresh(pending: &mut Option<Instant>, observed: Option<Instant>) -> bool {
    let Some(requested) = *pending else {
        return false;
    };
    let ready = observed.is_some_and(|started| started >= requested);
    if ready {
        *pending = None;
    }
    ready
}

/// Send the first snapshot before starting ETW. Once the initial decision
/// has been made, even paused history ticks may retry a missing source.
#[cfg(any(windows, test))]
fn publish_sample(
    subscriber: &mut Option<Channel<Snapshot>>,
    snapshot: Snapshot,
    send: bool,
    poll_network: impl FnOnce(bool),
) {
    use argus_core::collector::LocalNetworkState;
    let Some(ch) = subscriber else { return };
    let local = snapshot.local_network;
    if send && ch.send(snapshot).is_err() {
        *subscriber = None;
        return;
    }
    // Column visibility includes both provisional and service data. Neither
    // determines when the local reader should start or restart.
    match local {
        LocalNetworkState::Starting if send => poll_network(true),
        LocalNetworkState::Stopped
        | LocalNetworkState::Other(_)
        | LocalNetworkState::SystemLoggersFull
        | LocalNetworkState::SessionsFull
        | LocalNetworkState::ProviderLimit => poll_network(false),
        _ => {}
    }
}

/// Task state is shared with host command handlers. The sampler takes the
/// mutex once per accepted sample; commands hold it only for the short state
/// mutation and atomic file write, never during collection.
pub type TaskTimelineHandle = Arc<std::sync::Mutex<TaskTimeline>>;

/// Immediate operations that must be acknowledged before the UI reports them.
pub enum TaskControl {
    /// Create or replace the shared recorder after startup.
    Install(TaskTimelineHandle),
    /// Ask the sampler to persist after a completed mutation.
    Save,
}

pub enum Control {
    Shutdown(Sender<()>),
    Subscribe(Channel<Snapshot>),
    SetInterval(Duration),
    /// How often to sample while minimized and while in the tray.
    SetBackgroundIntervals {
        minimized: Duration,
        tray: Duration,
    },
    SetKernelSensors(bool),
    /// Which process rows carry the counters only optional columns and the
    /// details pane show. With `fill`, rows that join are sampled at once
    /// rather than after an interval.
    SetExtraCounters {
        rows: argus_core::ExtraCounters,
        fill: bool,
    },
    SetPaused(bool),
    /// Power transitions also stop history, rules and the independent sensor clock.
    Standby(bool),
    /// Take a sample now (e.g. right after ending a process, or on show).
    Refresh,
    /// Tells what the window is currently doing.
    SetWindowProbe(Probe),
    /// Starts recording history into this folder, or stops with None.
    SetHistoryDir(Option<PathBuf>),
    /// Replaces the task-timeline recorder state. Commands use the same lock
    /// through `TaskControl` so a task is never mutated concurrently.
    Tasks(TaskControl),
    SetHistoryOptions(PathBuf, history::HistoryOptions),
    /// Close both writers and acknowledge after maintenance has quiesced.
    PauseHistory(Sender<()>),
    ResumeWatch {
        dir: PathBuf,
        keep_observation: bool,
    },
    Watch(
        PathBuf,
        WatchAction,
        Sender<Result<Option<WatchView>, WatchError>>,
    ),
}

#[cfg(any(windows, test))]
fn maintenance_due(previous: Option<(i64, Instant)>, day: i64, now: Instant) -> bool {
    previous.is_none_or(|(old, time)| {
        old != day || now.saturating_duration_since(time) >= Duration::from_secs(3600)
    })
}
#[cfg(any(windows, test))]
enum MaintenanceJob {
    Run(PathBuf, history::HistoryOptions, i64, i64, u64),
    Barrier(Sender<()>),
}
#[cfg(any(windows, test))]
struct Maintenance {
    tx: Sender<MaintenanceJob>,
    dir: Option<PathBuf>,
    last: Option<(i64, Instant)>,
    generation: Arc<std::sync::atomic::AtomicU64>,
}
#[cfg(any(windows, test))]
impl Maintenance {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let generation = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let current = generation.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("argus-history-maintenance".into())
            .spawn(move || {
                #[cfg(windows)]
                {
                    use windows::Win32::System::Threading::{
                        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                    };
                    if let Err(e) = unsafe {
                        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL)
                    } {
                        argus_core::diagnostics::warn(
                            "history worker priority",
                            format!("HRESULT={:#x}", e.code().0),
                        );
                    }
                }
                while let Ok(job) = rx.recv() {
                    match job {
                        MaintenanceJob::Run(path, options, today, active, version) => {
                            let cancelled =
                                || current.load(std::sync::atomic::Ordering::Acquire) != version;
                            if !cancelled()
                                && let Err(e) =
                                    history::maintain_at(&path, options, today, active, cancelled)
                            {
                                argus_core::diagnostics::file_failure(
                                    "history maintenance",
                                    &path,
                                    &e,
                                );
                            }
                        }
                        MaintenanceJob::Barrier(reply) => {
                            let _ = reply.send(());
                        }
                    }
                }
            })
        {
            argus_core::diagnostics::warn("history worker", argus_core::diagnostics::io(&e));
        }
        Self {
            tx,
            generation,
            dir: None,
            last: None,
        }
    }
    fn tick(
        &mut self,
        options: history::HistoryOptions,
        ts: i64,
        now: Instant,
        recorder: Option<&HistoryRecorder>,
    ) {
        let today = ts.div_euclid(86_400_000);
        let Some(dir) = &self.dir else { return };
        if !maintenance_due(self.last, today, now) {
            return;
        }
        self.last = Some((today, now));
        let active = recorder
            .and_then(HistoryRecorder::active_day)
            .unwrap_or(i64::MIN);
        let generation = self
            .generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel)
            .wrapping_add(1);
        let _ = self.tx.send(MaintenanceJob::Run(
            dir.clone(),
            options,
            today,
            active,
            generation,
        ));
    }
    fn barrier(&self, reply: Sender<()>) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        if self
            .tx
            .send(MaintenanceJob::Barrier(reply.clone()))
            .is_err()
        {
            let _ = reply.send(());
        }
    }
}
#[cfg(any(windows, test))]
type SuspendedWatch = Box<dyn FnOnce(PathBuf) -> Result<WatchRecorder, WatchError> + Send>;

/// Tracks the sampler's process-observation writer and active history directory
/// so superseded or paused directory commands can never reopen an old folder.
#[cfg(any(windows, test))]
#[derive(Default)]
pub(crate) struct WatchSlot {
    watch: Option<WatchRecorder>,
    suspended: Option<SuspendedWatch>,
    active_dir: Option<PathBuf>,
    paused: bool,
}

#[cfg(any(windows, test))]
impl WatchSlot {
    pub(crate) fn set_active_dir(&mut self, dir: PathBuf) {
        self.active_dir = Some(dir);
    }

    pub(crate) fn pause(&mut self) {
        self.paused = true;
        self.suspended = self
            .watch
            .take()
            .map(|rec| Box::new(rec.suspend()) as SuspendedWatch);
    }

    pub(crate) fn resume(&mut self, dir: PathBuf, keep_observation: bool) {
        self.paused = false;
        self.active_dir = Some(dir.clone());
        if let Some(resume) = self.suspended.take().filter(|_| keep_observation) {
            self.watch = resume(dir)
                .inspect_err(|_| {
                    argus_core::diagnostics::warn(
                        "history observation resume",
                        "storage unavailable",
                    )
                })
                .ok();
        }
    }

    pub(crate) fn action(
        &mut self,
        dir: PathBuf,
        action: WatchAction,
    ) -> Result<Option<WatchView>, WatchError> {
        if self.paused
            || self
                .active_dir
                .as_ref()
                .is_some_and(|active| active != &dir)
        {
            return Err(WatchError::Storage);
        }
        if let Some(recorder) = &mut self.watch {
            recorder.action(action)
        } else if matches!(action, WatchAction::Delete) {
            self.active_dir.get_or_insert(dir.clone());
            WatchRecorder::delete_saved(&dir).map(|()| None)
        } else {
            WatchRecorder::open(dir.clone()).and_then(|mut recorder| {
                let result = recorder.action(action);
                self.active_dir.get_or_insert(dir);
                self.watch = Some(recorder);
                result
            })
        }
    }

    #[cfg(windows)]
    fn record_at_interval(
        &mut self,
        snapshot: &Snapshot,
        cadence: Duration,
    ) -> Result<(), WatchError> {
        if let Some(recorder) = &mut self.watch {
            recorder.record_at_interval(snapshot, cadence)?;
        }
        Ok(())
    }
}

pub struct Sampler {
    tx: Sender<Control>,
}

/// When the sampling thread samples: the next timed tick, and the last sample.
#[cfg(any(windows, test))]
struct Schedule {
    next_tick: Instant,
    last_sample: Instant,
    /// The cadence when the last sample was taken.
    last_period: Duration,
    /// No snapshot has been taken since the collector established its baselines.
    first_sample: bool,
}

#[cfg(any(windows, test))]
impl Schedule {
    fn new(now: Instant, period: Duration) -> Self {
        Self {
            next_tick: now + MIN_SAMPLE_GAP,
            last_sample: now,
            last_period: period,
            first_sample: true,
        }
    }

    fn wait(&self, now: Instant) -> Duration {
        self.next_tick.saturating_duration_since(now)
    }

    /// Start a new grid after wake. Keep the minimum gap on a quick off/on.
    fn resume(&mut self, now: Instant) {
        self.next_tick = now.max(self.last_sample + MIN_SAMPLE_GAP);
    }

    /// A changed cadence counts from the last sample.
    fn restart(&mut self, period: Duration) {
        // Startup controls may choose a long foreground or tray interval.
        // Keep the first snapshot due once the rate counters have a baseline.
        let wait = if self.first_sample {
            MIN_SAMPLE_GAP
        } else {
            period
        };
        self.next_tick = self.last_sample + wait;
    }

    /// A timed tick. The next one stays on the grid of `period`, the cadence
    /// of what the window is doing now (a full period from now after falling
    /// behind); skipping ticks of the shown cadence instead made a 5 s
    /// background cadence 6 s, or 10 s at a 5 s interval.
    fn tick(&mut self, now: Instant, period: Duration) {
        self.next_tick += period;
        if self.next_tick < now {
            self.next_tick = now + period;
        }
    }

    /// Whether a sample on demand is taken now: not this soon after the last
    /// one. That one stays on screen then, but a tick still on a slower
    /// background grid comes in to `period` all the same, so a window back
    /// right after a background tick does not wait out a background cadence.
    fn demand(&mut self, now: Instant, period: Duration) -> bool {
        if now.saturating_duration_since(self.last_sample) >= MIN_SAMPLE_GAP {
            return true;
        }
        self.next_tick = self.next_tick.min(self.last_sample + period);
        false
    }

    /// A sample on demand came too soon and is owed: the next one comes once
    /// the minimum gap is over, not a (paused, say) cadence later.
    fn owe(&mut self) {
        self.next_tick = self.next_tick.min(self.last_sample + MIN_SAMPLE_GAP);
    }

    /// Records a sample taken now at the cadence `period`. Returns how old the
    /// results the service clients requested at the last sample may be by
    /// now: up to that sample's cadence, which on coming back is the slower
    /// background one. Judged by the shown cadence alone, the first frame
    /// back dropped them (no network column, no disk readings).
    fn taken(&mut self, now: Instant, forced: bool, period: Duration) -> Duration {
        let stale_after = period.max(self.last_period);
        if self.first_sample {
            self.next_tick = now + period;
            self.first_sample = false;
        }
        self.last_sample = now;
        self.last_period = period;
        if forced {
            // A sample on demand (the window coming back, say) pulls in a tick
            // still on the slower background grid.
            self.next_tick = self.next_tick.min(now + period);
        }
        stale_after
    }
}

/// How often to sample: the chosen interval while shown, the background ones
/// while minimized or in the tray, and no faster than every 5 s while paused.
#[cfg(any(windows, test))]
fn cadence(
    state: WindowState,
    paused: bool,
    interval: Duration,
    minimized: Duration,
    tray: Duration,
) -> Duration {
    match state {
        WindowState::Hidden => tray,
        WindowState::Minimized => minimized,
        WindowState::Shown if paused => interval.max(PAUSED_INTERVAL),
        WindowState::Shown => interval,
    }
}

impl Sampler {
    /// Fixtures supply snapshots in the frontend and need no native collectors
    /// or privileged-service clients. Controls on this handle are discarded.
    pub fn inactive() -> Self {
        let (tx, _rx) = mpsc::channel();
        Self { tx }
    }

    #[cfg(test)]
    pub(crate) fn from_sender(tx: Sender<Control>) -> Self {
        Self { tx }
    }

    /// Starts the sampling thread. The collector is built there, so its setup
    /// (PDH queries, adapter enumeration, a priming sample) overlaps the
    /// native window startup instead of delaying it.
    /// Every sample also queues process rules and goes into the history.
    #[cfg(windows)]
    pub fn spawn(
        make_collector: impl FnOnce() -> Collector + Send + 'static,
        rules: Arc<RuleRunner>,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Control>();
        std::thread::Builder::new()
            .name("argus-sampler".into())
            .spawn(move || {
                argus_core::privilege::lower_current_thread_priority();
                let mut collector = make_collector();
                let mut network = NetworkClient::spawn();
                let mut disk = DiskClient::spawn();
                let mut sensors = SensorClient::spawn();
                let mut power = PowerTracker::default();
                let mut kernel_sensors = false;
                let mut extra_counters = argus_core::ExtraCounters::Off;
                let mut subscriber: Option<Channel<Snapshot>> = None;
                let mut window: Option<Probe> = None;
                let mut history: Option<HistoryRecorder> = None;
                let mut tasks: Option<TaskTimelineHandle> = None;
                let mut watch = WatchSlot::default();
                let mut maintenance = Maintenance::start();
                let mut history_options = history::HistoryOptions::default();
                let mut interval = DEFAULT_INTERVAL;
                let mut minimized = BACKGROUND_INTERVAL;
                let mut tray = BACKGROUND_INTERVAL;
                let mut paused = false;
                let mut standby = false;
                let mut schedule = Schedule::new(Instant::now(), interval);
                let mut last_cache_sweep = Instant::now();
                // Both immediately sampled and deferred actions need an
                // accepted post-action process query before their refresh ends.
                let mut owed = None;

                loop {
                    // Stay responsive to shutdown and storage barriers without
                    // waking for expired ticks while the display is off.
                    let received = if standby {
                        rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    } else {
                        rx.recv_timeout(schedule.wait(Instant::now()))
                    };
                    let state = window.as_ref().map_or(WindowState::Shown, |probe| probe());
                    let forced = match received {
                        Ok(Control::SetKernelSensors(enabled)) => {
                            kernel_sensors = enabled;
                            if !enabled {
                                sensors.disable();
                            }
                            true
                        }
                        Ok(Control::SetExtraCounters { rows, fill }) => {
                            let added = fill && rows.adds_to(&extra_counters);
                            collector.set_extra_counters(rows.clone());
                            extra_counters = rows;
                            if !added {
                                continue;
                            }
                            true
                        }
                        Ok(Control::Subscribe(ch)) => {
                            subscriber = Some(ch);
                            true
                        }
                        Ok(Control::SetInterval(d)) => {
                            interval = d;
                            schedule.restart(cadence(state, paused, interval, minimized, tray));
                            continue;
                        }
                        Ok(Control::SetBackgroundIntervals {
                            minimized: m,
                            tray: t,
                        }) => {
                            (minimized, tray) = (m, t);
                            schedule.restart(cadence(state, paused, interval, minimized, tray));
                            continue;
                        }
                        Ok(Control::SetPaused(p)) => {
                            paused = p;
                            schedule.restart(cadence(state, paused, interval, minimized, tray));
                            continue;
                        }
                        Ok(Control::Standby(sleeping)) => {
                            standby = sleeping;
                            if sleeping {
                                sensors.disable();
                            } else {
                                schedule.resume(Instant::now());
                            }
                            log::info!(
                                "sampler: standby={sleeping} samples={}",
                                SAMPLES.load(std::sync::atomic::Ordering::Relaxed)
                            );
                            continue;
                        }
                        Ok(Control::Shutdown(reply)) => {
                            drop(history);
                            drop(watch);
                            let _ = reply.send(());
                            return;
                        }
                        Ok(Control::Refresh) => true,
                        Ok(Control::SetWindowProbe(probe)) => {
                            window = Some(probe);
                            continue;
                        }
                        Ok(Control::SetHistoryOptions(dir, options)) => {
                            history_options = options;
                            if let Some(rec) = &mut history {
                                rec.configure(options.recording);
                            }
                            watch.set_active_dir(dir.clone());
                            maintenance.dir = Some(dir);
                            maintenance.last = None;
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as i64;
                            maintenance.tick(options, ts, Instant::now(), history.as_ref());
                            continue;
                        }
                        Ok(Control::Tasks(TaskControl::Install(handle))) => {
                            tasks = Some(handle);
                            continue;
                        }
                        Ok(Control::Tasks(TaskControl::Save)) => {
                            if let Some(tasks) = &tasks
                                && let Ok(mut timeline) = tasks.lock()
                            {
                                timeline.persist_best_effort();
                            }
                            continue;
                        }
                        Ok(Control::PauseHistory(reply)) => {
                            drop(history.take());
                            watch.pause();
                            maintenance.dir = None;
                            maintenance.barrier(reply);
                            continue;
                        }
                        Ok(Control::ResumeWatch {
                            dir,
                            keep_observation,
                        }) => {
                            watch.resume(dir, keep_observation);
                            continue;
                        }
                        Ok(Control::SetHistoryDir(dir)) => {
                            if let Some(active) = &dir {
                                watch.set_active_dir(active.clone());
                            }
                            if history.as_ref().map(HistoryRecorder::directory) != dir.as_deref() {
                                if let Some(mut recorder) = history.take() {
                                    recorder.stop(dir.is_none());
                                }
                                history = dir.map(|p| {
                                    let mut rec = HistoryRecorder::start(p);
                                    rec.configure(history_options.recording);
                                    rec
                                });
                            }
                            continue;
                        }
                        Ok(Control::Watch(dir, action, reply)) => {
                            let _ = reply.send(watch.action(dir, action));
                            continue;
                        }
                        Err(RecvTimeoutError::Timeout) => false,
                        Err(RecvTimeoutError::Disconnected) => return,
                    };

                    // The cadence of what the window is doing now.
                    let period = cadence(state, paused, interval, minimized, tray);
                    let now = Instant::now();
                    if !forced {
                        schedule.tick(now, period);
                    }
                    let task_recording = tasks.as_ref().is_some_and(|tasks| {
                        tasks.lock().is_ok_and(|timeline| {
                            timeline.active_count() > 0 || timeline.automatic_recording_enabled()
                        })
                    });
                    if subscriber.is_none() && !task_recording {
                        continue;
                    }
                    if forced {
                        owed = Some(now);
                    }
                    if standby {
                        continue;
                    }
                    let Some(epoch) = argus_core::standby::active() else {
                        continue;
                    };
                    if forced && !schedule.demand(now, period) {
                        schedule.owe();
                        continue;
                    }

                    let stale_after = schedule.taken(now, forced, period);
                    collector.set_background(state != WindowState::Shown);
                    let tick_started = Instant::now();
                    let mut builder = collector.sample_unsealed();
                    // A slow provider can finish after an entire sleep/wake cycle.
                    if !epoch.current() {
                        continue;
                    }
                    let snapshot = builder.snapshot_mut();
                    sensors.enrich(snapshot, kernel_sensors, period, stale_after);
                    network.enrich(snapshot, stale_after);
                    if network.take_startup_failure() {
                        log::info!(
                            "per-process network: unavailable; local={:?}",
                            snapshot.local_network
                        );
                    }
                    disk.enrich(snapshot, stale_after);
                    if let Some(failure) = disk.new_failure() {
                        log::warn!("per-process disk I/O unavailable: {failure}");
                    }
                    let logical_cpus = snapshot.system.logical_cpus;
                    power.apply(&mut snapshot.processes, logical_cpus, Instant::now());
                    let snapshot = builder.seal();
                    if !epoch.current() {
                        continue;
                    }
                    rules.observe(&snapshot.processes);
                    if let Some(recorder) = &mut history {
                        recorder.record(&snapshot);
                    }
                    maintenance.tick(history_options, snapshot.timestamp, now, history.as_ref());
                    if now.saturating_duration_since(last_cache_sweep) >= Duration::from_secs(15) {
                        last_cache_sweep = now;
                        history::sweep_index_cache();
                        argus_core::services::sweep_caches();
                    }
                    if watch.record_at_interval(&snapshot, stale_after).is_err() {
                        argus_core::diagnostics::warn(
                            "process observation",
                            "recording interrupted",
                        );
                    }
                    if let Some(tasks) = &tasks
                        && let Ok(mut timeline) = tasks.lock()
                    {
                        timeline.observe(&snapshot);
                    }
                    SAMPLES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let pid = std::process::id();
                    let threads = snapshot
                        .processes
                        .iter()
                        .find(|p| p.pid == pid)
                        .map(|p| p.threads);
                    if let Ok(mut published) = ACTIVITY.try_lock() {
                        if let Some(away) = published.away.as_mut() {
                            away.sample(tick_started, state, paused, period);
                        }
                        published.last = Some(Activity {
                            interval_ms: period.as_millis() as u64,
                            state: Some(state),
                            paused,
                            threads,
                            at: Some(Instant::now()),
                            ..Default::default()
                        });
                    }
                    // Covers collection, enrichment, and history/watch writes.
                    // QPC can also jump across standby/resume; rate-limited.
                    if tick_started.elapsed() >= Duration::from_secs(5) {
                        argus_core::diagnostics::warn(
                            "sampler slow tick",
                            "sample exceeded 5000 ms",
                        );
                    }
                    // A paused view stays as it is, except right after an action.
                    let send =
                        publish_refresh(&mut owed, collector.process_sample_started()) || !paused;
                    publish_sample(&mut subscriber, snapshot, send, |starting| {
                        let state = collector.poll_process_network();
                        if starting {
                            network.local_decided(state);
                        }
                    });
                }
            })
            .expect("spawn sampler thread");
        Self { tx }
    }

    pub fn shutdown(&self) {
        let (tx, rx) = mpsc::channel();
        if self.tx.send(Control::Shutdown(tx)).is_ok() {
            // A storage driver can keep the worker inside a query indefinitely.
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn send(&self, control: Control) {
        let _ = self.tx.send(control);
    }
}

#[derive(Debug)]
pub enum ClearHistoryError {
    SamplerStalled,
    Io(io::Error),
}

/// Coordinates history and observation storage pauses and cleanup against the sampler thread.
pub struct StorageController;

impl StorageController {
    pub fn resume_history(
        sampler: &Sampler,
        dir: &std::path::Path,
        recording_allowed: bool,
        history_enabled: bool,
        options: history::HistoryOptions,
        keep_observation: bool,
    ) {
        if recording_allowed {
            sampler.send(Control::SetHistoryOptions(dir.into(), options));
            sampler.send(Control::SetHistoryDir(history_enabled.then(|| dir.into())));
        }
        sampler.send(Control::ResumeWatch {
            dir: dir.into(),
            keep_observation,
        });
    }

    pub fn pause_history(
        sampler: &Sampler,
        dir: &std::path::Path,
        recording_allowed: bool,
        history_enabled: bool,
        options: history::HistoryOptions,
    ) -> Result<(), ClearHistoryError> {
        let (tx, rx) = mpsc::channel();
        sampler.send(Control::PauseHistory(tx));
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // FIFO order restores recording even if the stalled sampler handles the pause later.
                Self::resume_history(
                    sampler,
                    dir,
                    recording_allowed,
                    history_enabled,
                    options,
                    true,
                );
                Err(ClearHistoryError::SamplerStalled)
            }
        }
    }

    pub fn clear_history(
        sampler: &Sampler,
        dir: &std::path::Path,
        recording_allowed: bool,
        history_enabled: bool,
        options: history::HistoryOptions,
    ) -> Result<(), ClearHistoryError> {
        Self::pause_history(sampler, dir, recording_allowed, history_enabled, options)?;
        let result = history::clear(dir).and_then(|()| {
            WatchRecorder::delete_saved(dir)
                .map_err(|_| io::Error::other("observation cleanup failed"))
        });
        Self::resume_history(
            sampler,
            dir,
            recording_allowed,
            history_enabled,
            options,
            false,
        );
        result.map_err(ClearHistoryError::Io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_network_starts_after_the_first_successful_delivery() {
        use argus_core::collector::LocalNetworkState;
        let (tx, rx) = mpsc::channel();
        let mut subscriber = Some(Channel::new(move |s: Snapshot| {
            assert_eq!(s.local_network, LocalNetworkState::Starting);
            tx.send(())?;
            Ok(())
        }));
        let pending = |elevated| Snapshot {
            local_network: LocalNetworkState::Starting,
            process_network: elevated,
            ..Default::default()
        };
        for elevated in [false, true] {
            publish_sample(&mut subscriber, pending(elevated), false, |_| {
                panic!("paused")
            });
            let mut attempted = false;
            publish_sample(&mut subscriber, pending(elevated), true, |starting| {
                assert!(starting);
                rx.try_recv().expect("first snapshot sent");
                attempted = true;
            });
            assert!(attempted);
        }
        let mut closed = Some(Channel::new(|_| anyhow::bail!("closed")));
        publish_sample(&mut closed, pending(true), true, |_| {
            panic!("not delivered")
        });
        assert!(closed.is_none());
    }

    #[test]
    fn service_frames_do_not_cancel_local_restarts() {
        use argus_core::collector::LocalNetworkState;
        let mut subscriber = Some(Channel::new(|s: Snapshot| {
            assert!(s.process_network);
            Ok(())
        }));
        let visible = |local_network| Snapshot {
            local_network,
            process_network: true,
            ..Default::default()
        };
        for state in [
            LocalNetworkState::Stopped,
            LocalNetworkState::Other(87),
            LocalNetworkState::ProviderLimit,
        ] {
            for send in [true, false] {
                let mut polled = false;
                publish_sample(&mut subscriber, visible(state), send, |starting| {
                    assert!(!starting);
                    polled = true;
                });
                assert!(polled);
            }
        }
        for state in [LocalNetworkState::AccessDenied, LocalNetworkState::Running] {
            publish_sample(&mut subscriber, visible(state), true, |_| {
                panic!("no restart")
            });
        }
    }

    #[test]
    fn shutdown_returns_while_a_worker_still_holds_the_request() {
        let (tx, rx) = mpsc::channel();
        let (done, result) = mpsc::channel();
        std::thread::spawn(move || {
            Sampler { tx }.shutdown();
            let _ = done.send(());
        });
        let Control::Shutdown(reply) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!("unexpected sampler control");
        };
        assert_eq!(
            result.recv_timeout(Duration::from_millis(50)),
            Err(RecvTimeoutError::Timeout)
        );
        result.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(reply.send(()).is_err());
    }

    #[test]
    fn paused_action_refresh_survives_cached_rows_and_a_late_pre_action_reply() {
        let before = Instant::now();
        let requested = before + Duration::from_millis(250);
        let mut pending = Some(requested);
        // No result, a reused snapshot, and a newly delivered query that began
        // before the action all leave the paused view waiting for the new state.
        for observed in [
            None,
            Some(before),
            Some(before),
            Some(requested - Duration::from_millis(1)),
        ] {
            assert!(!publish_refresh(&mut pending, observed));
            assert_eq!(pending, Some(requested));
        }
        assert!(publish_refresh(&mut pending, Some(requested)));
        assert_eq!(pending, None);
        assert!(!publish_refresh(
            &mut pending,
            Some(requested + Duration::from_secs(5))
        ));
    }

    #[test]
    fn history_maintenance_is_due_at_start_rollover_and_hourly() {
        let start = Instant::now();
        let previous = Some((100, start));
        assert!(maintenance_due(None, 100, start));
        assert!(!maintenance_due(
            previous,
            100,
            start + Duration::from_secs(3599)
        ));
        assert!(maintenance_due(
            previous,
            100,
            start + Duration::from_secs(3600)
        ));
        assert!(maintenance_due(previous, 101, start));
    }

    #[test]
    fn disabled_recorder_expires_history_at_midnight() {
        let dir =
            std::env::temp_dir().join(format!("argus-disabled-retention-{}", std::process::id()));
        history::prepare_directory(&dir, None).unwrap();
        let past = dir.join("1970-01-02.hist");
        std::fs::write(&past, b"old").unwrap();
        let mut m = Maintenance::start();
        m.dir = Some(dir.clone());
        let mut options = history::HistoryOptions::default();
        options.limit.days = Some(7);
        let start = Instant::now();
        for (ts, exists) in [(8 * 86_400_000 - 1, true), (8 * 86_400_000, false)] {
            m.tick(options, ts, start, None);
            let (tx, rx) = mpsc::channel();
            m.tx.send(MaintenanceJob::Barrier(tx)).unwrap();
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(past.exists(), exists);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn another_action_requires_an_observation_after_the_latest_request() {
        let first = Instant::now();
        let second = first + Duration::from_secs(1);
        let mut pending = Some(second);
        assert!(!publish_refresh(&mut pending, Some(first)));
        assert_eq!(pending, Some(second));
        assert!(publish_refresh(&mut pending, Some(second)));
        assert_eq!(pending, None);
    }

    #[test]
    fn standby_resume_starts_a_new_grid_and_respects_the_minimum_gap() {
        let now = Instant::now();
        let period = Duration::from_secs(30);
        let mut schedule = Schedule::new(now, period);
        let last = now + MIN_SAMPLE_GAP;
        schedule.taken(last, false, period);
        schedule.resume(last);
        assert_eq!(schedule.wait(last), MIN_SAMPLE_GAP);
        let wake = last + Duration::from_secs(7200);
        schedule.resume(wake);
        assert_eq!(schedule.wait(wake), Duration::ZERO);
        schedule.tick(wake, period);
        schedule.taken(wake, false, period);
        assert_eq!(schedule.wait(wake), period);
    }

    #[test]
    fn each_window_state_samples_at_its_own_cadence() {
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        let pick = |state, paused| cadence(state, paused, ms(500), s(10), s(30));
        assert_eq!(pick(WindowState::Shown, false), ms(500));
        assert_eq!(pick(WindowState::Minimized, false), s(10));
        assert_eq!(pick(WindowState::Hidden, false), s(30));
        // Paused: history and rules every 5 s, or the interval if longer.
        assert_eq!(pick(WindowState::Shown, true), s(5));
        assert_eq!(cadence(WindowState::Shown, true, s(10), s(5), s(5)), s(10));
        // Out of sight, the background cadences apply even while paused.
        assert_eq!(pick(WindowState::Minimized, true), s(10));
    }

    #[cfg(windows)]
    #[test]
    fn every_cadence_keeps_the_sensor_service_lease() {
        // The service keeps counter baselines (CPU power, effective clocks)
        // across requests up to this far apart; a longer cadence would lose
        // them in the tray or minimized and on the first frames back.
        let longest = crate::settings::BACKGROUND_INTERVALS
            .iter()
            .map(|ms| Duration::from_millis(*ms))
            .chain([PAUSED_INTERVAL, BACKGROUND_INTERVAL, DEFAULT_INTERVAL])
            .max()
            .unwrap();
        assert!(longest <= argus_service::MAX_SENSOR_POLL);
        assert!(longest.as_millis() as i64 + history::FRAME_MS <= history::MAX_CADENCE_MS);
    }

    #[test]
    fn coming_back_right_after_a_background_tick_moves_onto_the_shown_cadence() {
        let (s, ms) = (Duration::from_secs, Duration::from_millis);
        let t0 = Instant::now();
        let mut schedule = Schedule::new(t0, s(1));
        // Minimized: a tick at 1 s puts the next one 10 s later.
        schedule.tick(t0 + s(1), s(10));
        schedule.taken(t0 + s(1), false, s(10));
        assert_eq!(schedule.next_tick, t0 + s(11));
        // Restored 100 ms later: too soon for a sample of its own, but the
        // next one comes a shown interval after the last, not 10 s.
        assert!(!schedule.demand(t0 + s(1) + ms(100), s(1)));
        assert_eq!(schedule.next_tick, t0 + s(2));
        // Restored later: sampled at once, and on the shown grid from there.
        let mut schedule = Schedule::new(t0, s(1));
        schedule.tick(t0 + s(1), s(10));
        schedule.taken(t0 + s(1), false, s(10));
        assert!(schedule.demand(t0 + s(4), s(1)));
        schedule.taken(t0 + s(4), true, s(1));
        assert_eq!(schedule.next_tick, t0 + s(5));
    }

    #[test]
    fn a_refresh_too_soon_after_a_paused_sample_comes_once_the_gap_is_over() {
        let (s, ms) = (Duration::from_secs, Duration::from_millis);
        let t0 = Instant::now();
        // Paused: samples every 5 s, the last one at 5 s.
        let mut schedule = Schedule::new(t0, s(5));
        schedule.tick(t0 + s(5), s(5));
        schedule.taken(t0 + s(5), false, s(5));
        assert_eq!(schedule.next_tick, t0 + s(10));
        // An action asks for a refresh 100 ms later: too soon, so it is owed
        // and comes at the end of the gap rather than 5 s on.
        assert!(!schedule.demand(t0 + s(5) + ms(100), s(5)));
        schedule.owe();
        assert_eq!(schedule.next_tick, t0 + s(5) + MIN_SAMPLE_GAP);
        assert_eq!(schedule.wait(t0 + s(5) + ms(100)), MIN_SAMPLE_GAP - ms(100));
    }

    #[test]
    fn the_first_sample_back_takes_what_the_last_background_one_requested() {
        let s = Duration::from_secs;
        let t0 = Instant::now();
        let mut schedule = Schedule::new(t0, s(1));
        // In the tray at 10 s.
        schedule.tick(t0 + s(1), s(10));
        assert_eq!(schedule.taken(t0 + s(1), false, s(10)), s(10));
        // Shown 6 s later: the service results requested at that tick are
        // 6 s old, more than two shown intervals plus a client's 2 s timeout,
        // but within the background cadence they were requested at.
        assert!(schedule.demand(t0 + s(7), s(1)));
        assert_eq!(schedule.taken(t0 + s(7), true, s(1)), s(10));
        // From then on, the shown cadence alone.
        schedule.tick(t0 + s(8), s(1));
        assert_eq!(schedule.taken(t0 + s(8), false, s(1)), s(1));
        // A longer interval chosen meanwhile counts from the sample before.
        schedule.restart(s(5));
        assert_eq!(schedule.next_tick, t0 + s(13));
        assert_eq!(schedule.taken(t0 + s(13), false, s(5)), s(5));
    }

    #[test]
    fn startup_controls_keep_the_first_snapshot_on_the_minimum_gap() {
        let t0 = Instant::now();
        let (s, ms) = (Duration::from_secs, Duration::from_millis);
        for state in [
            WindowState::Shown,
            WindowState::Minimized,
            WindowState::Hidden,
        ] {
            let mut schedule = Schedule::new(t0, s(1));
            assert_eq!(schedule.wait(t0), MIN_SAMPLE_GAP);
            // Subscribe, saved interval, background intervals and pause may all
            // arrive before the first snapshot; none may defer it to 1–30 s.
            assert!(!schedule.demand(t0 + ms(10), s(1)));
            schedule.owe();
            schedule.restart(cadence(state, false, s(10), s(30), s(30)));
            schedule.restart(cadence(state, true, s(10), s(30), s(30)));
            assert_eq!(schedule.wait(t0 + ms(10)), MIN_SAMPLE_GAP - ms(10));
            assert!(!schedule.demand(t0 + MIN_SAMPLE_GAP - ms(1), s(30)));
            assert!(schedule.demand(t0 + MIN_SAMPLE_GAP, s(30)));
        }
    }

    #[test]
    fn the_first_snapshot_starts_the_selected_regular_cadence() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        for period in [MIN_SAMPLE_GAP, s(1), s(5), s(30)] {
            for forced in [false, true] {
                let mut schedule = Schedule::new(t0, s(1));
                schedule.restart(period);
                let first = t0 + MIN_SAMPLE_GAP;
                if !forced {
                    schedule.tick(first, period);
                }
                schedule.taken(first, forced, period);
                assert_eq!(schedule.next_tick, first + period);
                // Once a snapshot exists, normal interval changes and refresh
                // coalescing still count from that snapshot.
                schedule.restart(s(10));
                assert_eq!(schedule.next_tick, first + s(10));
                assert!(!schedule.demand(first, s(1)));
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn watch_slot_rejects_paused_or_superseded_directory_commands() {
        use argus_core::watch::FILE_NAME;
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()) }
                .unwrap();
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .unwrap();
        unsafe {
            let _ = CloseHandle(handle);
        }
        let ticks =
            ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)) as i64;
        let start_action = WatchAction::Start {
            pid: std::process::id(),
            create_time: argus_core::ProcessBirthMs::from_raw(ticks / 10_000 - 11_644_473_600_000),
            name: "watch-slot-test.exe".into(),
        };

        let root = std::env::temp_dir().join(format!(
            "argus-watch-slot-epoch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old_dir = root.join("old");
        let new_dir = root.join("new");
        history::prepare_directory(&old_dir, None).unwrap();
        history::prepare_directory(&new_dir, None).unwrap();

        let mut slot = WatchSlot::default();
        slot.set_active_dir(old_dir.clone());
        slot.pause();
        // While paused for migration, a late queued Watch command cannot touch old_dir.
        assert!(matches!(
            slot.action(old_dir.clone(), start_action.clone()),
            Err(WatchError::Storage)
        ));
        assert!(!old_dir.join(FILE_NAME).exists());

        slot.resume(new_dir.clone(), true);
        // After resuming on new_dir, a stale command targeting old_dir is rejected.
        assert!(matches!(
            slot.action(old_dir.clone(), start_action.clone()),
            Err(WatchError::Storage)
        ));
        assert!(!old_dir.join(FILE_NAME).exists());

        // Commands targeting the current active directory succeed.
        assert!(
            slot.action(new_dir.clone(), start_action)
                .unwrap()
                .is_some()
        );
        assert!(new_dir.join(FILE_NAME).exists());
        drop(slot);
        std::fs::remove_dir_all(root).unwrap();
    }
}
