use super::publication::{PUBLICATION, directory_lease, remove_if_exists, remove_sidecars};
use super::*;

pub(super) fn today() -> i64 {
    unix_ms().div_euclid(DAY_MS)
}

/// Retention includes observation storage in the byte budget. Only complete
/// day groups are eviction candidates. Temporary merge outputs are recoverable.
pub fn maintain(dir: &Path, options: HistoryOptions, active_day: i64) -> io::Result<()> {
    maintain_at(dir, options, today(), active_day, || false)
}

pub fn maintain_at(
    dir: &Path,
    options: HistoryOptions,
    today: i64,
    active: i64,
    cancelled: impl Fn() -> bool,
) -> io::Result<()> {
    sweep_index_cache();
    let mut groups = BTreeMap::<i64, Vec<(PathBuf, u64)>>::new();
    let _lease = match directory_lease(dir) {
        Ok(lease) => lease,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if let Err(e) = super::watch::WatchRecorder::prune_saved(dir) {
        crate::diagnostics::file_failure(
            "observation retention",
            &dir.join(super::watch::FILE_NAME),
            &e,
        );
    }
    let age = match options.detail {
        HistoryDetail::Full => None,
        HistoryDetail::Minute7 => Some(7),
        HistoryDetail::Minute30 => Some(30),
    };
    let mut candidates = Vec::new();
    // Reclaim unpublished output and superseded sidecars before accounting.
    // A crash must not make an otherwise in-budget day an eviction candidate.
    for day in days(dir) {
        if cancelled() {
            return Ok(());
        }
        if day == active || day >= today.saturating_sub(1) {
            continue;
        }
        let path = day_path(dir, day);
        remove_if_exists(&path.with_extension("merge-tmp"))?;
        match minute::is_merged(&path) {
            Ok(true) => remove_sidecars(&path)?,
            Ok(false)
                if age.is_some_and(|n| day < today.saturating_sub(n))
                    && minute::is_current(&path) =>
            {
                candidates.push(day)
            }
            Ok(false) => (),
            Err(e) => crate::diagnostics::file_failure("history minute recovery", &path, &e),
        }
    }
    let entries = fs::read_dir(dir)?;
    let mut size = super::watch::WatchRecorder::storage_bytes(dir);
    for entry in entries {
        let entry = entry?;
        if let Some(day) = owned_day(&entry.file_name())
            && entry.file_type()?.is_file()
        {
            let len = entry.metadata()?.len();
            size = size.saturating_add(len);
            groups.entry(day).or_default().push((entry.path(), len));
        }
    }
    for (&day, files) in &groups {
        if cancelled() {
            return Ok(());
        }
        if day == active || day == today {
            continue;
        }
        let expired = options
            .limit
            .days
            .is_some_and(|n| day <= today.saturating_sub(i64::from(n)));
        if expired || options.limit.bytes.is_some_and(|limit| size > limit) {
            let _publish = PUBLICATION.write().unwrap_or_else(|e| e.into_inner());
            // Remove the primary first. A live writer denies deletion of its primary.
            let primary = day_path(dir, day);
            let ordered = files
                .iter()
                .filter(|f| f.0 == primary)
                .chain(files.iter().filter(|f| f.0 != primary));
            for (file, len) in ordered {
                fs::remove_file(file)?;
                size = size.saturating_sub(*len);
            }
            forget(dir);
        }
    }
    let candidates: Vec<_> = candidates
        .into_iter()
        .map(|d| (d, day_path(dir, d)))
        .collect();
    Unmergeable::keep_only(dir, candidates.iter().map(|(_, path)| path));
    for (day, path) in candidates {
        if cancelled() {
            return Ok(());
        }
        let source = match fs::metadata(&path) {
            Ok(meta) => Unmergeable::new(path, &meta),
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if source.known() {
            continue;
        }
        #[cfg(test)]
        MERGE_ATTEMPTS.with(|n| n.set(n.get() + 1));
        if let Err(e) = minute::merge(dir, day, options.recording.processes) {
            crate::diagnostics::file_failure("history minute merge", &source.path, &e);
            if e.kind() == io::ErrorKind::InvalidData {
                source.remember();
            }
        }
    }
    Ok(())
}

/// A raw day whose merge found its records invalid, with the primary's length
/// and modification time then. Unchanged, it fails the same way again, so later
/// runs in this process skip it rather than read it in full each time; it stays
/// readable and retention removes it in time. Failures of another kind, such as
/// a sharing violation, are tried again.
#[derive(PartialEq)]
struct Unmergeable {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

static UNMERGEABLE: Mutex<Vec<Unmergeable>> = Mutex::new(Vec::new());

impl Unmergeable {
    fn new(path: PathBuf, meta: &fs::Metadata) -> Self {
        Self {
            path,
            len: meta.len(),
            modified: meta.modified().ok(),
        }
    }
    fn known(&self) -> bool {
        UNMERGEABLE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(self)
    }
    fn remember(self) {
        UNMERGEABLE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(self);
    }
    /// Forgets the days of `dir` that are no longer merge candidates.
    fn keep_only<'a>(dir: &Path, candidates: impl Iterator<Item = &'a PathBuf> + Clone) {
        UNMERGEABLE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|day| {
                day.path.parent() != Some(dir) || candidates.clone().any(|p| *p == day.path)
            });
    }
}

#[cfg(test)]
thread_local! {
    /// Merges `maintain_at` started on this thread.
    pub(super) static MERGE_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
