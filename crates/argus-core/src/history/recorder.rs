//! Recording: samples gather into five-second frames, each written once a
//! sample of the next one arrives. The last ten minutes of samples are
//! published for the readers (`live`).
use super::*;
use std::time::{Duration, Instant};

mod programs;
mod recent;

use programs::*;
pub(super) use recent::live;
pub use recent::recent_memory;
use recent::*;

pub fn recent_size() -> crate::diagnostics::memory::Estimate {
    let mut size = crate::diagnostics::memory::Estimate::default();
    for live in ACTIVE.load().values() {
        let live = live.load();
        size.count += live.samples.len();
        size.bytes += live.samples.value_capacity_bytes()
            + live.frames.capacity() * size_of::<i64>()
            + live.gaps.capacity() * size_of::<Gap>();
    }
    size
}

/// Failures in a row after which the interface hears that the records are
/// not being saved.
const FAILING_AFTER: u32 = 2;

/// Retry delays after a failed write, by history directory: tests run in parallel in one
/// process, so each sets its own.
#[cfg(test)]
static TEST_RETRY_BACKOFF: LazyLock<Mutex<HashMap<PathBuf, Duration>>> =
    LazyLock::new(Default::default);

/// Makes the recorder of `dir` retry `delay` after each failed open or write, instead of
/// after 5 s to 5 min (tests only).
#[cfg(test)]
pub(super) fn set_test_retry_backoff(dir: &Path, delay: Duration) {
    lock_retry_backoff().insert(dir.to_path_buf(), delay);
}

#[cfg(test)]
fn test_retry_backoff(dir: &Path) -> Option<Duration> {
    lock_retry_backoff().get(dir).copied()
}

#[cfg(test)]
fn lock_retry_backoff() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Duration>> {
    TEST_RETRY_BACKOFF.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub(super) struct ProcAcc {
    pub(super) disk_read: Mean,
    pub(super) disk_write: Mean,
    pub(super) power: Mean,
    pub(super) gpu_mem: Option<u64>,
    pub(super) name: Arc<str>,
    pub(super) create_time: crate::identity::ProcessBirthMs,
    pub(super) cpu: f64,
    pub(super) mem: u64,
    pub(super) io: f64,
    pub(super) gpu: f64,
    pub(super) npu: f64,
    pub(super) gpu_untold: f64,
    /// `gpu` by adapter when two or more adapters are recorded; `None` otherwise, which keeps
    /// the row 64 bytes smaller.
    pub(super) gpu_shares: Option<Box<GpuShares>>,
    pub(super) net: f64,
    pub(super) threads: u32,
    pub(super) handles: u32,
    pub(super) pid: u32,
    missing: u32,
    present_samples: u32,
    last_sample_seq: u32,
    last_sample_hits: u16,
    measured: bool,
    npu_measured: bool,
}

impl ProcAcc {
    pub(super) fn divisor(&self, samples: u32) -> f64 {
        samples.saturating_sub(self.missing).max(1) as f64
    }

    #[inline]
    pub(super) fn total_gpu_untold(&self) -> f64 {
        self.gpu_untold + self.gpu_shares.as_deref().map_or(0.0, |s| s.untold)
    }

    #[inline]
    pub(super) fn gpu_adapter_iter(&self) -> impl Iterator<Item = (u16, f64)> + '_ {
        self.gpu_shares.iter().flat_map(|s| s.iter())
    }
}

#[derive(Default)]
pub(super) struct Window {
    /// How many processes the programs that run the most had in the last
    /// sample, and how many programs it had (`programs_of`).
    pub(super) programs: Vec<(Arc<str>, u32)>,
    pub(super) program_count: u32,
    pub(super) values: Vec<Mean>,
    pub(super) present: Vec<bool>,
    pub(super) awake: i64,
    boot: i64,
    last: i64,
    interval: i64,
    pub(super) start: i64,
    pub(super) samples: u32,
    pub(super) cpu_peak: f32,
    /// Whether any sample had the traffic of processes. Without it the rows
    /// hold zeros that nobody measured, which the frame leaves out.
    network: bool,
    procs: Vec<ProcAcc>,
    by_pid_birth: quant::FastMap<(u32, i64), u32>,
    by_key: quant::FastMap<Arc<str>, u32>,
    program_scratch: ProgramScratch,
}

impl Window {
    pub(super) fn span(&self) -> i64 {
        (self.last - self.start + self.interval)
            .clamp(1, FRAME_MS - self.start.rem_euclid(FRAME_MS))
    }

    fn reset(&mut self) {
        let proc_reserve = self.procs.len() + 8;
        self.procs.clear();
        if self.procs.capacity() > proc_reserve * 6 / 5 {
            self.procs.shrink_to(proc_reserve);
        }
        let pid_reserve = self.by_pid_birth.len() + 8;
        self.by_pid_birth.clear();
        if self.by_pid_birth.capacity() > pid_reserve * 5 / 4 {
            self.by_pid_birth.shrink_to(pid_reserve);
        }
        let key_reserve = self.by_key.len() + 8;
        self.by_key.clear();
        if self.by_key.capacity() > key_reserve * 5 / 4 {
            self.by_key.shrink_to(key_reserve);
        }
        self.programs.clear();
        self.program_count = 0;
        self.values.clear();
        self.present.clear();
        self.awake = 0;
        self.boot = 0;
        self.last = 0;
        self.interval = 0;
        self.start = 0;
        self.samples = 0;
        self.cpu_peak = 0.0;
        self.network = false;
    }

    /// The accumulator of process `p`, added when first seen; `None` once the window holds
    /// `MAX_INSTANCES`. A process is known by its instance key, or without one by pid and
    /// start time.
    #[inline]
    fn proc_acc(&mut self, p: &crate::ProcessRow) -> Option<&mut ProcAcc> {
        let pair = (p.pid, p.create_time.raw());
        let known = match p.instance_key.as_deref() {
            Some(key) => self.by_key.get(key),
            None => self.by_pid_birth.get(&pair),
        };
        let idx = match known {
            Some(&idx) => idx as usize,
            None => {
                if self.procs.len() >= MAX_INSTANCES {
                    return None;
                }
                if self.procs.len() == self.procs.capacity() {
                    self.procs.reserve_exact(64);
                }
                let idx = self.procs.len();
                match &p.instance_key {
                    Some(key) => self.by_key.insert(key.clone(), idx as u32),
                    None => self.by_pid_birth.insert(pair, idx as u32),
                };
                self.procs.push(ProcAcc {
                    name: p.name.clone(),
                    pid: p.pid,
                    ..Default::default()
                });
                idx
            }
        };
        Some(&mut self.procs[idx])
    }
}

/// The clocks a marker is written with.
#[derive(Clone, Copy)]
pub(super) struct Clock {
    pub(super) ts: i64,
    pub(super) boot: i64,
    pub(super) awake: i64,
}

impl Clock {
    fn now() -> Self {
        let ts = unix_ms();
        Self {
            ts,
            boot: ts - uptime_ms(),
            awake: unbiased_ms(),
        }
    }
}

/// Since when Argus has run without recording: recording was switched off
/// then, or Argus started with it off.
#[derive(Clone, Copy)]
pub struct RecordingOff(pub(super) Clock);

impl RecordingOff {
    pub fn now() -> Self {
        Self(Clock::now())
    }
}

pub struct HistoryRecorder {
    dir: PathBuf,
    bg_worker: Arc<Mutex<Option<V5RecorderWorker>>>,
    file: Option<DayFile>,
    opened_at: Option<i64>,
    /// Told by the first file opened, before its start marker.
    off: Option<RecordingOff>,
    window: Window,
    pub(super) catalog: Catalog,
    live: Live,
    shared: SharedLive,
    boot: Option<i64>,
    clock_is_live: bool,
    stopped: bool,
    recording: Recording,
    pending_recording: Option<Recording>,
    measurement: Measurement,
    /// The adapters the sample's process GPU use is told by: each one's LUID
    /// and the catalog index of its `gpu.<id>.util` channel. Empty while the
    /// day records fewer than two adapters (`tell_adapters`).
    gpu_adapters: Vec<(u64, u16)>,
    npu_channel: Option<u16>,
    /// Preserve GPU time even if the process also has NPU readings and
    /// individual GPU channels are disabled or ambiguous.
    unattributed_gpu: Option<u16>,
    npu_adapters: Vec<(u64, u16)>,
    /// Exponential backoff after open/write errors (e.g. full or read-only
    /// disk) so `record()` does not repeatedly scan `.hist` and rebuild `.idx`.
    retry_after: Option<Instant>,
    io_failures: u32,
}

/// Adds a sample's GPU use of one process to its sums by adapter: the
/// busiest of its engines on each adapter. Engines on an adapter with no
/// channel are left out.
fn add_adapter_use(
    shares: &mut GpuShares,
    adapters: &[(u64, u16)],
    engines: &[crate::gpu_process::GpuEngineUsage],
) {
    for &(luid, channel) in adapters {
        let busiest = engines
            .iter()
            .filter(|e| e.adapter() == Some(luid))
            .map(|e| e.util)
            .fold(0f32, f32::max);
        if busiest > 0. {
            shares.add(channel, f64::from(busiest));
        }
    }
}

impl HistoryRecorder {
    /// Which adapters this sample's process GPU use is told by: all with a
    /// channel, once the day records two or more adapters (with one, the use
    /// over all adapters is that adapter's).
    fn tell_adapters(&mut self, s: &Snapshot) {
        self.gpu_adapters.clear();
        self.npu_channel = if s.hardware.npus.is_empty() || !self.recording.groups.npus {
            None
        } else {
            self.catalog
                .by_key
                .get("npu")
                .and_then(|&i| u16::try_from(i).ok())
        };
        self.unattributed_gpu = self
            .npu_channel
            .and_then(|_| self.catalog.by_key.get("gpu"))
            .and_then(|&slot| u16::try_from(slot).ok());
        self.npu_adapters.clear();
        if self.npu_channel.is_some() && s.hardware.npus.len() > 1 {
            for (i, n) in s.hardware.npus.iter().enumerate() {
                let id = catalog::npu_id(&s.hardware, i);
                if let Ok(luid) = n.id.parse()
                    && let Some(&slot) = self.catalog.by_key.get(&format!("npu.{id}.util"))
                    && let Ok(slot) = u16::try_from(slot)
                {
                    self.npu_adapters.push((luid, slot));
                }
            }
        }
        let recorded = self
            .catalog
            .rows
            .iter()
            .filter(|c| c.key.starts_with("gpu.") && c.key.ends_with(".util"))
            .count();
        if recorded < 2 && self.npu_channel.is_none() {
            return;
        }
        for g in &s.hardware.gpus {
            let (Ok(luid), Some(id)) = (g.info.id.parse::<u64>(), gpu_id(&s.hardware, g)) else {
                continue;
            };
            let Ok(id) = std::str::from_utf8(&id) else {
                continue;
            };
            if let Some(&i) = self.catalog.by_key.get(&format!("gpu.{id}.util"))
                && let Ok(i) = u16::try_from(i)
            {
                self.gpu_adapters.push((luid, i));
            }
        }
    }

    pub fn active_day(&self) -> Option<i64> {
        self.file.as_ref().map(|f| f.day)
    }
    pub fn configure(&mut self, recording: Recording) {
        self.pending_recording = (self.recording != recording).then_some(recording);
    }
    pub fn directory(&self) -> &Path {
        &self.dir
    }

    /// Waits until the background worker has run every command queued so far (tests only).
    #[cfg(test)]
    pub(super) fn wait_background_idle_for_test(&self) {
        let worker = self
            .bg_worker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(worker) = worker {
            worker.wait_idle();
        }
    }

    /// Whether the open day records without a `.tail` (degraded mode), if a day is open.
    #[cfg(test)]
    pub(super) fn tail_disabled_for_test(&self) -> Option<bool> {
        self.file.as_ref().and_then(DayFile::tail_disabled)
    }

    /// The `.tail` generation the open day writes (0: `.tail`, 1: `.tail1`).
    #[cfg(test)]
    pub(super) fn tail_generation_for_test(&self) -> Option<usize> {
        self.file.as_ref().and_then(DayFile::tail_generation)
    }
    pub fn new(dir: PathBuf) -> Self {
        let shared = SharedLive::default();
        ACTIVE.rcu(|active| {
            let mut entries = (**active).clone();
            entries.insert(dir.clone(), shared.clone());
            entries
        });
        let bg_worker = Arc::new(Mutex::new(None));
        Self {
            shared,
            live: Live::default(),
            catalog: Catalog::default(),
            boot: None,
            clock_is_live: false,
            stopped: false,
            recording: Recording::default(),
            pending_recording: None,
            measurement: Measurement::default(),
            gpu_adapters: Vec::new(),
            npu_channel: None,
            unattributed_gpu: None,
            npu_adapters: Vec::new(),
            retry_after: None,
            io_failures: 0,
            dir,
            bg_worker,
            file: None,
            opened_at: None,
            off: None,
            window: Window::default(),
        }
    }

    /// Deletes everything recorded so far, the frame in progress included;
    /// recording carries on into a new file.
    pub fn clear(&mut self) -> io::Result<()> {
        self.measurement = Measurement::default();
        // Close the day file and wait for any background worker handles before deleting it.
        if let Some(mut f) = self.file.take() {
            f.close_for_clear();
        }
        self.window = Window::default();
        self.boot = None;
        self.opened_at = None;
        self.live = Live::default();
        self.catalog = Catalog::default();
        self.shared.store(Arc::default());
        self.note_io_success();
        clear(&self.dir)
    }

    /// Adds a sample; writes the previous frame once a sample of the next one arrives.
    pub fn record(&mut self, s: &Snapshot) {
        self.record_with_clock(s, unbiased_ms);
    }

    pub(super) fn record_with_clock(&mut self, s: &Snapshot, awake_ms: impl Fn() -> i64) {
        // The on-disk name uses exactly four Gregorian year digits.
        if self.stopped || !(-719_528..2_932_897).contains(&s.timestamp.div_euclid(DAY_MS)) {
            return;
        }
        if self
            .live
            .samples
            .back()
            .is_some_and(|prev| s.timestamp < prev.ts)
        {
            return;
        }
        let slot = align(s.timestamp, 0, FRAME_MS);
        let changed = self.pending_recording.take();
        let crossed = self.window.samples > 0 && slot != align(self.window.start, 0, FRAME_MS);
        // Pair the sample time with the awake clock before any previous-frame
        // write can stall. Later samples in the same frame need no clock read.
        let awake = (changed.is_some() || self.window.samples == 0 || crossed).then(&awake_ms);
        if let Some(recording) = changed {
            self.window.interval = s
                .timestamp
                .saturating_sub(self.window.last)
                .clamp(1, FRAME_MS);
            self.flush_window();
            if let Some(file) = self.file.as_mut() {
                // A worker failure can surface here rather than with a frame. Unheard, it would
                // leave the day open with every later seal refused.
                match file.flush_pending(false) {
                    Ok(flushed) => {
                        self.measurement.bytes = self.measurement.bytes.saturating_add(flushed);
                        self.live.measurement = self.measurement;
                    }
                    Err(error) => {
                        let day = file.day;
                        self.day_write_failed(&error, day);
                    }
                }
            }
            self.recording = recording;
            self.measurement = Measurement::default();
        } else if crossed {
            if slot == align(self.window.start, 0, FRAME_MS).saturating_add(FRAME_MS) {
                self.window.interval = slot - self.window.last;
            }
            self.flush_window();
        }
        let first_sample = changed.is_some() || self.live.samples.is_empty();
        let boot = *self
            .boot
            .get_or_insert_with(|| s.timestamp.saturating_sub(s.system.uptime_ms as i64));
        if self
            .file
            .as_ref()
            .is_none_or(|f| f.day != slot.div_euclid(DAY_MS))
            && self.can_retry_io()
            && let Err(error) = self.open(s.timestamp, boot, awake.unwrap_or_else(&awake_ms))
        {
            self.note_io_failure(&error);
            crate::diagnostics::file_failure(
                "history open",
                &day_path(&self.dir, slot.div_euclid(DAY_MS)),
                &error,
            );
        }
        if self
            .file
            .as_ref()
            .and_then(|file| file.recorded_until)
            .is_some_and(|end| s.timestamp < end)
        {
            return;
        }
        if self
            .live
            .samples
            .back()
            .is_some_and(|p| p.ts.div_euclid(DAY_MS) != slot.div_euclid(DAY_MS))
        {
            self.catalog = Catalog::default();
        }
        let values = readings(&mut self.catalog, s, self.recording.groups);
        self.tell_adapters(s);
        let interval = self
            .live
            .samples
            .back()
            .map(|p| s.timestamp.saturating_sub(p.ts))
            .filter(|&d| d > 0 && d <= 60_000)
            .unwrap_or(1000);
        if !first_sample
            && self.window.samples == 1
            && let Some(file) = self.file.as_mut()
        {
            file.warm_background_tail();
        }
        let w = &mut self.window;
        if w.samples == 0 {
            w.start = if first_sample { s.timestamp } else { slot };
            w.awake = awake
                .unwrap_or_else(awake_ms)
                .checked_sub(s.timestamp - w.start)
                .unwrap_or(-1);
            w.boot = boot;
            let stamp = Stamp {
                ts: w.start,
                span: FRAME_MS,
                boot,
                awake: w.awake,
                stop: 0,
            };
            // A query can reach the new session before its first frame is on disk.
            self.live
                .first
                .get_or_insert_with(|| stamp.first_edge(self.opened_at));
            if let Some(prev) = self.live.previous
                && let Some(g) = gap(prev, stamp)
            {
                self.live.gaps.push_back(g);
            }
        }
        w.interval = interval;
        w.last = s.timestamp;
        w.samples = w.samples.saturating_add(1);
        w.values.resize(values.len(), Mean::default());
        w.present.resize(values.len(), false);
        for (i, &v) in values.iter().enumerate() {
            w.values[i].add(v);
            w.present[i] |= v != f64::NEG_INFINITY;
        }
        w.cpu_peak = w.cpu_peak.max(s.system.cpu);
        // The local session reserves the column before its first rates.
        w.network |=
            s.process_network && s.local_network != crate::collector::LocalNetworkState::Starting;
        let cur_sample_seq = w.samples;
        self.live
            .add_sample(&self.catalog.rows, s.timestamp, interval, w.start, &values);
        self.shared.store(Arc::new(self.live.clone()));
        for p in &s.processes {
            let Some(acc) = w.proc_acc(p) else {
                continue;
            };
            if acc.last_sample_seq == cur_sample_seq {
                acc.last_sample_hits = acc.last_sample_hits.saturating_add(1);
            } else {
                acc.present_samples += 1;
                acc.last_sample_seq = cur_sample_seq;
                acc.last_sample_hits = 1;
            }
            if matches!(
                p.create_time.birth(),
                crate::identity::BirthTime::Verified(_)
            ) {
                acc.create_time = p.create_time;
            }
            if p.stale || p.sample_reused || p.counters_pending {
                acc.missing = acc.missing.saturating_add(1);
                continue;
            }
            acc.measured = true;
            if let Some(v) = p.disk_read.filter(|_| self.recording.groups.process_disk) {
                acc.disk_read.add(v as f64);
            }
            if let Some(v) = p.disk_write.filter(|_| self.recording.groups.process_disk) {
                acc.disk_write.add(v as f64);
            }
            if let Some(v) = p.power {
                acc.power.add(v as f64);
            }
            if self.recording.groups.process_gpu {
                acc.gpu_mem = acc.gpu_mem.max(p.gpu_dedicated);
                acc.threads = acc.threads.max(p.threads);
                acc.handles = acc.handles.max(p.handles);
            }
            acc.cpu += p.cpu as f64;
            acc.mem = acc.mem.max(p.private_ws);
            acc.io += p.io_read as f64 + p.io_write as f64 + p.io_other as f64;
            acc.gpu += p.gpu as f64;
            if p.gpu > 0. {
                if self.gpu_adapters.is_empty() {
                    if let Some(slot) = self.unattributed_gpu {
                        acc.gpu_shares
                            .get_or_insert_with(|| Box::new(GpuShares::default()))
                            .add(slot, f64::from(p.gpu));
                    } else {
                        acc.gpu_untold += f64::from(p.gpu);
                    }
                } else {
                    let shares = acc
                        .gpu_shares
                        .get_or_insert_with(|| Box::new(GpuShares::default()));
                    add_adapter_use(shares, &self.gpu_adapters, &p.gpu_engines);
                }
            }
            if let Some(channel) = self.npu_channel
                && let Some(n) = p.npu.as_deref()
                && n.util.is_finite()
                && !p.counters_pending
            {
                acc.npu_measured = true;
                acc.npu += f64::from(n.util);
                let shares = acc
                    .gpu_shares
                    .get_or_insert_with(|| Box::new(GpuShares::default()));
                shares.add_if_room(channel, f64::from(n.util));
                for &(luid, slot) in &self.npu_adapters {
                    if let Some(peak) = n
                        .engines
                        .iter()
                        .filter(|e| e.adapter() == Some(luid))
                        .map(|e| e.util)
                        .reduce(f32::max)
                    {
                        shares.add_if_room(slot, f64::from(peak));
                    }
                }
            }
            if self.recording.groups.process_network {
                acc.net += p.net_sent as f64 + p.net_received as f64;
            }
        }
        use crate::diagnostics::memory::{Estimate, HISTORY_WINDOW};
        let mut size = Estimate::vector(&w.procs);
        size.bytes += Estimate::map(&w.by_pid_birth).bytes
            + Estimate::map(&w.by_key).bytes
            + Estimate::vector(&w.values).bytes
            + Estimate::vector(&w.programs).bytes;
        HISTORY_WINDOW.publish(size);
    }

    fn can_retry_io(&self) -> bool {
        self.retry_after.is_none_or(|at| Instant::now() >= at)
    }

    /// Backs off, and from the second failure in a row on (the first retry
    /// comes five seconds later, past most brief locks) tells the interface
    /// that the records are not being saved (`health`).
    pub(super) fn note_io_failure(&mut self, error: &io::Error) {
        let backoff = match self.io_failures {
            0 => Duration::from_secs(5),
            1 => Duration::from_secs(15),
            2 => Duration::from_secs(60),
            _ => Duration::from_secs(300),
        };
        #[cfg(test)]
        let backoff = test_retry_backoff(&self.dir).unwrap_or(backoff);
        self.io_failures = self.io_failures.saturating_add(1);
        self.retry_after = Some(Instant::now() + backoff);
        if self.io_failures >= FAILING_AFTER {
            health::failed(&self.dir, WriteFailure::of(error));
        }
    }

    pub(super) fn note_io_success(&mut self) {
        if self.io_failures >= FAILING_AFTER {
            health::cleared(&self.dir);
        }
        self.io_failures = 0;
        self.retry_after = None;
    }

    fn open(&mut self, ts: i64, boot: i64, awake: i64) -> io::Result<()> {
        let day = ts.div_euclid(DAY_MS);
        if self.file.as_ref().is_some_and(|f| f.day == day) {
            return Ok(());
        }
        if let Some(mut old) = self.file.take() {
            // A failure here loses nothing: the old day closes either way, and its next opening
            // replays what its `.tail` files kept. It is only logged.
            match old.flush_pending(true) {
                Ok(flushed) => {
                    self.measurement.bytes = self.measurement.bytes.saturating_add(flushed);
                }
                Err(e) => {
                    let path = old
                        .last_error_path()
                        .unwrap_or_else(|| day_path(&self.dir, old.day));
                    crate::diagnostics::file_failure("history day close", &path, &e);
                }
            }
            let old_day = old.day;
            drop(old);
            self.measurement.save(&self.dir, old_day);
            self.measurement = Measurement::default();
        }
        let mut file = open_day_with_worker(&self.dir, day, Some(Arc::clone(&self.bg_worker)))?;
        forget(&self.dir);
        // The marker written when recording was switched off may be missing:
        // a settings import switches it off while Argus is not running.
        if let Some(RecordingOff(off)) = self.off {
            file.marker(2, off.ts, off.boot, off.awake)?;
        }
        file.marker(1, ts, boot, awake)?;
        self.off = None;
        self.opened_at = Some(ts);
        // A same-day reopen after a write failure also starts a new run in the index.
        if let Some((prev, version)) = &mut self.live.previous
            && prev.ts.div_euclid(DAY_MS) == day
        {
            prev.stop = 1;
            // Backoff may have let the new frame publish a gap before the
            // start marker was written. Reopen can happen mid-frame or as
            // the frame is taken out of self.window for its first write.
            let (start, awake) = if self.window.samples > 0 {
                (self.window.start, self.window.awake)
            } else {
                (ts, awake)
            };
            if let Some(cached) = self.live.gaps.back_mut()
                && cached.to == start
            {
                let first = Stamp {
                    ts: start,
                    span: FRAME_MS,
                    boot,
                    awake,
                    stop: 0,
                };
                if let Some(revised) = gap((*prev, *version), first)
                    && revised.from == cached.from
                {
                    *cached = revised;
                }
            }
        }
        self.file = Some(file);
        self.live.open_day = Some(day);
        self.shared.store(Arc::new(self.live.clone()));
        self.note_io_success();
        Ok(())
    }
    /// Called by the sampler on enable, including before its first snapshot.
    /// `off`: since when this Argus has not been recording, if it has run for
    /// a while.
    pub fn start(dir: PathBuf, off: Option<RecordingOff>) -> Self {
        Self::start_at(dir, off, Clock::now())
    }
    pub(super) fn start_at(
        dir: PathBuf,
        off: Option<RecordingOff>,
        Clock { ts, boot, awake }: Clock,
    ) -> Self {
        let mut rec = Self::new(dir);
        rec.off = off;
        rec.boot = Some(boot);
        rec.clock_is_live = true;
        if let Err(e) = rec.open(ts, boot, awake) {
            rec.note_io_failure(&e);
            crate::diagnostics::file_failure(
                "history start marker",
                &day_path(&rec.dir, ts.div_euclid(DAY_MS)),
                &e,
            );
        }
        rec
    }
    fn flush_window(&mut self) {
        if self.window.samples == 0 {
            return;
        }
        let mut w = std::mem::take(&mut self.window);
        (w.programs, w.program_count) = programs_of(&mut w.program_scratch, &w.procs, w.samples);
        // A frame cannot encode a partial adapter list and an untold share.
        // When the slots filled before the NPU appeared (or GPU use spilled
        // afterwards), keep both totals using the existing aggregate channels.
        let channel = |key: &str| {
            self.catalog
                .by_key
                .get(key)
                .and_then(|&i| u16::try_from(i).ok())
        };
        if let (Some(npu), Some(gpu)) = (channel("npu"), channel("gpu")) {
            for p in &mut w.procs {
                if p.npu_measured
                    && let Some(shares) = p.gpu_shares.as_mut()
                    && (p.gpu_untold != 0.
                        || shares.untold != 0.
                        || shares.value(Some(npu)).is_none())
                {
                    p.gpu_untold = 0.;
                    **shares = GpuShares::default();
                    shares.add(gpu, p.gpu);
                    shares.add(npu, p.npu);
                }
            }
        }
        if self.stopped {
            w.by_pid_birth = Default::default();
            w.by_key = Default::default();
        }
        if self.file.is_none() && !self.can_retry_io() {
            if !self.stopped {
                w.reset();
                self.window = w;
            }
            return;
        }
        // Disk rates are integrated over the whole frame. An absent process
        // contributes zero, but a present one with unavailable counters is
        // still unknown. Apply this before ranking and writing either format.
        for p in &mut w.procs {
            let absent = w.samples - p.present_samples;
            if absent > 0 {
                for rate in [&mut p.disk_read, &mut p.disk_write] {
                    if rate.n > 0 {
                        rate.n = rate.n.saturating_add(absent);
                    }
                }
            }
        }
        match self.write(&w) {
            Ok(false) => (),
            Ok(true) => {
                self.note_io_success();
                if !self.stopped {
                    self.live.frames.push_back(w.start);
                    let stamp = Stamp {
                        ts: w.start,
                        span: w.span(),
                        boot: w.boot,
                        awake: w.awake,
                        stop: 0,
                    };
                    let version = self.file.as_ref().map_or(VERSION, DayFile::version);
                    self.live.previous = Some((stamp, version));
                }
            }
            Err(error) => self.day_write_failed(&error, w.start.div_euclid(DAY_MS)),
        }
        if !self.stopped {
            w.reset();
            self.window = w;
        }
    }

    /// A write to `day` failed: the day closes and the failure counts toward telling the
    /// interface (`note_io_failure`); the next sample opens the day again once the backoff
    /// allows, which replays what the day's `.tail` files kept.
    fn day_write_failed(&mut self, error: &io::Error, day: i64) {
        let err_path = self
            .file
            .as_ref()
            .and_then(|f| f.last_error_path())
            .unwrap_or_else(|| day_path(&self.dir, day));
        // A stopping recorder still closes the day with its stop marker (`stop`).
        if !(self.stopped
            && self
                .file
                .as_ref()
                .is_some_and(DayFile::takes_stop_marker_after_error))
        {
            self.file = None;
        }
        self.note_io_failure(error);
        crate::diagnostics::file_failure("history frame write", &err_path, error);
    }
    pub fn stop(&mut self, disabled: bool) {
        if self.stopped {
            return;
        }
        let mut clock = Clock::now();
        if !self.clock_is_live {
            clock.ts = self.window.last;
        }
        self.stop_at(disabled, clock);
    }
    pub(super) fn stop_at(&mut self, disabled: bool, Clock { ts, awake, .. }: Clock) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        if self.clock_is_live && self.window.samples > 0 {
            self.window.interval = self
                .window
                .interval
                .min(ts.saturating_sub(self.window.last))
                .max(1);
        }
        if let Some(file) = self.file.as_mut() {
            file.prepare_for_stop();
        }
        self.flush_window();
        let closed_day = self.file.as_ref().map(|f| f.day);
        self.window = Window::default();
        self.catalog = Catalog::default();
        if let Some(file) = self.file.as_mut() {
            let reason = if disabled { 2 } else { 3 };
            match file.close_with_stop_marker(reason, ts, self.boot.unwrap_or(0), awake) {
                Ok(flushed) => {
                    self.measurement.bytes = self.measurement.bytes.saturating_add(flushed);
                }
                Err(e) => {
                    let err_path = file
                        .last_error_path()
                        .unwrap_or_else(|| day_path(&self.dir, file.day));
                    crate::diagnostics::file_failure("history stop marker", &err_path, &e);
                }
            }
        }
        // The recent samples and `open_day` stay published until the last frame and the stop
        // marker are written, so readers see the day whole (and keep refreshing its size).
        ACTIVE.rcu(|active| {
            let mut entries = (**active).clone();
            if entries
                .get(&self.dir)
                .is_some_and(|v| Arc::ptr_eq(v, &self.shared))
            {
                entries.remove(&self.dir);
            }
            entries
        });
        self.shared.store(Arc::default());
        // A failure told goes with the recorder; the next one tells its own.
        self.note_io_success();
        self.file = None;
        *self.bg_worker.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Some(d) = closed_day {
            self.measurement.save(&self.dir, d);
        }
        self.shared = SharedLive::default();
        self.live = Live::default();
    }
    /// Ends the recorder as a crash does: no stop marker is written.
    #[cfg(test)]
    pub(super) fn crash(mut self) {
        self.file = None;
    }
    fn write(&mut self, w: &Window) -> io::Result<bool> {
        self.open(w.start, w.boot, w.awake)?;
        let file = self.file.as_mut().ok_or_else(invalid)?;
        if file.recorded_until.is_some_and(|end| w.start < end) {
            return Ok(false);
        }
        let picked = select(
            w.procs.iter().filter(|p| p.measured).collect(),
            self.recording.processes,
            |p, metric| {
                let n = p.divisor(w.samples);
                match metric {
                    0 => p.cpu / n,
                    1 => p.mem as f64,
                    2 => p.io / n,
                    3 => p.gpu.max(p.npu) / n,
                    4 => p.net / n,
                    _ => {
                        p.disk_read.get().unwrap_or_default()
                            + p.disk_write.get().unwrap_or_default()
                    }
                }
            },
            |p| (p.pid, p.create_time.raw()),
        );
        let mut groups = self.recording.groups;
        groups.process_network &= w.network;
        let size = file.frame(&self.catalog, w, &picked, groups)?;
        file.recorded_until = Some(w.start + w.span());
        self.measurement.add(self.recording, size);
        self.live.measurement = self.measurement;
        Ok(true)
    }
}

impl Drop for HistoryRecorder {
    fn drop(&mut self) {
        crate::diagnostics::memory::HISTORY_WINDOW.clear();
        self.stop(false);
    }
}

/// Each resource contributes its busiest distinct instances. An unknown/pending
/// observation is removed by the caller before ranking.
pub(super) fn select<T: Copy>(
    mut rows: Vec<T>,
    cap: u32,
    score: impl Fn(T, usize) -> f64,
    identity: impl Fn(T) -> (u32, i64),
) -> Vec<T> {
    if cap == 0 {
        return rows;
    }
    let mut picked = Vec::new();
    let scale = if cap == 40 { 2 } else { 1 };
    for (metric, (quota, floor)) in [(5, 0.5), (5, 0.), (3, 0.), (2, 0.5), (2, 0.), (3, 0.)]
        .into_iter()
        .enumerate()
    {
        let order = |a: &T, b: &T| {
            score(*b, metric)
                .total_cmp(&score(*a, metric))
                .then_with(|| identity(*a).cmp(&identity(*b)))
        };
        let n = rows.len().min(quota * scale);
        if n < rows.len() {
            rows.select_nth_unstable_by(n, order);
        }
        rows[..n].sort_unstable_by(order);
        for &p in &rows[..n] {
            if score(p, metric) > floor && !picked.iter().any(|&q| identity(q) == identity(p)) {
                picked.push(p);
            }
        }
    }
    picked
}

#[derive(Default, Clone, Copy)]
pub(super) struct Mean {
    pub(super) sum: f64,
    pub(super) n: u32,
}
impl Mean {
    pub(super) fn add(&mut self, v: f64) {
        if v.is_finite() {
            self.sum += v;
            self.n = self.n.saturating_add(1);
        }
    }
    pub(super) fn get(self) -> Option<f64> {
        (self.n > 0).then(|| self.sum / f64::from(self.n))
    }
}

pub(super) fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
fn uptime_ms() -> i64 {
    #[cfg(windows)]
    {
        (unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }) as i64
    }
    #[cfg(not(windows))]
    {
        0
    }
}

fn unbiased_ms() -> i64 {
    #[cfg(windows)]
    {
        use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;
        let mut ticks = 0;
        if unsafe { QueryUnbiasedInterruptTime(&mut ticks) }.as_bool() {
            (ticks / 10_000) as i64
        } else {
            -1
        }
    }
    #[cfg(not(windows))]
    {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::tests::{proc, snapshot, temp_dir};

    #[test]
    fn persists_separate_instances_and_resolved_creation_time() {
        let dir = temp_dir("instances");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        let mut first = proc(42, "worker.exe", 20., 1024);
        first.create_time = crate::identity::ProcessBirthMs::from_raw(base - 1000);
        let mut second = first.clone();
        second.create_time = crate::identity::ProcessBirthMs::from_raw(base + 1000);
        rec.record(&snapshot(base, 20., vec![first]));
        rec.record(&snapshot(base + 1000, 20., vec![second]));
        rec.record(&snapshot(base + FRAME_MS, 1., Vec::new()));
        drop(rec);
        let f = frame(&dir, base).unwrap();
        let mut created = f
            .processes
            .iter()
            .map(|p| p.create_time)
            .collect::<Vec<_>>();
        created.sort();
        assert_eq!(created, vec![Some(base - 1000), Some(base + 1000)]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_pending_process_does_not_inflate_other_process_history() {
        let dir = temp_dir("mixed-pending");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..6 {
            let ready = proc(1, "ready.exe", 20., 1024);
            let mut new = proc(2, "new.exe", 40., 1024);
            new.instance_key = Some("2:seq:50".into());
            new.create_time = if i < 4 {
                crate::identity::ProcessBirthMs::PENDING
            } else {
                crate::identity::ProcessBirthMs::from_raw(123)
            };
            new.counters_pending = i < 4;
            rec.record(&snapshot(base + i * 1000, 10., vec![ready, new]));
        }
        drop(rec);
        let data = frame(&dir, base + 1000).unwrap();
        assert_eq!(data.processes.iter().find(|p| p.pid == 1).unwrap().cpu, 20.);
        assert_eq!(data.processes.iter().find(|p| p.pid == 2).unwrap().cpu, 40.);
        assert_eq!(
            data.processes
                .iter()
                .find(|p| p.pid == 2)
                .unwrap()
                .create_time,
            Some(123)
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn reused_readings_do_not_repeat_or_dilute_history() {
        let dir = temp_dir("reused-processes");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..6 {
            let mut process = proc(42, "busy.exe", if i == 0 { 30. } else { 90. }, 1 << 30);
            process.sample_reused = i > 0;
            rec.record(&snapshot(base + i * 1000, 10. + i as f32, vec![process]));
        }
        drop(rec);
        let m = frame(&dir, base + 1000).unwrap();
        assert_eq!(m.system["cpu"], Some(12.));
        assert_eq!(m.processes.len(), 1);
        assert_eq!(m.processes[0].cpu, 30.);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unavailable_process_counters_do_not_repeat_or_dilute_history() {
        let dir = temp_dir("stale-processes");
        let base = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        for i in 0..6 {
            let mut process = proc(42, "busy.exe", if i == 0 { 30. } else { 90. }, 1 << 30);
            process.stale = i > 0;
            rec.record(&snapshot(base + i * 1000, 10. + i as f32, vec![process]));
        }
        drop(rec);
        let m = frame(&dir, base + 1000).unwrap();
        assert_eq!(m.system["cpu"], Some(12.));
        assert_eq!(m.processes.len(), 1);
        assert_eq!(m.processes[0].cpu, 30.);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn background_frames_keep_their_real_span_without_inventing_downtime() {
        let base = 20_737 * DAY_MS;
        let start = Stamp {
            ts: base,
            span: FRAME_MS,
            boot: 42,
            awake: 1000,
            stop: 0,
        };
        let later = |delta| Stamp {
            ts: base + delta,
            awake: start.awake + delta,
            ..start
        };
        for delta in [5_000, 10_000, 15_000, 25_000, 30_000, 35_000] {
            assert!(gap((start, VERSION), later(delta)).is_none());
        }
        let next = later(30_000);
        // Retrying a failed write can reopen the file on the same schedule.
        assert!(gap((Stamp { stop: 1, ..start }, VERSION), next).is_none());
        for (prev, current, reason) in [
            (Stamp { stop: 2, ..start }, next, "off"),
            (Stamp { stop: 3, ..start }, next, "notRunning"),
            (start, Stamp { boot: 4000, ..next }, "shutdown"),
            (
                start,
                Stamp {
                    awake: 1100,
                    ..next
                },
                "sleep",
            ),
            (start, Stamp { awake: -1, ..next }, "unknown"),
            (start, Stamp { boot: 52, ..next }, "unknown"),
            (start, later(20_000), "unknown"),
            (start, later(30_123), "unknown"),
            (start, later(40_000), "unknown"),
        ] {
            let missing = gap((prev, VERSION), current).unwrap();
            assert_eq!(
                (missing.from, missing.to, missing.reason),
                (base + FRAME_MS, current.ts, reason)
            );
        }
    }

    #[test]
    fn live_series_skips_a_scheduled_gap_without_filling_in_readings() {
        let base = 20_737 * DAY_MS;
        for (first, second) in [(100_000, 130_000), (-1, -1)] {
            let dir = temp_dir("sparse-live");
            let mut rec = HistoryRecorder::new(dir.clone());
            rec.boot = Some(42);
            rec.record_with_clock(&snapshot(base, 10., vec![]), || first);
            rec.record_with_clock(&snapshot(base + 30_000, 20., vec![]), || second);
            let data = series(&dir, base, base + 31_000, 1000, base, &["cpu".into()]);
            assert_eq!(data.ts, [base, base + 30_000]);
            if first >= 0 {
                assert!(data.gaps.is_empty(), "{:?}", data.gaps);
            } else {
                assert_eq!(data.gaps.len(), 1);
                assert_eq!(data.gaps[0].reason, "unknown");
            }
            drop(rec);
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn sparse_samples_survive_midnight_reopen_and_minute_merge() {
        let dir = temp_dir("sparse-frames");
        let midnight = 20_737 * DAY_MS;
        let mut rec = HistoryRecorder::new(dir.clone());
        rec.boot = Some(12345);
        for delta in [0, 10_000, 40_000, 70_000, 100_000, 110_000] {
            rec.record_with_clock(&snapshot(midnight - 60_000 + delta, 1., vec![]), || {
                500_000 + delta
            });
        }
        rec.stop(false);
        drop(rec);
        for merged in [false, true] {
            if merged {
                for day in [20_736, 20_737] {
                    minute::merge(&dir, day, 0).unwrap();
                }
            }
            let data = series(
                &dir,
                midnight - 60_000,
                midnight + 55_000,
                FRAME_MS,
                0,
                &["cpu".into()],
            );
            assert!(!data.ts.is_empty());
            assert!(data.gaps.is_empty(), "{:?}", data.gaps);
            if !merged {
                assert_eq!(data.ts.len(), 6);
                assert!(data.span.iter().all(|&s| s <= FRAME_MS));
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reopening_after_backoff_updates_the_live_gap_before_its_frame_expires() {
        let base = 20_737 * DAY_MS;
        for next in [91_000, 95_000] {
            let dir = temp_dir("retry-gap");
            let mut rec = HistoryRecorder::new(dir.clone());
            rec.boot = Some(42);
            let emit = |rec: &mut HistoryRecorder, dt| {
                rec.record_with_clock(&snapshot(base + dt, 1., vec![]), || 100_000 + dt);
            };
            emit(&mut rec, 0);
            emit(&mut rec, 5_000);
            rec.day_write_failed(&io::Error::other("injected write failure"), 20_737);
            rec.retry_after = Some(Instant::now() + Duration::from_secs(60));
            emit(&mut rec, 90_000);
            assert_eq!(rec.live.gaps.back().unwrap().reason, "unknown");
            rec.retry_after = None;
            // Reopen either in the same frame or on its next flush.
            emit(&mut rec, next);
            let read = || series(&dir, base, base + next, 1000, base, &["cpu".into()]).gaps;
            let live = read();
            drop(rec);
            let saved = read();
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].reason, "notRunning");
            assert_eq!(live, saved, "next={next}");
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn midnight_gap_distinguishes_a_restart_from_a_day_rollover() {
        let midnight = 20_737 * DAY_MS;
        for (restart, reason) in [(false, "unknown"), (true, "notRunning")] {
            let dir = temp_dir("midnight-restart");
            let mut rec = HistoryRecorder::new(dir.clone());
            rec.boot = Some(12345);
            rec.record_with_clock(&snapshot(midnight - 60_000, 1., vec![]), || 100_000);
            if restart {
                // Crash without a stop marker, then open before the first
                // snapshot as HistoryRecorder::start does on the same boot.
                rec.flush_window();
                rec.file = None;
                drop(rec);
                rec = HistoryRecorder::new(dir.clone());
                rec.boot = Some(12345);
                rec.open(midnight + 59_000, 12345, 219_000).unwrap();
            }
            rec.record_with_clock(&snapshot(midnight + 60_000, 1., vec![]), || 220_000);
            assert_eq!(rec.live.first.unwrap().stop, u8::from(restart));
            drop(rec);
            for merged in [false, true] {
                if merged {
                    minute::merge(&dir, 20_737, 0).unwrap();
                }
                let missing = gaps(&dir, midnight - 60_000, midnight + 60_000);
                assert_eq!(
                    missing[0].reason, reason,
                    "restart={restart}, merged={merged}"
                );
            }
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn marker_reasons_survive_reopen_and_ranges_inside_empty_days() {
        let dir = temp_dir("gap-markers");
        let base = 20_737 * DAY_MS;
        // Supply clock evidence without sleeping the developer's machine.
        let mut rec = HistoryRecorder::new(dir.clone());
        let emit = |rec: &mut HistoryRecorder, offset: i64, boot: i64, awake: i64| {
            rec.boot = Some(boot);
            rec.record_with_clock(&snapshot(base + offset, 1., vec![]), || awake);
        };
        emit(&mut rec, 0, 12345, 1000);
        rec.stop(true);
        let mut rec = HistoryRecorder::new(dir.clone());
        emit(&mut rec, 30_000, 12345, 31_000);
        emit(&mut rec, 60_000, 12345, 32_000);
        rec.stop(false);
        let mut rec = HistoryRecorder::new(dir.clone());
        emit(&mut rec, 120_000, 12345, 92_000);
        // Simulate a crash after a committed frame, before a stop marker.
        rec.flush_window();
        rec.file = None;
        drop(rec);
        let mut rec = HistoryRecorder::new(dir.clone());
        emit(&mut rec, 180_000, 12345, 152_000);
        // Display off can pause sampling while the system stays awake.
        emit(&mut rec, 300_000, 12345, 272_000);
        drop(rec);
        let mut rec = HistoryRecorder::new(dir.clone());
        emit(&mut rec, 3 * DAY_MS, 987654, 100);
        drop(rec);
        assert_eq!(
            gaps(&dir, base, base + 3 * DAY_MS)
                .iter()
                .map(|g| g.reason)
                .collect::<Vec<_>>(),
            [
                "off",
                "sleep",
                "notRunning",
                "notRunning",
                "unknown",
                "shutdown",
            ]
        );
        assert_eq!(
            gaps(&dir, base + DAY_MS, base + 2 * DAY_MS)[0].reason,
            "shutdown"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_retry_backoff_applies_to_its_directory_only() {
        let (dir, other) = (temp_dir("retry-backoff"), temp_dir("retry-backoff-other"));
        set_test_retry_backoff(&dir, Duration::ZERO);
        let error = io::Error::other("injected");
        let mut rec = HistoryRecorder::new(dir.clone());
        let mut rec_other = HistoryRecorder::new(other.clone());
        for _ in 0..3 {
            rec.note_io_failure(&error);
            assert!(rec.can_retry_io());
        }
        rec_other.note_io_failure(&error);
        assert!(!rec_other.can_retry_io());
        drop((rec, rec_other));
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(other);
    }
}
