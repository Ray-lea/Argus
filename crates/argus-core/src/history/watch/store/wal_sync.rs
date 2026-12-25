//! Asynchronous background `sync_data` coordinator with exponential backoff retry, barrier
//! degradation/re-enablement, and bounded close-time worker detachment.
//!
//! Core invariants:
//! - The sampler thread **never** waits for `sync_data` (`FlushFileBuffers`).
//! - Transient `sync_data` failures are retried by the background worker after exponential backoff
//!   even if no new sync batch is allocated; consecutive failures temporarily disable the write
//!   barrier (degrading to `v1` page-cache reclamation), and any subsequent successful `sync_data`
//!   automatically re-enables the write barrier.
//! - Clean `Store` close (`Drop`) waits at most `CLOSE_SYNC_TIMEOUT` (`1s`): on timeout it
//!   detaches the hung worker thread instead of blocking on `join`, and if in-memory data
//!   still remains after waiting (due to sync failure or timeout), tries one synchronous
//!   `sync_data` (when not timed out) and otherwise writes all remaining in-memory segments and
//!   tail entries directly without a barrier so points are never silently lost on close.

#[cfg(test)]
use super::super::WatchError;
use super::arena::SegDiskLoc;
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Upper bound on how long `Store::drop` + `WalSyncController::drop` may wait for in-flight
/// `FlushFileBuffers` (`sync_data`) before detaching the worker thread and flushing remaining
/// in-memory data directly without a barrier. Kept at `1s` so `history.stop()` +
/// `drop(watch)` comfortably fit inside `sampler.rs`'s 2-second shutdown reply budget.
pub(super) const CLOSE_SYNC_TIMEOUT: Duration = Duration::from_millis(1_000);

/// Default initial retry backoff (`50 ms`, doubling up to `2,000 ms`) when a background
/// `sync_data` call fails transiently.
const DEFAULT_RETRY_BASE_MS: u64 = 50;

/// Number of consecutive failed sync attempts before temporarily disabling the write barrier so
/// slot reclamation degrades to `v1` page-cache durability instead of wedging.
const MAX_TRANSIENT_SYNC_FAILURES: u32 = 2;

#[cfg(any(test, feature = "watch-bench"))]
static BENCH_SYNC_DELAY_MS: AtomicU64 = AtomicU64::new(0);

#[cfg(any(test, feature = "watch-bench"))]
pub(in crate::history::watch) fn set_bench_sync_delay_ms(delay_ms: u64) {
    BENCH_SYNC_DELAY_MS.store(delay_ms, Ordering::Release);
}

#[cfg(any(test, feature = "watch-bench"))]
#[inline]
fn current_bench_sync_delay_ms() -> u64 {
    BENCH_SYNC_DELAY_MS.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WalSlotState {
    /// Slot is zeroed on disk and immediately available for a new WAL entry.
    FreeClean,
    /// Slot holds an already-sealed WAL entry whose superseding segment batch is confirmed synced;
    /// immediately reusable, or eligible for zeroing once `ts < cutoff` or `seq < floor`.
    FreeStale { seq: u64, ts: i64 },
    /// Slot holds an entry superseded at `seal_epoch` whose batch has not yet completed `sync_data`;
    /// must not be overwritten or zeroed until `reclaim_epoch >= seal_epoch`.
    PendingSync { seal_epoch: u64, seq: u64, ts: i64 },
    /// Slot holds an active unsealed entry, or an entry backing an in-memory `SegSlot::Deferred`
    /// segment that has not yet been written to disk.
    Active { seq: u64, ts: i64 },
    /// Slot suffered a WAL write failure whose rollback zeroing also failed; kept off-limits for
    /// allocations until the next store reopen scans and repairs the WAL.
    Quarantined,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PendingArenaReclaim {
    pub retire_epoch: u64,
    pub loc: SegDiskLoc,
    pub event: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CloseWaitOutcome {
    Synced,
    SyncFailed,
    TimedOut,
}

#[cfg(test)]
pub(super) type SyncBlockHook = Arc<dyn Fn() -> std::io::Result<()> + Send + Sync>;

struct SyncState {
    requested_epoch: u64,
    completed_epoch: u64,
    last_failed_epoch: u64,
    last_probed_disabled_epoch: u64,
    consecutive_failures: u32,
    retry_at: Option<Instant>,
    closing: bool,
    shutdown: bool,
    #[cfg(test)]
    paused: bool,
    #[cfg(test)]
    fail_remaining: u32,
    #[cfg(test)]
    custom_hook: Option<SyncBlockHook>,
}

struct SyncShared {
    state: Mutex<SyncState>,
    wake_worker: Condvar,
    wake_done: Condvar,
    reclaim_epoch: AtomicU64,
    barrier_disabled: AtomicBool,
    shutdown_flag: AtomicBool,
    worker_exited: AtomicBool,
    retry_base_ms: AtomicU64,
    #[cfg(any(test, feature = "watch-bench"))]
    local_delay_ms: AtomicU64,
    #[cfg(test)]
    always_fail: AtomicBool,
    #[cfg(test)]
    bg_sync_attempts: AtomicU64,
    #[cfg(test)]
    bg_sync_calls: AtomicU64,
    #[cfg(test)]
    degraded_logs: AtomicU64,
    #[cfg(test)]
    detached: AtomicBool,
}

pub(super) struct WalSyncController {
    shared: Arc<SyncShared>,
    worker: Option<JoinHandle<()>>,
    detach_on_drop: bool,
    close_deadline: Option<Instant>,
    #[cfg(test)]
    close_timeout_override: Option<Duration>,
}

fn is_permanent_sync_error(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::Unsupported | std::io::ErrorKind::PermissionDenied
    ) || matches!(err.raw_os_error(), Some(1 | 5 | 6 | 50 | 87 | 1314))
}

impl WalSyncController {
    pub(super) fn new() -> Self {
        Self {
            shared: Arc::new(SyncShared {
                state: Mutex::new(SyncState {
                    requested_epoch: 0,
                    completed_epoch: 0,
                    last_failed_epoch: 0,
                    last_probed_disabled_epoch: 0,
                    consecutive_failures: 0,
                    retry_at: None,
                    closing: false,
                    shutdown: false,
                    #[cfg(test)]
                    paused: false,
                    #[cfg(test)]
                    fail_remaining: 0,
                    #[cfg(test)]
                    custom_hook: None,
                }),
                wake_worker: Condvar::new(),
                wake_done: Condvar::new(),
                reclaim_epoch: AtomicU64::new(0),
                barrier_disabled: AtomicBool::new(false),
                shutdown_flag: AtomicBool::new(false),
                worker_exited: AtomicBool::new(true),
                retry_base_ms: AtomicU64::new(DEFAULT_RETRY_BASE_MS),
                #[cfg(any(test, feature = "watch-bench"))]
                local_delay_ms: AtomicU64::new(0),
                #[cfg(test)]
                always_fail: AtomicBool::new(false),
                #[cfg(test)]
                bg_sync_attempts: AtomicU64::new(0),
                #[cfg(test)]
                bg_sync_calls: AtomicU64::new(0),
                #[cfg(test)]
                degraded_logs: AtomicU64::new(0),
                #[cfg(test)]
                detached: AtomicBool::new(false),
            }),
            worker: None,
            detach_on_drop: false,
            close_deadline: None,
            // Tests go on to rewrite or remove the file, which a worker left
            // behind on a busy disk would still hold.
            #[cfg(test)]
            close_timeout_override: Some(Duration::from_secs(60)),
        }
    }

    #[inline]
    pub(super) fn synced_epoch(&self) -> u64 {
        self.shared.reclaim_epoch.load(Ordering::Acquire)
    }

    #[inline]
    pub(super) fn has_uncompleted_work(&self) -> bool {
        if self.worker.is_none() {
            return false;
        }
        let guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.completed_epoch < guard.requested_epoch
    }

    #[inline]
    fn close_timeout(&self) -> Duration {
        #[cfg(test)]
        if let Some(d) = self.close_timeout_override {
            return d;
        }
        CLOSE_SYNC_TIMEOUT
    }

    /// Returns `true` only when a unit test explicitly paused background sync (`set_paused_for_test`)
    /// to inspect mid-crash raw disk state or when the benchmark slow-flush delay is active.
    #[inline]
    pub(super) fn should_skip_close_drain(&self) -> bool {
        #[cfg(test)]
        if self
            .shared
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .paused
        {
            return true;
        }
        effective_sync_delay_ms(&self.shared) > 0
    }

    /// Starts the shared `1s` close timer once at the beginning of `Store::drop` so all close-time
    /// sync waits share a single `1s` wall-clock budget.
    pub(super) fn begin_close(&mut self) {
        let timeout = self.close_timeout();
        let _ = self
            .close_deadline
            .get_or_insert_with(|| Instant::now() + timeout);
    }

    #[inline]
    pub(super) fn has_close_time_remaining(&self) -> bool {
        !self.detach_on_drop && self.close_deadline.is_none_or(|d| Instant::now() < d)
    }

    /// Bounded synchronous-equivalent close retry within the remaining `1s` `close_deadline` when
    /// background sync returned `SyncFailed` while in-memory-only data remained. Never
    /// runs if close already timed out, and detaches the worker if `FlushFileBuffers` hangs past
    /// `close_deadline`.
    pub(super) fn try_sync_on_close_within_deadline(&mut self, file: &File, path: &Path) -> bool {
        if !self.has_close_time_remaining() {
            return false;
        }
        if self.worker.is_none() {
            return self.try_sync_on_close(file).is_ok();
        }
        let next_probe = {
            let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            let probe = guard
                .requested_epoch
                .max(guard.last_probed_disabled_epoch)
                .saturating_add(1);
            guard.requested_epoch = probe;
            guard.closing = true;
            guard.retry_at = None;
            self.shared.wake_worker.notify_all();
            probe
        };
        let timeout = self.close_timeout();
        let deadline = *self
            .close_deadline
            .get_or_insert_with(|| Instant::now() + timeout);
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let baseline_failed = guard.last_failed_epoch;
        loop {
            if guard.completed_epoch >= next_probe {
                return true;
            }
            if guard.last_failed_epoch >= next_probe || guard.last_failed_epoch > baseline_failed {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                self.detach_on_drop = true;
                #[cfg(test)]
                self.shared.detached.store(true, Ordering::Release);
                crate::diagnostics::warn(
                    "watch store sync close timeout",
                    format!(
                        "detaching hung watch sync worker after {:?}; path={}",
                        timeout,
                        crate::diagnostics::path(path)
                    ),
                );
                return false;
            }
            let (g, _) = self
                .shared
                .wake_done
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }

    /// Synchronous retry helper invoked only when no worker thread could be spawned.
    /// Respects test fault injection in `#[cfg(test)]`.
    fn try_sync_on_close(&self, file: &File) -> std::io::Result<()> {
        #[cfg(test)]
        {
            let fail_one = {
                let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                if guard.fail_remaining > 0 {
                    guard.fail_remaining -= 1;
                    true
                } else {
                    false
                }
            };
            if fail_one || self.shared.always_fail.load(Ordering::Acquire) {
                return Err(std::io::Error::other("injected close sync_data failure"));
            }
        }
        file.sync_data()
    }

    fn degrade_to_barrierless(&self, guard: &mut SyncState, epoch: u64, path: &Path, reason: &str) {
        let was_disabled = self.shared.barrier_disabled.swap(true, Ordering::AcqRel);
        if !was_disabled {
            #[cfg(test)]
            self.shared.degraded_logs.fetch_add(1, Ordering::AcqRel);
            crate::diagnostics::warn_with_detail(
                "watch store sync barrier unavailable",
                format!(
                    "disabling watch write barrier and falling back to page-cache reclamation; path={}",
                    crate::diagnostics::path(path)
                ),
                format!("; reason={reason}"),
            );
        }
        let done = guard.completed_epoch.max(guard.requested_epoch).max(epoch);
        guard.requested_epoch = done;
        self.shared.reclaim_epoch.fetch_max(done, Ordering::AcqRel);
        self.shared.wake_done.notify_all();
    }

    /// Schedules background `sync_data` up to `epoch` without ever blocking the caller thread.
    pub(super) fn request(&mut self, epoch: u64, file: &File, path: &Path) {
        if self.worker.is_none() && !self.detach_on_drop {
            match file.try_clone() {
                Ok(sync_file) => {
                    self.shared.worker_exited.store(false, Ordering::Release);
                    let shared = Arc::clone(&self.shared);
                    let path_owned = path.to_path_buf();
                    match thread::Builder::new()
                        .name("argus-watch-sync".into())
                        .spawn(move || worker_loop(sync_file, path_owned, shared))
                    {
                        Ok(handle) => {
                            self.worker = Some(handle);
                        }
                        Err(ref err) => {
                            self.shared.worker_exited.store(true, Ordering::Release);
                            let mut guard =
                                self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                            self.degrade_to_barrierless(
                                &mut guard,
                                epoch,
                                path,
                                &format!("spawn failed: {err}"),
                            );
                            return;
                        }
                    }
                }
                Err(ref err) => {
                    let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                    self.degrade_to_barrierless(
                        &mut guard,
                        epoch,
                        path,
                        &format!("handle clone failed: {err}"),
                    );
                    return;
                }
            }
        }

        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let is_new_epoch = epoch > guard.requested_epoch;
        if is_new_epoch {
            guard.requested_epoch = epoch;
        }
        if self.shared.barrier_disabled.load(Ordering::Acquire) {
            // Immediately unlock reclamation in barrierless mode, while still waking the worker
            // when a new epoch arrives after backoff so a recovered volume can re-enable the
            // write barrier.
            let target = guard.requested_epoch;
            self.shared
                .reclaim_epoch
                .fetch_max(target, Ordering::AcqRel);
            if is_new_epoch && guard.retry_at.is_none_or(|at| Instant::now() >= at) {
                self.shared.wake_worker.notify_one();
            }
            return;
        }
        // Wake the worker both for brand-new epochs and for re-requests of an uncompleted epoch
        // (for example, `scrub_expired_stale_wal_slots` re-requesting `epoch <= requested_epoch`).
        if is_new_epoch
            || (epoch > guard.completed_epoch
                && guard.retry_at.is_none_or(|at| Instant::now() >= at))
        {
            self.shared.wake_worker.notify_one();
        }
    }

    pub(super) fn force_advance_reclaim_epoch(&self, epoch: u64) {
        self.shared.reclaim_epoch.fetch_max(epoch, Ordering::AcqRel);
    }

    /// Bounded close wait (`<= 1s`): wakes the worker out of any retry backoff and
    /// waits up to `close_timeout()` for `completed_epoch >= requested_epoch`. If the worker is
    /// stuck inside `FlushFileBuffers`, marks `detach_on_drop = true` and returns `TimedOut`.
    pub(super) fn finish_pending_on_close(&mut self, path: &Path) -> CloseWaitOutcome {
        let timeout = self.close_timeout();
        let deadline = *self
            .close_deadline
            .get_or_insert_with(|| Instant::now() + timeout);
        if self.worker.is_none() {
            return if self.shared.barrier_disabled.load(Ordering::Acquire) {
                CloseWaitOutcome::SyncFailed
            } else {
                CloseWaitOutcome::Synced
            };
        }

        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let target = guard.requested_epoch;
        if guard.completed_epoch >= target {
            return CloseWaitOutcome::Synced;
        }
        let baseline_failed = guard.last_failed_epoch;
        guard.closing = true;
        guard.retry_at = None;
        self.shared.wake_worker.notify_all();

        loop {
            if guard.completed_epoch >= target {
                return CloseWaitOutcome::Synced;
            }
            if self.shared.barrier_disabled.load(Ordering::Acquire)
                || guard.last_failed_epoch > baseline_failed
            {
                return CloseWaitOutcome::SyncFailed;
            }
            let now = Instant::now();
            if now >= deadline {
                self.detach_on_drop = true;
                #[cfg(test)]
                self.shared.detached.store(true, Ordering::Release);
                crate::diagnostics::warn(
                    "watch store sync close timeout",
                    format!(
                        "detaching hung watch sync worker after {:?}; path={}",
                        timeout,
                        crate::diagnostics::path(path)
                    ),
                );
                return CloseWaitOutcome::TimedOut;
            }
            let (g, _) = self
                .shared
                .wake_done
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }

    #[cfg(test)]
    pub(super) fn wait_for_physical_sync_in_test(
        &mut self,
        needed_epoch: u64,
        file: &File,
        path: &Path,
    ) {
        self.request(needed_epoch, file, path);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while !guard.paused
            && !self.shared.barrier_disabled.load(Ordering::Acquire)
            && guard.completed_epoch < needed_epoch
        {
            let now = Instant::now();
            assert!(
                now < deadline,
                "timed out waiting for physical sync of epoch {needed_epoch} (completed={})",
                guard.completed_epoch
            );
            let (g, _) = self
                .shared
                .wake_done
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }

    #[cfg(test)]
    pub(super) fn wait_until_barrier_state_in_test(&self, expected_disabled: bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        while self.shared.barrier_disabled.load(Ordering::Acquire) != expected_disabled {
            let now = Instant::now();
            assert!(
                now < deadline,
                "timed out waiting for barrier_disabled == {expected_disabled}"
            );
            let (g, _) = self
                .shared
                .wake_done
                .wait_timeout(guard, Duration::from_millis(20).min(deadline - now))
                .unwrap_or_else(|e| e.into_inner());
            guard = g;
        }
    }

    #[cfg(test)]
    pub(super) fn set_paused_for_test(&self, paused: bool) {
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.paused = paused;
        if !paused {
            self.shared.wake_worker.notify_one();
        }
    }

    #[cfg(test)]
    pub(super) fn set_always_fail_for_test(&self, always_fail: bool) {
        self.shared
            .always_fail
            .store(always_fail, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn set_fail_next_calls_for_test(&self, count: u32) {
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.fail_remaining = count;
    }

    #[cfg(test)]
    pub(super) fn set_retry_base_ms_for_test(&self, ms: u64) {
        self.shared
            .retry_base_ms
            .store(ms.max(1), Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn set_close_timeout_for_test(&mut self, timeout: Duration) {
        self.close_timeout_override = Some(timeout);
    }

    #[cfg(test)]
    pub(super) fn set_custom_hook_for_test(&self, hook: Option<SyncBlockHook>) {
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.custom_hook = hook;
    }

    #[cfg(test)]
    pub(super) fn detached_probe_for_test(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let shared = Arc::clone(&self.shared);
        Arc::new(move || shared.detached.load(Ordering::Acquire))
    }

    #[cfg(test)]
    pub(super) fn set_sync_delay_ms_for_test(&self, delay_ms: u64) {
        self.shared
            .local_delay_ms
            .store(delay_ms, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn complete_pending_for_test(&mut self, file: &File) -> Result<u64, WatchError> {
        file.sync_data().map_err(|_| WatchError::Storage)?;
        let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
        let target = guard.requested_epoch;
        guard.completed_epoch = guard.completed_epoch.max(target);
        guard.consecutive_failures = 0;
        guard.retry_at = None;
        let done = guard.completed_epoch;
        self.shared.reclaim_epoch.fetch_max(done, Ordering::AcqRel);
        self.shared.wake_done.notify_all();
        Ok(done)
    }

    #[cfg(test)]
    pub(super) fn bg_sync_calls_for_test(&self) -> u64 {
        self.shared.bg_sync_calls.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn bg_sync_attempts_for_test(&self) -> u64 {
        self.shared.bg_sync_attempts.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn is_barrier_disabled_for_test(&self) -> bool {
        self.shared.barrier_disabled.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn degraded_logs_for_test(&self) -> u64 {
        self.shared.degraded_logs.load(Ordering::Acquire)
    }
}

impl Drop for WalSyncController {
    fn drop(&mut self) {
        self.shared.shutdown_flag.store(true, Ordering::Release);
        let Some(handle) = self.worker.take() else {
            return;
        };
        let timeout = self.close_timeout();
        let deadline = self
            .close_deadline
            .unwrap_or_else(|| Instant::now() + timeout);
        {
            let mut guard = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            guard.retry_at = None;
            #[cfg(test)]
            {
                guard.paused = false;
            }
            self.shared.wake_worker.notify_all();

            if !self.detach_on_drop {
                while !self.shared.worker_exited.load(Ordering::Acquire) {
                    let now = Instant::now();
                    if now >= deadline {
                        self.detach_on_drop = true;
                        #[cfg(test)]
                        self.shared.detached.store(true, Ordering::Release);
                        break;
                    }
                    let (g, _) = self
                        .shared
                        .wake_done
                        .wait_timeout(guard, deadline - now)
                        .unwrap_or_else(|e| e.into_inner());
                    guard = g;
                }
            }
        }
        // Only call `join()` once the worker has signaled exit; if `FlushFileBuffers` is hung
        // past `deadline`, drop `JoinHandle` to detach the OS thread without blocking.
        if !self.detach_on_drop && self.shared.worker_exited.load(Ordering::Acquire) {
            let _ = handle.join();
        }
    }
}

#[inline]
fn is_paused(state: &SyncState) -> bool {
    #[cfg(test)]
    {
        state.paused
    }
    #[cfg(not(test))]
    {
        let _ = state;
        false
    }
}

#[inline]
fn effective_sync_delay_ms(shared: &SyncShared) -> u64 {
    #[cfg(any(test, feature = "watch-bench"))]
    {
        current_bench_sync_delay_ms().max(shared.local_delay_ms.load(Ordering::Acquire))
    }
    #[cfg(not(any(test, feature = "watch-bench")))]
    {
        let _ = shared;
        0
    }
}

struct WorkerExitGuard<'a>(&'a SyncShared);
impl Drop for WorkerExitGuard<'_> {
    fn drop(&mut self) {
        // Under the lock the closing side waits with: between its look at
        // `worker_exited` and its wait, an unlocked store and notification
        // would be missed, and it would sleep until its deadline.
        let _state = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        self.0.worker_exited.store(true, Ordering::Release);
        self.0.wake_done.notify_all();
    }
}

fn run_sync_with_hooks(sync_file: &File, shared: &SyncShared) -> std::io::Result<()> {
    let delay_ms = effective_sync_delay_ms(shared);
    if delay_ms > 0 {
        let mut rem = delay_ms;
        while rem > 0 {
            if shared.shutdown_flag.load(Ordering::Acquire) {
                return Ok(());
            }
            if effective_sync_delay_ms(shared) == 0 {
                break;
            }
            let step = rem.min(10);
            thread::sleep(Duration::from_millis(step));
            rem -= step;
        }
    }
    #[cfg(test)]
    {
        let (fail_one, hook) = {
            let mut guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            let f = if guard.fail_remaining > 0 {
                guard.fail_remaining -= 1;
                true
            } else {
                false
            };
            (f, guard.custom_hook.clone())
        };
        if let Some(h) = hook {
            h()?;
        }
        if fail_one || shared.always_fail.load(Ordering::Acquire) {
            return Err(std::io::Error::other("injected sync_data failure"));
        }
    }
    sync_file.sync_data()
}

fn worker_loop(sync_file: File, path: PathBuf, shared: Arc<SyncShared>) {
    let _exit_guard = WorkerExitGuard(&shared);
    loop {
        let target = {
            let mut guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if guard.shutdown {
                    return;
                }
                let disabled = shared.barrier_disabled.load(Ordering::Acquire);
                let has_work = if disabled {
                    // When degraded, reclamation is already unblocked; only probe `sync_data`
                    // when a newer epoch arrives so idle stores consume 0% CPU while active
                    // stores can re-enable the barrier once the volume recovers.
                    guard.requested_epoch > guard.last_probed_disabled_epoch
                } else {
                    guard.requested_epoch > guard.completed_epoch
                };
                if !has_work || is_paused(&guard) {
                    guard = shared
                        .wake_worker
                        .wait(guard)
                        .unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                if let Some(deadline) = guard.retry_at {
                    let now = Instant::now();
                    if now < deadline {
                        let (g, _) = shared
                            .wake_worker
                            .wait_timeout(guard, deadline - now)
                            .unwrap_or_else(|e| e.into_inner());
                        guard = g;
                        continue;
                    }
                    guard.retry_at = None;
                }
                break guard.requested_epoch;
            }
        };

        #[cfg(test)]
        shared.bg_sync_attempts.fetch_add(1, Ordering::AcqRel);

        let res = run_sync_with_hooks(&sync_file, &shared);
        if shared.shutdown_flag.load(Ordering::Acquire) && effective_sync_delay_ms(&shared) > 0 {
            break;
        }

        #[cfg(test)]
        if res.is_ok() {
            shared.bg_sync_calls.fetch_add(1, Ordering::AcqRel);
        }

        let mut guard = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        match res {
            Ok(()) => {
                guard.consecutive_failures = 0;
                guard.retry_at = None;
                if target > guard.completed_epoch {
                    guard.completed_epoch = target;
                    shared.reclaim_epoch.fetch_max(target, Ordering::AcqRel);
                }
                // Re-enable the write barrier if it had previously been disabled by consecutive
                // failures and a subsequent sync succeeded.
                let _ = shared.barrier_disabled.swap(false, Ordering::AcqRel);
                shared.wake_done.notify_all();
            }
            Err(ref err) => {
                guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
                guard.last_failed_epoch = guard.last_failed_epoch.max(target);
                let base_ms = shared.retry_base_ms.load(Ordering::Acquire).max(1);
                let shift = (guard.consecutive_failures - 1).min(5);
                let backoff_ms = (base_ms << shift).min(2_000);
                if !guard.closing {
                    guard.retry_at = Some(Instant::now() + Duration::from_millis(backoff_ms));
                }

                if is_permanent_sync_error(err)
                    || guard.consecutive_failures >= MAX_TRANSIENT_SYNC_FAILURES
                {
                    let was_disabled = shared.barrier_disabled.swap(true, Ordering::AcqRel);
                    if !was_disabled {
                        #[cfg(test)]
                        shared.degraded_logs.fetch_add(1, Ordering::AcqRel);
                        crate::diagnostics::warn_with_detail(
                            "watch store sync barrier unavailable",
                            format!(
                                "disabling watch write barrier and falling back to page-cache reclamation; path={}",
                                crate::diagnostics::path(&path)
                            ),
                            format!(
                                "; consecutive_failures={}; err={err}",
                                guard.consecutive_failures
                            ),
                        );
                    }
                    let done = guard.completed_epoch.max(guard.requested_epoch).max(target);
                    guard.last_probed_disabled_epoch = done;
                    shared.reclaim_epoch.fetch_max(done, Ordering::AcqRel);
                    shared.wake_done.notify_all();
                    continue;
                }
                crate::diagnostics::file_failure("watch store background sync", &path, err);
                shared.wake_done.notify_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{WalSyncController, WorkerExitGuard};
    use std::{
        sync::{Arc, atomic::Ordering, mpsc},
        time::Duration,
    };

    /// The closing side reads `worker_exited` and begins its wait without
    /// letting go of the lock: the worker cannot say in between that it ends.
    #[test]
    fn the_worker_says_that_it_ends_only_under_the_lock_the_closing_side_waits_with() {
        let shared = Arc::clone(&WalSyncController::new().shared);
        shared.worker_exited.store(false, Ordering::Release);
        let (ended, end) = mpsc::channel();
        let state = shared.state.lock().unwrap();
        let worker = std::thread::spawn({
            let shared = Arc::clone(&shared);
            move || {
                drop(WorkerExitGuard(&shared));
                ended.send(()).unwrap();
            }
        });
        // Without the lock the worker is done here at once.
        assert_eq!(
            end.recv_timeout(Duration::from_millis(200)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        assert!(!shared.worker_exited.load(Ordering::Acquire));
        let (state, wait) = shared
            .wake_done
            .wait_timeout_while(state, Duration::from_secs(60), |_| {
                !shared.worker_exited.load(Ordering::Acquire)
            })
            .unwrap();
        assert!(!wait.timed_out(), "its notification ends the wait");
        drop(state);
        worker.join().unwrap();
    }
}
