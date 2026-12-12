//! Test controls of the day writer: close budgets, backlog caps, gates that hold the background
//! worker at chosen points, and injected write failures. Tests order the worker against the
//! sampler with these instead of with timing.
use super::*;

/// Tests wait this long for a close unless they set their own budget: with the production
/// budget a loaded machine detaches workers at random, and a test that reads or deletes the
/// folder right after the close races them. Tests of giving up hold the worker with a gate and
/// set a short budget.
const TEST_CLOSE_WAIT_DEFAULT: Duration = Duration::from_secs(60);

/// Tests feed samples back to back, faster than the worker creates the `.tail` the next frame
/// needs; there the sampler waits for that file (up to this long) so what reaches disk does not
/// depend on scheduling. Production never waits: the frame stays in memory until the next one.
const TEST_TAIL_PREPARE_WAIT: Duration = Duration::from_secs(60);

thread_local! {
    static TEST_CLOSE_WAIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

/// Replaces the close budget on this thread (`None`: the test default).
pub(in crate::history) fn set_close_wait_for_test(wait: Option<Duration>) {
    TEST_CLOSE_WAIT.with(|c| c.set(wait));
}

pub(super) fn close_wait() -> Duration {
    TEST_CLOSE_WAIT
        .with(std::cell::Cell::get)
        .unwrap_or(TEST_CLOSE_WAIT_DEFAULT)
}

static TEST_TAIL_NO_WAIT: LazyLock<Mutex<Vec<PathBuf>>> = LazyLock::new(Default::default);

/// Makes the sampler of the day `hist` behave as in production while the worker is still
/// creating its `.tail`: packets wait in `tail_backlog` instead of the sampler waiting for the
/// file (`TEST_TAIL_PREPARE_WAIT`).
pub(in crate::history) fn set_test_tail_no_wait(hist: PathBuf) {
    lock(&TEST_TAIL_NO_WAIT).push(hist);
}

/// Waits (within `TEST_TAIL_PREPARE_WAIT`) until the worker has finished creating the standby
/// file of `slot`, unless the day of `hist` asked not to (`set_test_tail_no_wait`).
pub(super) fn wait_while_preparing<'a>(
    mut slot: MutexGuard<'a, TailGenSlot>,
    ready: &Condvar,
    hist: &Path,
) -> MutexGuard<'a, TailGenSlot> {
    if !slot.preparing || lock(&TEST_TAIL_NO_WAIT).iter().any(|p| p == hist) {
        return slot;
    }
    let deadline = Instant::now() + TEST_TAIL_PREPARE_WAIT;
    while slot.preparing {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        slot = ready
            .wait_timeout(slot, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    slot
}

static TEST_PENDING_CAPS: LazyLock<Mutex<HashMap<PathBuf, (usize, usize)>>> =
    LazyLock::new(Default::default);

/// Lowers the backlog caps (`heap bytes`, `tail raw bytes`) for days recorded into `dir`.
pub(in crate::history) fn set_test_pending_caps(dir: &Path, bytes: usize, tail_raw: usize) {
    lock(&TEST_PENDING_CAPS).insert(dir.to_path_buf(), (bytes, tail_raw));
}

pub(super) fn pending_caps(dir: &Path) -> Option<(usize, usize)> {
    lock(&TEST_PENDING_CAPS).get(dir).copied()
}

/// Where the background worker can be held by a test gate.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::history) enum GatePoint {
    /// Before a chunk is sealed (also the final chunk of a close).
    Seal,
    /// Before a degraded-mode frame is written.
    Degraded,
    /// Before a close without a final chunk.
    Close,
    /// After a standby `.tail` was created, before it is offered to the sampler.
    Standby,
}

#[derive(Default)]
struct GateState {
    open: bool,
    entered: usize,
}

type Gate = Arc<(Mutex<GateState>, Condvar)>;

static TEST_BG_GATES: LazyLock<Mutex<HashMap<(PathBuf, GatePoint), Gate>>> =
    LazyLock::new(Default::default);

/// Holds the background worker of the day `path` at `point` until the gate opens (or drops),
/// so tests can order the worker against the sampler without timing.
pub(in crate::history) struct TestBgGate {
    key: (PathBuf, GatePoint),
    gate: Gate,
}

pub(in crate::history) fn set_test_bg_gate(path: PathBuf, point: GatePoint) -> TestBgGate {
    let gate: Gate = Arc::default();
    let key = (path, point);
    lock(&TEST_BG_GATES).insert(key.clone(), gate.clone());
    TestBgGate { key, gate }
}

impl TestBgGate {
    /// Waits until the worker has reached this gate `n` times in total.
    pub(in crate::history) fn wait_entered(&self, n: usize) {
        let (m, cv) = &*self.gate;
        let mut g = lock(m);
        let deadline = Instant::now() + Duration::from_secs(60);
        while g.entered < n {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(!left.is_zero(), "background worker never reached the gate");
            g = cv
                .wait_timeout(g, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    pub(in crate::history) fn open(&self) {
        let (m, cv) = &*self.gate;
        lock(m).open = true;
        cv.notify_all();
    }

    /// Opens the gate after `limit` if the test has not opened it by then, so a sampler that
    /// wrongly waits for the held worker fails the test (`GateWatchdog::fired`) instead of
    /// hanging it. The limit is a safety net, not a timing assertion.
    pub(in crate::history) fn watchdog(&self, limit: Duration) -> GateWatchdog {
        let gate = self.gate.clone();
        let fired = Arc::new(AtomicBool::new(false));
        let flag = fired.clone();
        std::thread::spawn(move || {
            let (m, cv) = &*gate;
            let deadline = Instant::now() + limit;
            let mut g = lock(m);
            while !g.open {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    flag.store(true, Ordering::Release);
                    g.open = true;
                    cv.notify_all();
                    break;
                }
                g = cv
                    .wait_timeout(g, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        });
        GateWatchdog { fired }
    }
}

impl Drop for TestBgGate {
    fn drop(&mut self) {
        let mut gates = lock(&TEST_BG_GATES);
        // A later gate at the same point replaced this one; leave it.
        if gates
            .get(&self.key)
            .is_some_and(|g| Arc::ptr_eq(g, &self.gate))
        {
            gates.remove(&self.key);
        }
        drop(gates);
        self.open();
    }
}

pub(in crate::history) struct GateWatchdog {
    fired: Arc<AtomicBool>,
}

impl GateWatchdog {
    /// The gate had to be forced open: something waited for the held worker.
    pub(in crate::history) fn fired(&self) -> bool {
        self.fired.load(Ordering::Acquire)
    }
}

/// Holds the worker of the day `path` while a gate at `point` is closed.
pub(super) fn test_bg_gate(path: &Path, point: GatePoint) {
    let gate = lock(&TEST_BG_GATES)
        .get(&(path.to_path_buf(), point))
        .cloned();
    if let Some(gate) = gate {
        let (m, cv) = &*gate;
        let mut g = lock(m);
        g.entered += 1;
        cv.notify_all();
        while !g.open {
            g = cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

static TEST_FAIL_HIST_WRITES: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(Default::default);

static TEST_FAIL_PROC_WRITES: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(Default::default);

/// Makes the next `count` frame writes to the `.hist` at `path` fail.
pub(in crate::history) fn fail_test_hist_writes(path: PathBuf, count: usize) {
    lock(&TEST_FAIL_HIST_WRITES).insert(path, count);
}

/// Makes the next `count` sealed process blobs written to the `.proc` at `path` fail
/// part-way: after their first piece reached the file.
pub(in crate::history) fn fail_test_proc_writes(path: PathBuf, count: usize) {
    lock(&TEST_FAIL_PROC_WRITES).insert(path, count);
}

type BeforeRecordingChange = Box<dyn FnOnce() + Send>;

static TEST_BEFORE_RECORDING_CHANGE: LazyLock<Mutex<HashMap<PathBuf, BeforeRecordingChange>>> =
    LazyLock::new(Default::default);

/// Runs `before` once when the recording settings of the day `hist` change, before the change
/// learns what the worker met, then lets the worker run everything queued: a test releases a
/// held worker there, so that its failure arrives after the last frame and before the change.
pub(in crate::history) fn set_test_before_recording_change(
    hist: PathBuf,
    before: impl FnOnce() + Send + 'static,
) {
    lock(&TEST_BEFORE_RECORDING_CHANGE).insert(hist, Box::new(before));
}

pub(super) fn run_test_before_recording_change(day: &V5DayWriter) {
    let before = lock(&TEST_BEFORE_RECORDING_CHANGE).remove(&day.hist_path);
    if let Some(before) = before {
        before();
        if let V5Backend::Async { worker, .. } = &day.backend {
            worker.wait_idle();
        }
    }
}

static TEST_FAIL_TAIL_WRITES: LazyLock<Mutex<HashMap<PathBuf, usize>>> =
    LazyLock::new(Default::default);

/// Makes one `.tail` write of the day `hist` fail as it does at the file's size limit (nothing
/// written, nothing kept for the file), once `after` more packets have been written or kept.
pub(in crate::history) fn fail_test_tail_write(hist: PathBuf, after: usize) {
    lock(&TEST_FAIL_TAIL_WRITES).insert(hist, after);
}

/// Whether the failure `fail_test_tail_write` set for the day `hist` has not happened yet.
pub(in crate::history) fn test_tail_write_failure_pending(hist: &Path) -> bool {
    lock(&TEST_FAIL_TAIL_WRITES).contains_key(hist)
}

pub(super) fn take_test_tail_write_failure(hist: &Path) -> bool {
    let mut failures = lock(&TEST_FAIL_TAIL_WRITES);
    match failures.get_mut(hist) {
        Some(0) => {
            failures.remove(hist);
            true
        }
        Some(n) => {
            *n -= 1;
            false
        }
        None => false,
    }
}

pub(super) fn take_test_hist_write_failure(path: &Path) -> bool {
    take_test_write_failure(&TEST_FAIL_HIST_WRITES, path)
}

pub(super) fn take_test_proc_write_failure(path: &Path) -> bool {
    take_test_write_failure(&TEST_FAIL_PROC_WRITES, path)
}

fn take_test_write_failure(failures: &Mutex<HashMap<PathBuf, usize>>, path: &Path) -> bool {
    match lock(failures).get_mut(path) {
        Some(n) if *n > 0 => {
            *n -= 1;
            true
        }
        _ => false,
    }
}
