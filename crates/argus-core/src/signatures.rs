//! Whether the program files that processes run are digitally signed.
//!
//! Checked offline, on a thread of its own and by path: a file takes
//! anything from a tenth of a millisecond (its header tells that it carries
//! no signature) to seconds (it is read through and hashed). Certificate
//! revocation is not looked up, as that would go online. What the check says
//! is shown to the user; nothing is allowed or refused by it.
//!
//! A result belongs to a file as it was (`Stamp`). It is kept in memory and
//! in a file between runs (`saved`), so only programs that are new or have
//! changed are read through.

mod saved;
#[cfg(windows)]
mod verify;

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// What checking a program file told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    /// Verified by the signature in the file.
    Embedded,
    /// Verified by a catalog installed in Windows, as Windows' own files are.
    Catalog,
    /// Installed with a signed app package. Windows verified the package;
    /// its files carry no signatures of their own.
    Package,
    /// Neither the file nor a catalog has a signature for it.
    Unsigned,
    /// The file is not what was signed.
    Modified,
    /// Signed with a certificate this computer does not trust.
    Untrusted,
    /// Signed with a certificate that has expired, without a time stamp from
    /// before.
    Expired,
    /// The signature does not verify for another reason.
    Invalid,
    /// Signed, but the certificates above the signer's are not on this
    /// computer, and are not fetched: neither trusted nor known not to be.
    Unconfirmed,
    /// Not a file that can be told about: it could not be read, it is on
    /// another computer, or it is not a program. Also one without a
    /// signature of its own that the catalogs could not be searched for, or
    /// were not, being too large to hash for them.
    Unknown,
}

impl State {
    pub fn verified(self) -> bool {
        matches!(self, Self::Embedded | Self::Catalog | Self::Package)
    }

    /// There is a signature, and it does not hold.
    pub fn invalid(self) -> bool {
        matches!(
            self,
            Self::Modified | Self::Untrusted | Self::Expired | Self::Invalid
        )
    }

    /// Holds for the file as it is, so that it can stand for days. The others
    /// change with what the computer trusts, can read or has installed, and
    /// are checked again in the next run.
    fn lasting(self) -> bool {
        matches!(
            self,
            Self::Embedded | Self::Catalog | Self::Unsigned | Self::Modified
        )
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::Catalog => "catalog",
            Self::Package => "package",
            Self::Unsigned => "unsigned",
            Self::Modified => "modified",
            Self::Untrusted => "untrusted",
            Self::Expired => "expired",
            Self::Invalid => "invalid",
            Self::Unconfirmed => "unconfirmed",
            Self::Unknown => "unknown",
        }
    }
}

/// A program file's signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub state: State,
    /// Whom the certificate names, or the package's publisher. For a
    /// signature that does not verify this is only what it claims.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signer: Option<Arc<str>>,
}

impl Signature {
    pub const fn unnamed(state: State) -> Self {
        Self {
            state,
            signer: None,
        }
    }
}

/// What tells a file from its later self without reading it: writing to it
/// or putting another in its place changes one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    size: u64,
    /// The last write and the last change of the file's record, in FILETIME
    /// ticks. Programs set the first at will, the second less easily.
    written: i64,
    changed: i64,
}

/// What a look at a file came to.
#[derive(Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
enum Look {
    /// The file is still the one of the stamp given.
    Unchanged,
    Checked(Stamp, Signature),
    /// It carries a signature, and verifying that reads all its bytes.
    Whole(u64),
    /// Nothing can be told: `State::Unknown`.
    Unreadable,
}

/// Looks at the file at a path, which may have been checked with a stamp;
/// reads it through only when told to.
type Looks = dyn Fn(&str, Option<Stamp>, bool) -> Look + Send + Sync;

/// Files waiting to be looked at. More are asked for again with a later
/// sample.
const MOST_WAITING: usize = 1024;

/// Reading files through waits until Argus and what starts beside it are up.
const WHOLE_AFTER: Duration = Duration::from_secs(15);

/// How long a whole read is put off while the processors are busy.
const PATIENCE: Duration = Duration::from_secs(30);
const RECHECK_LOAD: Duration = Duration::from_secs(2);

/// The least time between two writes of the cache file.
const SAVE_EVERY: Duration = Duration::from_secs(60);

struct Known {
    stamp: Option<Stamp>,
    /// When the file was checked, in Unix ms.
    checked: i64,
    /// Since when the file is known to be the one checked, in this run. A
    /// process that started later may run another file under the same path.
    confirmed: Option<Instant>,
    signature: Arc<Signature>,
}

#[derive(Default)]
struct Files {
    /// By lowercase path.
    known: HashMap<Box<str>, Known>,
    /// The keys of the files queued or being looked at.
    waiting: HashSet<Box<str>>,
    /// Paths to look at, then those to read through, the smallest first.
    quick: VecDeque<Box<str>>,
    whole: BTreeSet<(u64, Box<str>)>,
    /// The background thread checks what processes run.
    enabled: bool,
    running: bool,
    closed: bool,
    /// `known` has results the cache file does not.
    unsaved: bool,
    /// Counts `forget`: a look begun before one tells whoever asked, and is
    /// not kept.
    era: u64,
}

struct Shared {
    files: Mutex<Files>,
    wake: Condvar,
    /// Counts the files told about, so that a sample asks again for those it
    /// waits for only when there may be an answer.
    told: AtomicU64,
    looks: Box<Looks>,
    /// Whether the thread gives way to everything else. With made-up files
    /// it need not, and on a saturated machine it would not get to run.
    aside: bool,
    /// Where results are kept between runs, and the lock around its writes.
    cache: Option<PathBuf>,
    disk: Mutex<()>,
    loaded: Once,
}

/// The signatures of the program files seen, and the thread that checks them.
pub struct SignatureStore {
    shared: Arc<Shared>,
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_millis() as i64)
}

impl SignatureStore {
    /// A store that keeps its results in `cache` between runs. Nothing is
    /// read until something is checked.
    #[cfg(windows)]
    pub fn new(cache: Option<PathBuf>) -> Arc<Self> {
        Self::with(Box::new(verify::look), true, cache)
    }

    /// A store that checks nothing, for fixtures and tests.
    pub fn inactive() -> Arc<Self> {
        Self::with(Box::new(|_, _, _| Look::Unreadable), false, None)
    }

    fn with(looks: Box<Looks>, aside: bool, cache: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            shared: Arc::new(Shared {
                files: Mutex::default(),
                wake: Condvar::new(),
                told: AtomicU64::new(0),
                looks,
                aside,
                cache,
                disk: Mutex::new(()),
                loaded: Once::new(),
            }),
        })
    }

    /// Has the programs processes run checked in the background, or no
    /// longer: what is known stays, and `check` still answers.
    pub fn set_enabled(&self, enabled: bool) {
        let start = {
            let mut files = self.shared.lock();
            if files.enabled == enabled {
                return;
            }
            files.enabled = enabled;
            if !enabled {
                files.waiting.clear();
                files.quick.clear();
                files.whole.clear();
            }
            enabled && !std::mem::replace(&mut files.running, true)
        };
        if start {
            let shared = self.shared.clone();
            let started = std::thread::Builder::new()
                .name("argus-signatures".into())
                .spawn(move || shared.work());
            if let Err(error) = started {
                self.shared.lock().running = false;
                crate::diagnostics::warn(
                    "signature worker creation",
                    crate::diagnostics::io(&error),
                );
            }
        }
        // Those waiting for an answer ask again.
        self.shared.told.fetch_add(1, Ordering::Release);
    }

    /// Changes whenever `get_or_request` may answer more than before.
    pub fn told(&self) -> u64 {
        self.shared.told.load(Ordering::Acquire)
    }

    /// The signature of the file at `path` as a process first seen at
    /// `since` runs it; has the file looked at when that is not known.
    pub fn get_or_request(&self, path: &str, since: Instant) -> Option<Arc<Signature>> {
        let key: Box<str> = path.to_lowercase().into();
        let mut files = self.shared.lock();
        if let Some(known) = files.known.get(&key)
            && known.confirmed.is_some_and(|at| at >= since)
        {
            return Some(known.signature.clone());
        }
        if files.enabled && files.waiting.len() < MOST_WAITING && files.waiting.insert(key) {
            files.quick.push_back(path.into());
            self.shared.wake.notify_one();
        }
        None
    }

    /// Checks the file at `path` now, on this thread: up to seconds for a
    /// large one that is not known.
    pub fn check(&self, path: &str) -> Arc<Signature> {
        self.shared.load();
        self.shared
            .look(path, true, false)
            .expect("a whole read tells what the file is")
    }

    /// Forgets the programs seen, in the cache file as well: what is being
    /// looked at or waits for it is dropped, and the processes that wait for
    /// an answer ask again. An error when the file, or a copy of it being
    /// written, could not be deleted.
    pub fn forget(&self) -> std::io::Result<()> {
        let _disk = self.shared.disk.lock().unwrap_or_else(|e| e.into_inner());
        // The file is not read after this: one being read is taken first.
        self.shared.loaded.call_once(|| {});
        {
            let mut files = self.shared.lock();
            files.known.clear();
            files.waiting.clear();
            files.quick.clear();
            files.whole.clear();
            files.unsaved = false;
            files.era = files.era.wrapping_add(1);
        }
        self.shared.told.fetch_add(1, Ordering::Release);
        let Some(path) = &self.shared.cache else {
            return Ok(());
        };
        let mut result = Ok(());
        for path in [saved::staged(path), path.clone()] {
            if let Err(error) = std::fs::remove_file(&path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                crate::diagnostics::file_failure("delete signature cache", &path, &error);
                result = result.and(Err(error));
            }
        }
        if result.is_err() {
            // Written over with what is checked from now on, if it can be.
            self.shared.lock().unsaved = true;
        }
        result
    }
}

impl Drop for SignatureStore {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

/// What the thread does next.
enum Job {
    Quick(Box<str>),
    Whole(Box<str>),
    Save,
    Close,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Files> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes the results of earlier runs, once.
    fn load(&self) {
        self.loaded.call_once(|| {
            let Some(path) = &self.cache else { return };
            let entries = saved::read(path, unix_ms());
            let mut files = self.lock();
            for entry in entries {
                let known = Known {
                    stamp: Some(entry.stamp),
                    checked: entry.checked,
                    confirmed: None,
                    signature: Arc::new(entry.signature()),
                };
                files.known.entry(entry.path).or_insert(known);
            }
        });
    }

    /// Looks at a file and keeps what that told; None when it has to be read
    /// through, which it is only if `whole`. With `aside`, the look itself
    /// gives way to everything else (`in_background`).
    fn look(&self, path: &str, whole: bool, aside: bool) -> Option<Arc<Signature>> {
        let key: Box<str> = path.to_lowercase().into();
        let now = unix_ms();
        let (held, era) = {
            let files = self.lock();
            let held = files
                .known
                .get(&key)
                .filter(|known| saved::stands(known.checked, now))
                .and_then(|known| known.stamp);
            (held, files.era)
        };
        let started = Instant::now();
        let look = || (self.looks)(path, held, whole);
        let told = if aside { in_background(look) } else { look() };
        let mut files = self.lock();
        // Forgotten meanwhile (`forget`): what was asked for then is not kept.
        let forgotten = files.era != era;
        let (stamp, signature) = match told {
            Look::Unchanged => {
                let Some(known) = files.known.get_mut(&key).filter(|_| !forgotten) else {
                    // Looked at as a new file.
                    drop(files);
                    return self.look(path, whole, aside);
                };
                known.confirmed = Some(started);
                let signature = known.signature.clone();
                self.answered(&mut files, &key);
                return Some(signature);
            }
            Look::Whole(size) => {
                if !forgotten && files.enabled && files.waiting.contains(&key) {
                    files.whole.insert((size, path.into()));
                }
                return None;
            }
            Look::Checked(stamp, signature) => (Some(stamp), signature),
            Look::Unreadable => (None, Signature::unnamed(State::Unknown)),
        };
        let signature = Arc::new(signature);
        if forgotten {
            // Told to whoever checks it now; a process that waits for it
            // asks again (`forget`).
            return Some(signature);
        }
        files.unsaved |= signature.state.lasting();
        files.known.insert(
            key.clone(),
            Known {
                stamp,
                checked: now,
                confirmed: Some(started),
                signature: signature.clone(),
            },
        );
        files.trim();
        self.answered(&mut files, &key);
        Some(signature)
    }

    fn answered(&self, files: &mut Files, key: &str) {
        files.waiting.remove(key);
        self.told.fetch_add(1, Ordering::Release);
    }

    fn save(&self) {
        let Some(path) = &self.cache else {
            self.lock().unsaved = false;
            return;
        };
        let _disk = self.disk.lock().unwrap_or_else(|e| e.into_inner());
        let entries = {
            let mut files = self.lock();
            if !std::mem::take(&mut files.unsaved) {
                return;
            }
            files.entries()
        };
        if let Err(error) = saved::write(path, entries) {
            crate::diagnostics::file_failure("write signature cache", path, &error);
        }
    }

    /// The next thing to do, waiting for it. Whole reads are due from
    /// `rested` on, the cache file from `save_from` on.
    fn next(&self, rested: Instant, save_from: Instant) -> Job {
        let mut files = self.lock();
        loop {
            if files.closed {
                return Job::Close;
            }
            if let Some(path) = files.quick.pop_front() {
                return Job::Quick(path);
            }
            let now = Instant::now();
            if files.unsaved && save_from <= now {
                return Job::Save;
            }
            if rested <= now
                && let Some((_, path)) = files.whole.pop_first()
            {
                return Job::Whole(path);
            }
            let due = [
                files.unsaved.then_some(save_from),
                (!files.whole.is_empty()).then_some(rested),
            ];
            files = match due.into_iter().flatten().min() {
                Some(due) => {
                    self.wake
                        .wait_timeout(files, due.saturating_duration_since(now))
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
                None => self.wake.wait(files).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }

    /// The thread: every file is looked at as it comes, and those that carry
    /// a signature are read through afterwards, one by one, with a pause as
    /// long as each took.
    fn work(&self) {
        #[cfg(windows)]
        if self.aside {
            crate::privilege::lower_current_thread_priority();
        }
        self.load();
        let mut rested = Instant::now() + WHOLE_AFTER;
        let mut save_from = Instant::now();
        let mut load = Load::default();
        load.busy();
        let mut waited = None;
        loop {
            match self.next(rested, save_from) {
                Job::Quick(path) => {
                    self.look(&path, false, self.aside);
                }
                Job::Whole(path) => {
                    let since = *waited.get_or_insert_with(Instant::now);
                    if load.busy() && since.elapsed() < PATIENCE {
                        self.put_back(path);
                        rested = Instant::now() + RECHECK_LOAD;
                        continue;
                    }
                    waited = None;
                    let started = Instant::now();
                    self.look(&path, true, self.aside);
                    rested = Instant::now() + started.elapsed();
                }
                Job::Save => {
                    self.save();
                    save_from = Instant::now() + SAVE_EVERY;
                }
                Job::Close => {
                    self.save();
                    return;
                }
            }
        }
    }

    /// Puts a file back at the front of those to read through.
    fn put_back(&self, path: Box<str>) {
        let mut files = self.lock();
        if files.enabled && files.waiting.contains(&*path.to_lowercase()) {
            files.whole.insert((0, path));
        }
    }
}

impl Files {
    /// Drops the results checked longest ago once there are too many,
    /// sparing those a running process shows.
    fn trim(&mut self) {
        if self.known.len() <= saved::MOST {
            return;
        }
        let mut idle: Vec<(i64, Box<str>)> = self
            .known
            .iter()
            .filter(|(_, known)| Arc::strong_count(&known.signature) == 1)
            .map(|(path, known)| (known.checked, path.clone()))
            .collect();
        idle.sort();
        // Some more than are over, so that not every new file sorts them all.
        let over = self.known.len() - saved::MOST + saved::MOST / 16;
        for (_, path) in idle.into_iter().take(over) {
            self.known.remove(&path);
        }
    }

    /// The results worth keeping between runs.
    fn entries(&self) -> Vec<saved::Entry> {
        self.known
            .iter()
            .filter(|(_, known)| known.signature.state.lasting())
            .filter_map(|(path, known)| {
                Some(saved::Entry {
                    path: path.clone(),
                    stamp: known.stamp?,
                    checked: known.checked,
                    state: known.signature.state,
                    signer: known.signature.signer.clone(),
                })
            })
            .collect()
    }
}

/// Runs `work` so that it gives way to everything else: the lowest processor
/// priority but for idle threads, and I/O and memory after others'. A thread
/// one notch below Argus's own still goes before other programs when Argus
/// runs at high priority. Only around looking at files: holding the store's
/// lock at this priority could keep the sampler waiting on a saturated
/// machine.
#[cfg(windows)]
fn in_background<T>(work: impl FnOnce() -> T) -> T {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    let entered =
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) }.is_ok();
    let result = work();
    if entered {
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
    }
    result
}

#[cfg(not(windows))]
fn in_background<T>(work: impl FnOnce() -> T) -> T {
    work()
}

/// The processors' load between two questions.
#[derive(Default)]
struct Load {
    #[cfg(windows)]
    last: Option<[i64; 2]>,
}

/// The share of processor time in use above which whole reads wait.
#[cfg(any(windows, test))]
const BUSY: f64 = 0.75;

/// Whether the processors were busy between two readings of their idle and
/// their total time.
#[cfg(any(windows, test))]
fn busy_between([idle, total]: [i64; 2], [idle_now, total_now]: [i64; 2]) -> bool {
    let total = total_now - total;
    total > 0 && 1. - (idle_now - idle) as f64 / total as f64 > BUSY
}

impl Load {
    /// Whether the processors have been busy since the last question; false
    /// for the first one.
    fn busy(&mut self) -> bool {
        #[cfg(windows)]
        {
            use windows::Win32::Foundation::FILETIME;
            use windows::Win32::System::Threading::GetSystemTimes;
            let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
            if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }
                .is_err()
            {
                return false;
            }
            let ticks = crate::util::filetime_ticks;
            // The kernel's time includes the idle time.
            let now = [ticks(idle), ticks(kernel) + ticks(user)];
            self.last
                .replace(now)
                .is_some_and(|last| busy_between(last, now))
        }
        #[cfg(not(windows))]
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disk of made-up files: each path's stamp and state. Counts the
    /// whole reads.
    #[derive(Default)]
    struct Disk {
        files: Mutex<HashMap<String, (Stamp, State)>>,
        reads: AtomicU64,
    }

    impl Disk {
        fn put(&self, path: &str, size: u64, state: State) {
            let stamp = Stamp {
                size,
                written: 1,
                changed: 1,
            };
            self.files
                .lock()
                .unwrap()
                .insert(path.into(), (stamp, state));
        }

        fn store(self: &Arc<Self>, cache: Option<PathBuf>) -> Arc<SignatureStore> {
            let disk = self.clone();
            SignatureStore::with(
                Box::new(move |path, held, whole| {
                    let Some(&(stamp, state)) = disk.files.lock().unwrap().get(path) else {
                        return Look::Unreadable;
                    };
                    if held == Some(stamp) {
                        return Look::Unchanged;
                    }
                    if state != State::Unsigned {
                        if !whole {
                            return Look::Whole(stamp.size);
                        }
                        disk.reads.fetch_add(1, Ordering::Relaxed);
                    }
                    Look::Checked(stamp, Signature::unnamed(state))
                }),
                false,
                cache,
            )
        }
    }

    /// How long a test waits for the thread, which a busy machine holds up.
    const PATIENT: Duration = Duration::from_secs(60);

    /// Asks as the samples do until the thread has told.
    fn told(store: &SignatureStore, path: &str, since: Instant) -> State {
        let deadline = Instant::now() + PATIENT;
        loop {
            if let Some(signature) = store.get_or_request(path, since) {
                return signature.state;
            }
            assert!(Instant::now() < deadline, "no answer for {path}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_background_tells_unsigned_files_at_once_and_queues_the_signed() {
        let disk = Arc::new(Disk::default());
        disk.put("Tool.exe", 10, State::Unsigned);
        disk.put("App.exe", 20, State::Embedded);
        let store = disk.store(None);
        let since = Instant::now();
        assert!(store.get_or_request("Tool.exe", since).is_none());
        assert!(store.shared.lock().waiting.is_empty(), "turned off");

        store.set_enabled(true);
        let before = store.told();
        assert_eq!(told(&store, "Tool.exe", since), State::Unsigned);
        assert!(store.told() > before);
        assert_eq!(told(&store, "missing.exe", since), State::Unknown);
        assert!(store.get_or_request("App.exe", since).is_none());
        let deadline = Instant::now() + PATIENT;
        while store.shared.lock().whole.is_empty() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        // Read through on request, without waiting for the thread's turn.
        assert_eq!(disk.reads.load(Ordering::Relaxed), 0);
        assert_eq!(store.check("App.exe").state, State::Embedded);
        assert_eq!(told(&store, "APP.EXE", since), State::Embedded);

        store.set_enabled(false);
        let files = store.shared.lock();
        assert!(files.waiting.is_empty() && files.whole.is_empty());
    }

    #[test]
    fn a_process_started_later_waits_until_its_file_is_the_one_checked() {
        let disk = Arc::new(Disk::default());
        disk.put("app.exe", 20, State::Embedded);
        let store = disk.store(None);
        store.check("app.exe");
        let later = Instant::now();
        assert!(store.get_or_request("app.exe", later).is_none());
        store.set_enabled(true);
        assert_eq!(told(&store, "app.exe", later), State::Embedded);
        assert_eq!(disk.reads.load(Ordering::Relaxed), 1, "the same file");

        // Another file in its place.
        disk.put("app.exe", 21, State::Unsigned);
        assert_eq!(told(&store, "app.exe", Instant::now()), State::Unsigned);
    }

    #[test]
    fn results_outlive_the_run_until_they_are_forgotten() {
        let dir =
            std::env::temp_dir().join(format!("argus-signatures-runs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cache = dir.join("signatures.json");
        let disk = Arc::new(Disk::default());
        disk.put("app.exe", 20, State::Embedded);
        disk.put("own.exe", 30, State::Untrusted);
        let store = disk.store(Some(cache.clone()));
        store.check("app.exe");
        store.check("own.exe");
        store.shared.save();

        let next = disk.store(Some(cache.clone()));
        assert_eq!(next.check("app.exe").state, State::Embedded);
        assert_eq!(disk.reads.load(Ordering::Relaxed), 2, "not read again");
        // What rests on the computer's trust is checked anew.
        assert_eq!(next.check("own.exe").state, State::Untrusted);
        assert_eq!(disk.reads.load(Ordering::Relaxed), 3);

        next.forget().unwrap();
        assert!(!cache.exists());
        next.check("app.exe");
        assert_eq!(disk.reads.load(Ordering::Relaxed), 4);
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("argus-signatures-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_look_begun_before_forgetting_is_not_kept() {
        let dir = scratch("forget-race");
        let cache = dir.join("signatures.json");
        let stamp = Stamp {
            size: 20,
            written: 1,
            changed: 1,
        };
        // Each look waits until the test lets it finish.
        let (entered, looking) = std::sync::mpsc::channel();
        let (finish, finishing) = std::sync::mpsc::channel::<()>();
        let (entered, finishing) = (Mutex::new(entered), Mutex::new(finishing));
        let store = SignatureStore::with(
            Box::new(move |_, _, _| {
                entered.lock().unwrap().send(()).unwrap();
                finishing.lock().unwrap().recv().unwrap();
                Look::Checked(stamp, Signature::unnamed(State::Embedded))
            }),
            false,
            Some(cache.clone()),
        );
        {
            let mut files = store.shared.lock();
            files.waiting.insert("queued.exe".into());
            files.quick.push_back("queued.exe".into());
            files.whole.insert((30, "large.exe".into()));
        }
        // A program that has exited is being read through.
        let reading = {
            let store = store.clone();
            std::thread::spawn(move || store.shared.look("Gone.exe", true, false))
        };
        looking.recv().unwrap();
        let before = store.told();
        store.forget().unwrap();
        assert!(store.told() > before, "the processes running ask again");
        finish.send(()).unwrap();
        // Told to whoever asked, but neither kept nor written.
        let told = reading.join().unwrap().unwrap();
        assert_eq!(told.state, State::Embedded);
        {
            let files = store.shared.lock();
            assert!(files.known.is_empty() && !files.unsaved);
            assert!(files.waiting.is_empty() && files.quick.is_empty() && files.whole.is_empty());
        }
        store.shared.save();
        assert!(!cache.exists());

        // What is looked at afterwards is kept.
        finish.send(()).unwrap();
        assert_eq!(store.check("Gone.exe").state, State::Embedded);
        assert!(store.shared.lock().known.contains_key("gone.exe"));
        store.shared.save();
        assert!(cache.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn forgetting_deletes_a_copy_being_written_and_tells_a_failure() {
        let dir = scratch("forget-files");
        let cache = dir.join("signatures.json");
        let staged = saved::staged(&cache);
        std::fs::write(&cache, b"{}").unwrap();
        std::fs::write(&staged, b"{").unwrap();
        let disk = Arc::new(Disk::default());
        disk.store(Some(cache.clone())).forget().unwrap();
        assert!(!cache.exists() && !staged.exists());

        // Something that cannot be deleted in its place.
        std::fs::create_dir(&cache).unwrap();
        let store = disk.store(Some(cache.clone()));
        assert!(store.forget().is_err());
        assert!(store.shared.lock().unsaved, "written over when it can be");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A cache file that could not be deleted is not read in the same run:
    /// its programs are looked at anew.
    #[cfg(windows)]
    #[test]
    fn a_file_that_could_not_be_forgotten_is_not_read_again() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = scratch("forget-held");
        let cache = dir.join("signatures.json");
        let disk = Arc::new(Disk::default());
        disk.put("app.exe", 20, State::Embedded);
        let first = disk.store(Some(cache.clone()));
        first.check("app.exe");
        first.shared.save();
        assert_eq!(disk.reads.load(Ordering::Relaxed), 1);

        // Held open without leave to delete it, as another program may.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(&cache)
            .unwrap();
        let next = disk.store(Some(cache.clone()));
        assert!(next.forget().is_err());
        next.check("app.exe");
        assert_eq!(disk.reads.load(Ordering::Relaxed), 2, "not taken from it");
        drop(held);
        next.forget().unwrap();
        assert!(!cache.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_files_checked_longest_ago_go_first_unless_shown() {
        let mut files = Files::default();
        let shown = Arc::new(Signature::unnamed(State::Unsigned));
        for i in 0..=saved::MOST as i64 {
            files.known.insert(
                format!("file-{i}").into(),
                Known {
                    stamp: None,
                    checked: i,
                    confirmed: None,
                    signature: if i == 0 {
                        shown.clone()
                    } else {
                        Arc::new(Signature::unnamed(State::Unsigned))
                    },
                },
            );
        }
        files.trim();
        assert!(files.known.len() < saved::MOST);
        assert!(files.known.contains_key("file-0"));
        assert!(!files.known.contains_key("file-1"));
        assert!(files.known.contains_key(&*format!("file-{}", saved::MOST)));
    }

    #[test]
    fn busy_processors_put_off_whole_reads() {
        assert!(busy_between([0, 0], [10, 100]));
        assert!(!busy_between([0, 0], [30, 100]));
        assert!(!busy_between([5, 100], [5, 100]), "no time has passed");
    }

    #[test]
    fn a_state_reads_as_it_is_written() {
        for state in [
            State::Embedded,
            State::Catalog,
            State::Package,
            State::Unsigned,
            State::Modified,
            State::Untrusted,
            State::Expired,
            State::Invalid,
            State::Unconfirmed,
            State::Unknown,
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), state.as_str());
            assert!(!(state.verified() && state.invalid()));
        }
    }
}
