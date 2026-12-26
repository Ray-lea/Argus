//! Native preferences keep stable preference keys and preserve unrecognized data.
//!
//! Values change in memory at once; a background thread writes them through an
//! injected [`PreferenceStore`], so a preference set from the interface (the
//! page, a sort, a pane width) never waits for disk on the UI thread. Writes
//! keep their order, and the queue is drained before the application quits
//! (`flush`). Each write's outcome goes back through an `std::sync::mpsc`
//! channel (`outcomes`), which says when saving starts to fail. The changes
//! of a write that failed go first in the store's next write.
//!
//! A preference is saved only when chosen, so one never chosen follows a
//! changed default with no migration. Saved values that have to change with
//! an update go through `MIGRATIONS`, once per profile.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

/// How many of `MIGRATIONS` have run on this profile.
const MIGRATED: &str = "migrations";

type Change = (String, Option<Value>);
type Migration = fn(&BTreeMap<String, Value>) -> Vec<Change>;

/// Persistence port for loading, validating, and applying preference batches.
pub trait PreferenceStore: Send + Sync + 'static {
    fn load(&self) -> io::Result<BTreeMap<String, Value>>;
    fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()>;
    fn valid_key(&self, key: &str) -> bool {
        !key.is_empty() && key.len() <= 1024
    }
}

/// Steps that bring preferences an earlier version saved up to date, in
/// order; each runs once per profile, and the count that ran is saved
/// (`MIGRATED`), so a value chosen afterwards stays. They are for saved
/// values that must change as well: a choice that lost its meaning, or a
/// value an earlier version saved but never restored. Only append: a step's
/// place is its number.
const MIGRATIONS: [Migration; 2] = [
    // Retired with the profiles it served (0.5.0 and earlier). The place
    // stays: later profiles count it among the steps that have run.
    |_| Vec::new(),
    // Releases up to 0.9.1 folded the details pane's tips under their
    // heading; they now show until closed for good. Folded tips were tips
    // the user no longer needed.
    |values| {
        let mut changes = vec![("overviewTipsExpanded".into(), None)];
        if values.get("overviewTipsExpanded") == Some(&Value::Bool(false)) {
            changes.push(("overviewTipsDismissed".into(), Some(Value::Bool(true))));
        }
        changes
    },
];

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub struct Prefs {
    writer: Sender<Job>,
    store: Arc<dyn PreferenceStore>,
    values: BTreeMap<String, Value>,
    report_id: u64,
    report: Sender<bool>,
    outcomes: Option<Receiver<bool>>,
    failing: bool,
}

impl Prefs {
    pub fn with_store(store: Arc<dyn PreferenceStore>) -> Self {
        let values = store.load().unwrap_or_default();
        let (report, outcomes) = mpsc::channel();
        Self {
            writer: writer().clone(),
            store,
            values,
            report_id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            report,
            outcomes: Some(outcomes),
            failing: false,
        }
    }

    pub fn get<T: serde::de::DeserializeOwned>(&self, key: &str, fallback: T) -> T {
        self.values
            .get(key)
            .and_then(|v| T::deserialize(v).ok())
            .unwrap_or(fallback)
    }

    /// Current in-memory preference entries, including `migrations`.
    pub fn values(&self) -> &BTreeMap<String, Value> {
        &self.values
    }

    /// Replaces every preference in memory and queues an atomic store
    /// replacement on the background writer thread, returning a channel that
    /// receives the write outcome. Invalid keys are dropped.
    pub fn replace(&mut self, mut values: BTreeMap<String, Value>) -> Receiver<io::Result<()>> {
        values.retain(|key, _| self.store.valid_key(key));
        self.values.clone_from(&values);
        let (tx, rx) = mpsc::sync_channel(1);
        if self
            .writer
            .send(Job::Replace(self.store.clone(), values, tx))
            .is_err()
        {
            let (failed_tx, failed_rx) = mpsc::sync_channel(1);
            let _ = failed_tx.send(Err(io::Error::other("preference writer unavailable")));
            return failed_rx;
        }
        rx
    }

    /// Restores the in-memory map without writing to the store (used when a
    /// `replace` failed on disk, leaving the store unchanged).
    pub fn restore_in_memory(&mut self, values: BTreeMap<String, Value>) {
        self.values = values;
    }

    /// Runs the steps of `MIGRATIONS` this profile has not run yet: on the
    /// values read at the start now, and on the store by the count it holds
    /// when they are written (`Job::Migrate`).
    pub fn migrate(&mut self) {
        if run_steps(&mut self.values).is_empty() {
            return;
        }
        let _ = self.writer.send(Job::Migrate(
            self.store.clone(),
            self.report_id,
            self.report.clone(),
        ));
    }

    pub fn set(&mut self, key: &str, value: impl serde::Serialize) {
        let Ok(value) = serde_json::to_value(value) else {
            return;
        };
        if !self.store.valid_key(key) {
            log::warn!("native preference key rejected");
            return;
        }
        self.values.insert(key.into(), value.clone());
        self.write(vec![(key.into(), Some(value))]);
    }

    fn write(&self, changes: Vec<Change>) {
        let _ = self.writer.send(Job::Set(
            self.store.clone(),
            changes,
            self.report_id,
            self.report.clone(),
        ));
    }

    /// The writer's outcomes, for the interface to take once: true for each
    /// write that reached the store, false for each that failed.
    pub fn outcomes(&mut self) -> Option<Receiver<bool>> {
        self.outcomes.take()
    }

    /// Notes a write's outcome. True when saving has just started to fail: the
    /// notice shows once, and again only after a write has succeeded meanwhile.
    pub fn record(&mut self, saved: bool) -> bool {
        let started = !saved && !self.failing;
        self.failing = !saved;
        started
    }
}

/// Runs on `values` the steps of `MIGRATIONS` they have yet to record, and
/// records them: the changes made, none when every step has run (a newer
/// version's count included).
fn run_steps(values: &mut BTreeMap<String, Value>) -> Vec<Change> {
    let done = values
        .get(MIGRATED)
        .and_then(|count| serde_json::from_value::<usize>(count.clone()).ok())
        .unwrap_or(0);
    if done >= MIGRATIONS.len() {
        return Vec::new();
    }
    let mut changes = Vec::new();
    for step in &MIGRATIONS[done..] {
        for (key, value) in step(values) {
            match &value {
                Some(v) => values.insert(key.clone(), v.clone()),
                None => values.remove(&key),
            };
            changes.push((key, value));
        }
    }
    let count = Value::from(MIGRATIONS.len());
    values.insert(MIGRATED.into(), count.clone());
    changes.push((MIGRATED.into(), Some(count)));
    changes
}

type ReplaceOutcome = mpsc::SyncSender<io::Result<()>>;

enum Job {
    /// A value to store, or none to remove the key.
    Set(Arc<dyn PreferenceStore>, Vec<Change>, u64, Sender<bool>),
    /// Replaces all stored preference entries with the given map, removing any
    /// keys absent from it, and reports the outcome directly to the caller.
    Replace(
        Arc<dyn PreferenceStore>,
        BTreeMap<String, Value>,
        ReplaceOutcome,
    ),
    /// The steps of `MIGRATIONS` the store has yet to record, decided by the
    /// count it holds when written: what was read at the start may be
    /// nothing (the read failed), or out of date by then.
    Migrate(Arc<dyn PreferenceStore>, u64, Sender<bool>),
    Flush(mpsc::SyncSender<()>),
}

/// A store's pending changes and who to tell how writing them went.
struct Batch {
    store: Arc<dyn PreferenceStore>,
    /// Steps of `MIGRATIONS` may be due (`Job::Migrate`): they go first,
    /// ahead of the changes chosen since the start.
    migrate: bool,
    /// Whole-map replacement queued by `Job::Replace`, superseding any earlier
    /// changes or migrations for this store.
    replace: Option<(BTreeMap<String, Value>, Vec<ReplaceOutcome>)>,
    entries: Vec<Change>,
    reports: Vec<(u64, Sender<bool>)>,
}

/// What a store failed to write: whether steps were due, and the last
/// change to each key.
struct Unsaved {
    store: Arc<dyn PreferenceStore>,
    migrate: bool,
    entries: BTreeMap<String, Option<Value>>,
}

/// Writes a batch to its store, the steps of `MIGRATIONS` it has yet to
/// record first, read from the store as it is now. A batch left with
/// nothing to write (its steps found recorded already, and no change
/// chosen) leaves the store as it is.
fn write_batch(store: &dyn PreferenceStore, migrate: bool, entries: &[Change]) -> io::Result<()> {
    let mut changes = Vec::new();
    if migrate {
        changes = run_steps(&mut store.load()?);
    }
    changes.extend_from_slice(entries);
    if changes.is_empty() {
        return Ok(());
    }
    store.apply(changes)
}

fn replace_batch(
    store: &dyn PreferenceStore,
    mut target: BTreeMap<String, Value>,
    after: &[Change],
) -> io::Result<()> {
    for (key, value) in after {
        match value {
            Some(v) => {
                target.insert(key.clone(), v.clone());
            }
            None => {
                target.remove(key);
            }
        }
    }
    let existing = store.load()?;
    let mut changes: Vec<Change> = existing
        .keys()
        .filter(|key| !target.contains_key(*key))
        .map(|key| (key.clone(), None))
        .collect();
    changes.extend(target.into_iter().map(|(key, value)| (key, Some(value))));
    store.apply(changes)
}

fn clone_io_result(result: &io::Result<()>) -> io::Result<()> {
    match result {
        Ok(()) => Ok(()),
        Err(error) => Err(match error.raw_os_error() {
            Some(code) => io::Error::from_raw_os_error(code),
            None => io::Error::new(error.kind(), error.to_string()),
        }),
    }
}

/// The preference writer: each wake-up takes every queued change and writes
/// each store once.
///
/// A write that fails is kept, the last change to each key, and goes first
/// in the store's next write. Dropped, a migration that failed to be saved
/// would leave its steps to run again at the next start, after values chosen
/// since were saved, and remove those. A migration kept is decided again by
/// the count the store holds then.
fn writer() -> &'static Sender<Job> {
    static WRITER: OnceLock<Sender<Job>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("argus-preferences".into())
            .spawn(move || {
                let mut unsaved: Vec<Unsaved> = Vec::new();
                while let Ok(job) = receiver.recv() {
                    let mut batches: Vec<Batch> = Vec::new();
                    let mut flushed = Vec::new();
                    for job in std::iter::once(job).chain(receiver.try_iter()) {
                        let store_ref = match &job {
                            Job::Set(store, ..)
                            | Job::Replace(store, ..)
                            | Job::Migrate(store, ..) => store,
                            Job::Flush(done) => {
                                flushed.push(done.clone());
                                continue;
                            }
                        };
                        let index = match batches
                            .iter()
                            .position(|batch| Arc::ptr_eq(&batch.store, store_ref))
                        {
                            Some(index) => index,
                            None => {
                                let kept = unsaved
                                    .iter()
                                    .position(|kept| Arc::ptr_eq(&kept.store, store_ref))
                                    .map(|index| unsaved.swap_remove(index));
                                batches.push(Batch {
                                    store: store_ref.clone(),
                                    migrate: kept.as_ref().is_some_and(|kept| kept.migrate),
                                    replace: None,
                                    entries: kept
                                        .map(|kept| kept.entries.into_iter().collect())
                                        .unwrap_or_default(),
                                    reports: Vec::new(),
                                });
                                batches.len() - 1
                            }
                        };
                        let batch = &mut batches[index];
                        match job {
                            Job::Set(_, changes, report_id, report) => {
                                batch.entries.extend(changes);
                                if !batch.reports.iter().any(|(id, _)| *id == report_id) {
                                    batch.reports.push((report_id, report));
                                }
                            }
                            Job::Replace(_, values, reply) => {
                                batch.migrate = false;
                                batch.entries.clear();
                                match &mut batch.replace {
                                    Some((target, replies)) => {
                                        *target = values;
                                        replies.push(reply);
                                    }
                                    None => {
                                        batch.replace = Some((values, vec![reply]));
                                    }
                                }
                            }
                            Job::Migrate(_, report_id, report) => {
                                if batch.replace.is_none() {
                                    batch.migrate = true;
                                }
                                if !batch.reports.iter().any(|(id, _)| *id == report_id) {
                                    batch.reports.push((report_id, report));
                                }
                            }
                            Job::Flush(_) => {}
                        }
                    }
                    for Batch {
                        store,
                        migrate,
                        replace,
                        entries,
                        reports,
                    } in batches
                    {
                        if let Some((target, replies)) = replace {
                            let result = replace_batch(store.as_ref(), target, &entries);
                            if let Err(error) = &result {
                                log::warn!(
                                    "native preferences replace failed: {}",
                                    argus_core::diagnostics::failure(&error.to_string())
                                );
                            }
                            for reply in replies {
                                let _ = reply.send(clone_io_result(&result));
                            }
                            for (_, report) in reports {
                                let _ = report.send(result.is_ok());
                            }
                            continue;
                        }
                        let result = write_batch(store.as_ref(), migrate, &entries);
                        if let Err(error) = &result {
                            log::warn!(
                                "native preferences write failed: {}",
                                argus_core::diagnostics::failure(&error.to_string())
                            );
                            unsaved.push(Unsaved {
                                store,
                                migrate,
                                entries: entries.into_iter().collect(),
                            });
                        }
                        for (_, report) in reports {
                            let _ = report.send(result.is_ok());
                        }
                    }
                    for done in flushed {
                        let _ = done.send(());
                    }
                }
            })
            .expect("preference writer thread");
        sender
    })
}

/// Waits (at most `timeout`) until every preference set so far is persisted.
pub fn flush(timeout: Duration) {
    let (done, wait) = mpsc::sync_channel(1);
    if writer().send(Job::Flush(done)).is_ok() {
        let _ = wait.recv_timeout(timeout);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    struct MemoryStore {
        values: Mutex<BTreeMap<String, Value>>,
        fail_loads: AtomicBool,
        fail_writes: AtomicBool,
        /// Writes asked of it, those that failed included.
        applied: AtomicUsize,
    }

    impl MemoryStore {
        fn with(values: BTreeMap<String, Value>) -> Arc<Self> {
            Arc::new(Self {
                values: Mutex::new(values),
                fail_loads: AtomicBool::new(false),
                fail_writes: AtomicBool::new(false),
                applied: AtomicUsize::new(0),
            })
        }

        fn snapshot(&self) -> BTreeMap<String, Value> {
            self.values.lock().unwrap().clone()
        }
    }

    impl PreferenceStore for MemoryStore {
        fn load(&self) -> io::Result<BTreeMap<String, Value>> {
            if self.fail_loads.load(Ordering::Acquire) {
                return Err(io::Error::other("simulated read failure"));
            }
            Ok(self.values.lock().unwrap().clone())
        }

        fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
            self.applied.fetch_add(1, Ordering::AcqRel);
            if self.fail_writes.load(Ordering::Acquire) {
                return Err(io::Error::other("simulated write failure"));
            }
            let mut guard = self.values.lock().unwrap();
            for (key, value) in entries {
                match value {
                    Some(v) => {
                        guard.insert(key, v);
                    }
                    None => {
                        guard.remove(&key);
                    }
                }
            }
            Ok(())
        }
    }

    #[test]
    fn a_step_runs_once_and_a_choice_made_afterwards_stays() {
        let initial = BTreeMap::from([
            ("overviewTipsExpanded".into(), Value::from(false)),
            ("netUnit".into(), Value::from("bits")),
        ]);
        let store = MemoryStore::with(initial);
        let mut prefs = Prefs::with_store(store.clone());
        prefs.migrate();
        assert!(prefs.get("overviewTipsDismissed", false));
        flush(Duration::from_secs(2));
        let saved = store.snapshot();
        assert!(!saved.contains_key("overviewTipsExpanded"));
        assert_eq!(saved[MIGRATED], MIGRATIONS.len());
        // What is chosen afterwards stays across restarts.
        prefs.set("overviewTipsDismissed", false);
        flush(Duration::from_secs(2));
        let mut restored = Prefs::with_store(store);
        restored.migrate();
        assert!(!restored.get("overviewTipsDismissed", true));
        assert_eq!(restored.get::<String>("netUnit", String::new()), "bits");
        assert_eq!(restored.get::<usize>(MIGRATED, 0), MIGRATIONS.len());
    }

    /// Tips an earlier release left folded stay away; tips left open still
    /// show. The folding choice itself goes either way.
    #[test]
    fn folded_tips_left_by_an_earlier_release_read_as_closed() {
        for (expanded, dismissed) in [(false, true), (true, false)] {
            let store = MemoryStore::with(BTreeMap::from([
                (MIGRATED.into(), Value::from(1)),
                ("overviewTipsExpanded".into(), Value::from(expanded)),
            ]));
            let mut prefs = Prefs::with_store(store.clone());
            prefs.migrate();
            assert_eq!(prefs.get("overviewTipsDismissed", false), dismissed);
            flush(Duration::from_secs(2));
            let saved = store.snapshot();
            assert!(!saved.contains_key("overviewTipsExpanded"));
            assert_eq!(saved.contains_key("overviewTipsDismissed"), dismissed);
            assert_eq!(saved[MIGRATED], MIGRATIONS.len());
        }
    }

    #[test]
    fn failed_migration_retries_all_changes_after_restart() {
        let initial = BTreeMap::from([
            ("overviewTipsExpanded".into(), Value::from(false)),
            ("unrelated".into(), Value::from(42)),
        ]);
        let store = MemoryStore::with(initial);
        store.fail_writes.store(true, Ordering::Release);
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().unwrap();
        let (queue, pending) = mpsc::channel();
        prefs.writer = queue;
        prefs.migrate();
        // Force the writer to take the first job by itself.
        writer().send(pending.try_recv().unwrap()).unwrap();
        flush(Duration::from_secs(5));
        assert_eq!(outcomes.try_recv(), Ok(false));
        store.fail_writes.store(false, Ordering::Release);
        for job in pending.try_iter() {
            writer().send(job).unwrap();
        }
        flush(Duration::from_secs(5));
        assert!(outcomes.try_recv().is_err());
        assert_eq!(store.snapshot()["overviewTipsExpanded"], false);
        assert_eq!(store.snapshot()["unrelated"], 42);
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        flush(Duration::from_secs(5));
        let saved = store.snapshot();
        assert!(!saved.contains_key("overviewTipsExpanded"));
        assert_eq!(saved["overviewTipsDismissed"], true);
        assert_eq!(saved[MIGRATED], MIGRATIONS.len());
        assert_eq!(saved["unrelated"], 42);
    }

    /// The migration's write fails (a full disk), then a choice made
    /// afterwards is saved: the restart finds the migration done and keeps
    /// the choice.
    #[test]
    fn a_choice_saved_after_failed_migration_survives_restart() {
        let store = MemoryStore::with(BTreeMap::from([(
            "overviewTipsExpanded".into(),
            Value::from(false),
        )]));
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().unwrap();
        store.fail_writes.store(true, Ordering::Release);
        prefs.migrate();
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(false));

        store.fail_writes.store(false, Ordering::Release);
        prefs.set("overviewTipsDismissed", false);
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert_eq!(store.snapshot()["overviewTipsDismissed"], false);
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        flush(Duration::from_secs(5));
        assert_eq!(store.snapshot()["overviewTipsDismissed"], false);
    }

    /// Another program holds the file at the start: neither the read nor the
    /// migration's write gets through. Once the file is free, a change to
    /// another preference is saved by the count of steps the file holds,
    /// none being due: what was saved after the migration stays.
    #[test]
    fn a_profile_unread_at_the_start_keeps_what_was_saved_after_its_migration() {
        let initial = BTreeMap::from([
            (MIGRATED.into(), Value::from(MIGRATIONS.len())),
            ("overviewTipsExpanded".into(), Value::from(false)),
        ]);
        let store = MemoryStore::with(initial);
        store.fail_loads.store(true, Ordering::Release);
        store.fail_writes.store(true, Ordering::Release);
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().unwrap();
        prefs.migrate();
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(false));

        store.fail_loads.store(false, Ordering::Release);
        store.fail_writes.store(false, Ordering::Release);
        prefs.set("unrelated", 42);
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(true));
        let saved = store.snapshot();
        assert_eq!(saved["overviewTipsExpanded"], false);
        assert_eq!(saved["unrelated"], 42);
        assert_eq!(saved[MIGRATED], MIGRATIONS.len());
    }

    /// The same with a profile an earlier release saved, its steps not run:
    /// they run in the first write that gets through, before a choice made
    /// meanwhile, which stays across a restart.
    #[test]
    fn a_profile_unread_at_the_start_runs_its_steps_before_a_choice_made_meanwhile() {
        let initial = BTreeMap::from([("overviewTipsExpanded".into(), Value::from(false))]);
        let store = MemoryStore::with(initial);
        store.fail_loads.store(true, Ordering::Release);
        store.fail_writes.store(true, Ordering::Release);
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().unwrap();
        prefs.migrate();
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(false));

        store.fail_loads.store(false, Ordering::Release);
        store.fail_writes.store(false, Ordering::Release);
        prefs.set("overviewTipsDismissed", false);
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert_eq!(store.snapshot()[MIGRATED], MIGRATIONS.len());
        assert!(!store.snapshot().contains_key("overviewTipsExpanded"));
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        flush(Duration::from_secs(5));
        assert!(!restored.get("overviewTipsDismissed", true));
        assert_eq!(store.snapshot()["overviewTipsDismissed"], false);
    }

    /// A profile migrated already, held at the start and unread, and free
    /// but read-only by the time the migration is written: it records every
    /// step, so with no change chosen meanwhile there is nothing to write.
    /// The store is not written, and no failure is told.
    #[test]
    fn a_migration_found_done_as_it_is_written_writes_nothing() {
        let initial = BTreeMap::from([
            (MIGRATED.into(), Value::from(MIGRATIONS.len())),
            ("overviewTipsExpanded".into(), Value::from(false)),
        ]);
        let store = MemoryStore::with(initial.clone());
        store.fail_loads.store(true, Ordering::Release);
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().unwrap();
        store.fail_loads.store(false, Ordering::Release);
        store.fail_writes.store(true, Ordering::Release);
        prefs.migrate();
        assert_eq!(outcomes.recv_timeout(Duration::from_secs(5)), Ok(true));
        assert_eq!(store.applied.load(Ordering::Acquire), 0);
        assert_eq!(store.snapshot(), initial);
    }

    #[test]
    fn a_new_profile_runs_no_step_after_its_first_start() {
        let store = MemoryStore::with(BTreeMap::new());
        let mut prefs = Prefs::with_store(store.clone());
        prefs.migrate();
        prefs.set("overviewTipsExpanded", false);
        flush(Duration::from_secs(2));
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        assert!(!restored.get("overviewTipsExpanded", true));
        // A count from a newer version that has more steps runs none here.
        restored.set(MIGRATED, MIGRATIONS.len() + 3);
        flush(Duration::from_secs(2));
        let mut newer = Prefs::with_store(store);
        newer.migrate();
        assert!(!newer.get("overviewTipsExpanded", true));
        assert_eq!(newer.get::<usize>(MIGRATED, 0), MIGRATIONS.len() + 3);
    }

    #[test]
    fn the_notice_shows_once_per_run_of_failures() {
        let store = MemoryStore::with(BTreeMap::new());
        let mut prefs = Prefs::with_store(store);
        assert!(prefs.record(false));
        assert!(!prefs.record(false));
        assert!(!prefs.record(true));
        assert!(!prefs.record(true));
        assert!(prefs.record(false));
    }

    #[test]
    fn write_outcomes_reach_the_interface() {
        let store = MemoryStore::with(BTreeMap::new());
        store.fail_writes.store(true, Ordering::Release);
        let mut prefs = Prefs::with_store(store.clone());
        let outcomes = prefs.outcomes().expect("outcomes");
        assert!(prefs.outcomes().is_none());
        prefs.set(
            "tableSort.services",
            serde_json::json!({"id":"name","desc":true}),
        );
        assert_eq!(outcomes.recv(), Ok(false));
        assert!(store.snapshot().is_empty());
        store.fail_writes.store(false, Ordering::Release);
        prefs.set("services.filter", "running");
        assert_eq!(outcomes.recv(), Ok(true));
        let saved = store.snapshot();
        assert_eq!(saved["services.filter"], "running");
    }

    #[test]
    fn replace_removes_absent_keys_writes_new_ones_and_preserves_migration_rules() {
        let initial = BTreeMap::from([
            ("navPosition".into(), Value::from("top")),
            ("netUnit".into(), Value::from("bits")),
            (MIGRATED.into(), Value::from(MIGRATIONS.len())),
        ]);
        let store = MemoryStore::with(initial);
        let mut prefs = Prefs::with_store(store.clone());
        assert_eq!(prefs.values()["navPosition"], "top");

        // Replace with an older profile lacking `migrations`, plus an invalid empty key.
        let imported = BTreeMap::from([
            ("".into(), Value::from("invalid")),
            ("overviewTipsExpanded".into(), Value::from(true)),
            ("fontSize".into(), Value::from(15)),
        ]);
        let rx = prefs.replace(imported);
        flush(Duration::from_secs(2));
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_ok());
        assert!(!prefs.values().contains_key(""));
        assert!(!prefs.values().contains_key("navPosition"));
        assert_eq!(prefs.values()["fontSize"], 15);
        assert_eq!(store.snapshot().len(), 2);

        // Next start runs missing migrations on the imported profile.
        let mut restarted = Prefs::with_store(store.clone());
        restarted.migrate();
        flush(Duration::from_secs(2));
        assert!(!store.snapshot().contains_key("overviewTipsExpanded"));
        assert_eq!(store.snapshot()["fontSize"], 15);
        assert_eq!(store.snapshot()[MIGRATED], MIGRATIONS.len());

        // Replacing with a newer migration count preserves that count untouched.
        let newer = BTreeMap::from([
            ("overviewTipsExpanded".into(), Value::from(false)),
            (MIGRATED.into(), Value::from(MIGRATIONS.len() + 4)),
        ]);
        let rx = restarted.replace(newer);
        flush(Duration::from_secs(2));
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_ok());
        let mut after_newer = Prefs::with_store(store.clone());
        after_newer.migrate();
        flush(Duration::from_secs(2));
        assert!(!after_newer.get("overviewTipsExpanded", true));
        assert_eq!(after_newer.get::<usize>(MIGRATED, 0), MIGRATIONS.len() + 4);
    }

    #[test]
    fn failed_replace_reports_error_and_does_not_overwrite_later_changes() {
        let initial = BTreeMap::from([("navPosition".into(), Value::from("side"))]);
        let store = MemoryStore::with(initial.clone());
        let mut prefs = Prefs::with_store(store.clone());
        let previous = prefs.values().clone();

        store.fail_writes.store(true, Ordering::Release);
        let rx = prefs.replace(BTreeMap::from([("fontSize".into(), Value::from(18))]));
        flush(Duration::from_secs(2));
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_err());
        prefs.restore_in_memory(previous);
        assert_eq!(store.snapshot(), initial);

        // A subsequent ordinary change does not replay the aborted replacement.
        store.fail_writes.store(false, Ordering::Release);
        prefs.set("netUnit", "bits");
        flush(Duration::from_secs(2));
        assert_eq!(store.snapshot()["navPosition"], "side");
        assert_eq!(store.snapshot()["netUnit"], "bits");
        assert!(!store.snapshot().contains_key("fontSize"));
    }
}
