//! Whether the records reach their folder, for the interface to say so. A
//! folder the recorder cannot write leaves the history empty, and before
//! this the log was the only trace of it (GitHub issue 327).

use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Why the recorder does not get its records into its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WriteFailure {
    /// Access is denied, or the medium is read-only.
    Denied,
    /// The volume is full.
    Full,
    /// Anything else: the log has the error.
    Other,
}

impl WriteFailure {
    pub(super) fn of(error: &io::Error) -> Self {
        use io::ErrorKind as Kind;
        match error.kind() {
            Kind::PermissionDenied | Kind::ReadOnlyFilesystem => Self::Denied,
            Kind::StorageFull | Kind::QuotaExceeded => Self::Full,
            _ => Self::Other,
        }
    }
}

/// The folders whose recorder is failing, each with the failure and the
/// count `BEGUN` reached when it started.
static FAILING: LazyLock<Mutex<HashMap<PathBuf, (u64, WriteFailure)>>> =
    LazyLock::new(Default::default);
/// How many times a recorder has started failing: read on every sample,
/// so it is kept apart from the lock.
static BEGUN: AtomicU64 = AtomicU64::new(0);
/// How many times what `write_failure` says has changed: a failure begun,
/// its cause changed or the failure over.
static CHANGED: AtomicU64 = AtomicU64::new(0);

fn failing() -> std::sync::MutexGuard<'static, HashMap<PathBuf, (u64, WriteFailure)>> {
    FAILING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The recorder of `dir` keeps failing; a failure already told only changes
/// its kind.
pub(super) fn failed(dir: &Path, failure: WriteFailure) {
    let mut failing = failing();
    if let Some(told) = failing.get_mut(dir) {
        if told.1 != failure {
            told.1 = failure;
            CHANGED.fetch_add(1, Ordering::AcqRel);
        }
        return;
    }
    let begun = BEGUN.fetch_add(1, Ordering::AcqRel) + 1;
    failing.insert(dir.to_path_buf(), (begun, failure));
    CHANGED.fetch_add(1, Ordering::AcqRel);
}

/// The recorder of `dir` wrote again, cleared its records or stopped.
pub(super) fn cleared(dir: &Path) {
    if failing().remove(dir).is_some() {
        CHANGED.fetch_add(1, Ordering::AcqRel);
    }
}

/// Why the recorder of `dir` does not save its records, while that lasts.
pub fn write_failure(dir: &Path) -> Option<WriteFailure> {
    failing().get(dir).map(|&(_, failure)| failure)
}

/// How many times a recorder has started failing in this process: a change
/// tells that one more has (`latest_write_failure`).
pub fn write_failures_begun() -> u64 {
    BEGUN.load(Ordering::Acquire)
}

/// How many times what `write_failure` says has changed in this process,
/// recoveries included: a change asks to read it again.
pub fn write_failures_changed() -> u64 {
    CHANGED.load(Ordering::Acquire)
}

/// The failure that started last, while it lasts.
pub fn latest_write_failure() -> Option<WriteFailure> {
    failing()
        .values()
        .max_by_key(|&&(begun, _)| begun)
        .map(|&(_, failure)| failure)
}
