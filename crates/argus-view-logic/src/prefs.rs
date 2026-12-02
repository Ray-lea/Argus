//! Native preferences keep stable preference keys and preserve unrecognized data.
//!
//! Values change in memory at once; a background thread writes them through an
//! injected [`PreferenceStore`], so a preference set from the interface (the
//! page, a sort, a pane width) never waits for disk on the UI thread. Writes
//! keep their order, and the queue is drained before the application quits
//! (`flush`). Each write's outcome goes back through an `std::sync::mpsc`
//! channel (`outcomes`), which says when saving starts to fail.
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
const MIGRATIONS: [Migration; 1] = [
    // Releases up to 0.5.0 saved the history range a click picked but always
    // opened the page at an hour. The page restores what is saved now, which
    // would open it at whatever was clicked last back then.
    |_| vec![("historyRange".into(), None)],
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
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or(fallback)
    }

    /// Runs the steps of `MIGRATIONS` this profile has not run yet.
    pub fn migrate(&mut self) {
        let done = self.get::<usize>(MIGRATED, 0);
        if done >= MIGRATIONS.len() {
            return;
        }
        let mut changes = Vec::new();
        for step in &MIGRATIONS[done..] {
            for (key, value) in step(&self.values) {
                match &value {
                    Some(v) => self.values.insert(key.clone(), v.clone()),
                    None => self.values.remove(&key),
                };
                changes.push((key, value));
            }
        }
        let count = Value::from(MIGRATIONS.len());
        self.values.insert(MIGRATED.into(), count.clone());
        changes.push((MIGRATED.into(), Some(count)));
        self.write(changes);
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

enum Job {
    /// A value to store, or none to remove the key.
    Set(Arc<dyn PreferenceStore>, Vec<Change>, u64, Sender<bool>),
    Flush(mpsc::SyncSender<()>),
}

/// A store's pending changes and who to tell how writing them went.
struct Batch {
    store: Arc<dyn PreferenceStore>,
    entries: Vec<(String, Option<Value>)>,
    reports: Vec<(u64, Sender<bool>)>,
}

/// The preference writer: each wake-up takes every queued change and writes
/// each store once.
fn writer() -> &'static Sender<Job> {
    static WRITER: OnceLock<Sender<Job>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("argus-preferences".into())
            .spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let mut batches: Vec<Batch> = Vec::new();
                    let mut flushed = Vec::new();
                    for job in std::iter::once(job).chain(receiver.try_iter()) {
                        match job {
                            Job::Set(store, changes, report_id, report) => {
                                let index = match batches
                                    .iter()
                                    .position(|batch| Arc::ptr_eq(&batch.store, &store))
                                {
                                    Some(index) => index,
                                    None => {
                                        batches.push(Batch {
                                            store,
                                            entries: Vec::new(),
                                            reports: Vec::new(),
                                        });
                                        batches.len() - 1
                                    }
                                };
                                let batch = &mut batches[index];
                                batch.entries.extend(changes);
                                if !batch.reports.iter().any(|(id, _)| *id == report_id) {
                                    batch.reports.push((report_id, report));
                                }
                            }
                            Job::Flush(done) => flushed.push(done),
                        }
                    }
                    for batch in batches {
                        let result = batch.store.apply(batch.entries);
                        if let Err(error) = &result {
                            log::warn!(
                                "native preferences write failed: {}",
                                argus_core::diagnostics::failure(&error.to_string())
                            );
                        }
                        for (_, report) in batch.reports {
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
        atomic::{AtomicBool, Ordering},
    };

    struct MemoryStore {
        values: Mutex<BTreeMap<String, Value>>,
        fail_writes: AtomicBool,
    }

    impl MemoryStore {
        fn with(values: BTreeMap<String, Value>) -> Arc<Self> {
            Arc::new(Self {
                values: Mutex::new(values),
                fail_writes: AtomicBool::new(false),
            })
        }

        fn snapshot(&self) -> BTreeMap<String, Value> {
            self.values.lock().unwrap().clone()
        }
    }

    impl PreferenceStore for MemoryStore {
        fn load(&self) -> io::Result<BTreeMap<String, Value>> {
            Ok(self.values.lock().unwrap().clone())
        }

        fn apply(&self, entries: Vec<(String, Option<Value>)>) -> io::Result<()> {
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
    fn a_range_left_by_an_earlier_release_reads_as_the_default_once() {
        let initial = BTreeMap::from([
            ("historyRange".into(), Value::from("7d")),
            ("netUnit".into(), Value::from("bits")),
        ]);
        let store = MemoryStore::with(initial);
        let mut prefs = Prefs::with_store(store.clone());
        prefs.migrate();
        assert_eq!(prefs.get::<String>("historyRange", "5m".into()), "5m");
        flush(Duration::from_secs(2));
        let saved = store.snapshot();
        assert!(!saved.contains_key("historyRange"));
        assert_eq!(saved[MIGRATED], MIGRATIONS.len());
        // A range picked afterwards stays across restarts.
        prefs.set("historyRange", "3d");
        flush(Duration::from_secs(2));
        let mut restored = Prefs::with_store(store);
        restored.migrate();
        assert_eq!(restored.get::<String>("historyRange", "5m".into()), "3d");
        assert_eq!(restored.get::<String>("netUnit", String::new()), "bits");
        assert_eq!(restored.get::<usize>(MIGRATED, 0), MIGRATIONS.len());
    }

    #[test]
    fn failed_migration_retries_all_changes_after_restart() {
        let initial = BTreeMap::from([
            ("historyRange".into(), Value::from("7d")),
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
        assert_eq!(store.snapshot()["historyRange"], "7d");
        assert_eq!(store.snapshot()["unrelated"], 42);
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        flush(Duration::from_secs(5));
        let saved = store.snapshot();
        assert!(!saved.contains_key("historyRange"));
        assert_eq!(saved[MIGRATED], MIGRATIONS.len());
        assert_eq!(saved["unrelated"], 42);
    }

    #[test]
    fn a_new_profile_runs_no_step_after_its_first_start() {
        let store = MemoryStore::with(BTreeMap::new());
        let mut prefs = Prefs::with_store(store.clone());
        prefs.migrate();
        prefs.set("historyRange", "1h");
        flush(Duration::from_secs(2));
        let mut restored = Prefs::with_store(store.clone());
        restored.migrate();
        assert_eq!(restored.get::<String>("historyRange", "5m".into()), "1h");
        // A count from a newer version that has more steps runs none here.
        restored.set(MIGRATED, MIGRATIONS.len() + 3);
        restored.set("historyRange", "7d");
        flush(Duration::from_secs(2));
        let mut newer = Prefs::with_store(store);
        newer.migrate();
        assert_eq!(newer.get::<String>("historyRange", "5m".into()), "7d");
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
}
