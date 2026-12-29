use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::graphics::SelectedAdapter;
use super::{DEFAULT_HOTKEY, Settings};

/// How long a start without a window (`--hidden`, mostly the start at
/// sign-in) tries again to read a settings file another program holds. At
/// sign-in that is mostly a virus scanner, a backup or a sync client going
/// through the files for a while, and no one waits for the window.
const READ_PATIENCE_HIDDEN: Duration = Duration::from_secs(30);
/// The same for a start that shows its window: someone waits for it.
const READ_PATIENCE_SHOWN: Duration = Duration::from_secs(3);
/// The pause between two attempts to read the file.
const READ_RETRY: Duration = Duration::from_millis(100);

fn default_hotkey_str() -> &'static str {
    DEFAULT_HOTKEY
}

/// What the settings page shows: stored settings plus live state.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SettingsView<E> {
    #[serde(flatten)]
    pub settings: Settings,
    pub autostart: bool,
    /// Why the hotkey is not active (e.g. taken by another app).
    pub hotkey_error: Option<E>,
    #[serde(skip_deserializing, default = "default_hotkey_str")]
    pub default_hotkey: &'static str,
    /// Usable hardware graphics adapters currently reported by the system.
    pub graphics_adapters: Vec<SelectedAdapter>,
    /// The saved settings could not be read at start (`SettingsStore::unread`):
    /// these are the defaults, and no change is saved this run.
    pub unread: bool,
    /// Only in the answer to a change of the history folder: the record
    /// files the folder given up kept because they could not be deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_left_behind: Option<HistoryLeftBehind>,
}

/// Record files a change of the history folder left in the folder it gave
/// up, because they could not be deleted there: copies of what was moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryLeftBehind {
    pub dir: String,
    pub files: usize,
}

/// The stored settings read through the view, as its JSON tells them: on the
/// same level as the live state.
impl<E> std::ops::Deref for SettingsView<E> {
    type Target = Settings;

    fn deref(&self) -> &Settings {
        &self.settings
    }
}

impl<E> Default for SettingsView<E> {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            autostart: false,
            hotkey_error: None,
            default_hotkey: DEFAULT_HOTKEY,
            graphics_adapters: Vec::new(),
            unread: false,
            history_left_behind: None,
        }
    }
}

pub struct SettingsStore {
    #[cfg(test)]
    pub(super) path: PathBuf,
    #[cfg(not(test))]
    path: PathBuf,
    /// Locked only to copy the settings out or to change them in memory,
    /// never while the file is written: a reader does not wait for a save to
    /// reach the disk, which takes longer than a frame. The window procedure
    /// and the interface read and change the settings on the main thread.
    current: Mutex<Current>,
    /// Held from copying the settings to write them until the file is
    /// written (and, for `update`, the result put in place), so that saves
    /// follow one another; holds the revision the file has reached.
    saving: Mutex<u64>,
    /// The file that is there could not be read at start (`unread`).
    unread: Option<Unread>,
    /// The file was removed for good (`retire`). Changed and read under
    /// `saving`.
    retired: AtomicBool,
}

/// What kept the start from reading the file. What the file holds is
/// unknown: this run uses the defaults and writes nothing over it, so that
/// the next start reads it.
struct Unread {
    /// The OS error the last attempt met, or its kind where there is none:
    /// every save of this run fails with it.
    code: Option<i32>,
    kind: std::io::ErrorKind,
    /// The failure as the log puts it (`start_failure`).
    failure: String,
    /// A save refused has been logged: once a run is enough.
    logged: AtomicBool,
}

struct Current {
    settings: Settings,
    /// Counts the changes made with `change`; the file has reached the
    /// revision `saving` holds.
    revision: u64,
    /// The changes made in memory since the save in progress copied the
    /// settings: `update` makes them again on what it puts in place, so that
    /// a save from an older copy does not undo them.
    since_copy: Vec<Change>,
}

/// A change to the settings, kept to make it again.
type Change = Box<dyn Fn(&mut Settings) + Send>;

/// A change made in memory that the file has yet to reach: `save` writes it.
#[must_use = "a change is saved with `SettingsStore::save`"]
#[derive(Debug)]
pub struct Unsaved(u64);

impl SettingsStore {
    /// `load_waiting` as long as a start that shows its window waits.
    pub fn load(path: PathBuf) -> Self {
        Self::load_waiting(path, READ_PATIENCE_SHOWN)
    }

    /// How long the start tries again to read a settings file another
    /// program holds (`load_waiting`); `hidden`: it shows no window.
    pub fn read_patience(hidden: bool) -> Duration {
        if hidden {
            READ_PATIENCE_HIDDEN
        } else {
            READ_PATIENCE_SHOWN
        }
    }

    /// The saved settings, or the defaults when there are none. A file that
    /// is there but cannot be read (another program holds it) is tried again
    /// for up to `patience`; still unread, it leaves the defaults for this
    /// run, which saves nothing over it (`unread`).
    pub fn load_waiting(path: PathBuf, patience: Duration) -> Self {
        let started = Instant::now();
        let saved = read(
            &path,
            patience,
            || std::fs::read(&path),
            |pause| {
                std::thread::sleep(pause);
                started.elapsed()
            },
        );
        let unread = saved.as_ref().err().map(|error| Unread {
            code: error.raw_os_error(),
            kind: error.kind(),
            failure: format!(
                "{}; path={}; waited_ms={}",
                argus_core::diagnostics::io(error),
                argus_core::diagnostics::path(&path),
                started.elapsed().as_millis()
            ),
            logged: AtomicBool::new(false),
        });
        let mut current = saved.ok().flatten().unwrap_or_default();
        current.migrate();
        let mut store = Self::holding(path, current);
        store.unread = unread;
        store
    }

    /// A store of `current` that saves to `path`.
    pub(super) fn holding(path: PathBuf, current: Settings) -> Self {
        Self {
            path,
            current: Mutex::new(Current {
                settings: current,
                revision: 0,
                since_copy: Vec::new(),
            }),
            saving: Mutex::new(0),
            unread: None,
            retired: AtomicBool::new(false),
        }
    }

    /// From now on changes stay in memory and the file is not written, so
    /// that a folder removed with it does not come back: a save in progress
    /// has ended when this returns, and one still to come succeeds without
    /// writing anything.
    pub fn retire(&self) {
        let _saving = self.saving.lock().unwrap();
        self.retired.store(true, Ordering::Release);
    }

    /// Writes the file, for the holder of `saving`.
    fn put(&self, settings: &Settings) -> std::io::Result<()> {
        if self.retired.load(Ordering::Acquire) {
            return Ok(());
        }
        write(&self.path, &saved(settings)?)
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().settings.clone()
    }

    /// Whether the file that is there could not be read at start: the
    /// settings are the defaults, with what this run changed in memory, and
    /// every save fails, writing nothing. So for the whole run: the next
    /// start reads the file again.
    pub fn unread(&self) -> bool {
        self.unread.is_some()
    }

    /// Why the start could not read the file (the kind of error, the path
    /// and the time waited), for the log, which opens after the settings
    /// load.
    pub fn start_failure(&self) -> Option<&str> {
        self.unread.as_ref().map(|unread| unread.failure.as_str())
    }

    /// Fails while the file is unread (`unread`), with the error the start
    /// met: a save then writes nothing.
    fn writable(&self) -> std::io::Result<()> {
        let Some(unread) = &self.unread else {
            return Ok(());
        };
        if !unread.logged.swap(true, Ordering::Relaxed) {
            log::warn!("settings: not saved, the file could not be read at start");
        }
        Err(match unread.code {
            Some(code) => std::io::Error::from_raw_os_error(code),
            None => unread.kind.into(),
        })
    }

    /// Saves the settings as `f` changes them, and only then lets readers see
    /// the change: a failed save leaves them as they were. Takes as long as
    /// the file takes to reach the disk: not for the interface thread.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
        self.writable()?;
        let mut written = self.saving.lock().unwrap();
        let (mut next, revision) = self.copy();
        f(&mut next);
        self.put(&next)?;
        *written = revision;
        let mut current = self.current.lock().unwrap();
        for change in current.since_copy.drain(..) {
            change(&mut next);
        }
        current.settings = next.clone();
        Ok(next)
    }

    /// Changes the settings at once, in memory, for the interface thread:
    /// readers see the change before it is saved. `save` writes it, off that
    /// thread; a save in progress does not undo it.
    pub fn change(&self, f: impl Fn(&mut Settings) + Send + 'static) -> Unsaved {
        let mut current = self.current.lock().unwrap();
        f(&mut current.settings);
        if !self.unread() {
            current.since_copy.push(Box::new(f));
        }
        current.revision += 1;
        Unsaved(current.revision)
    }

    /// Writes the settings unless the file already holds `change`: with every
    /// change made before it, so saves started in any order end with the
    /// latest settings on disk. A failure leaves the change in memory, and
    /// the next save writes it.
    pub fn save(&self, change: &Unsaved) -> std::io::Result<()> {
        self.writable()?;
        let mut written = self.saving.lock().unwrap();
        if *written >= change.0 {
            return Ok(());
        }
        let (settings, revision) = self.copy();
        self.put(&settings)?;
        *written = revision;
        Ok(())
    }

    /// Writes what `change` has changed and the file has yet to reach, as
    /// the process ends; waits for a save in progress.
    pub fn flush(&self) -> std::io::Result<()> {
        let revision = self.current.lock().unwrap().revision;
        self.save(&Unsaved(revision))
    }

    /// Changes the settings in memory without saving them: the change
    /// reaches the file with the next save. Does not wait for one in
    /// progress.
    pub fn amend(&self, f: impl Fn(&mut Settings) + Send + 'static) {
        let mut current = self.current.lock().unwrap();
        f(&mut current.settings);
        if !self.unread() {
            current.since_copy.push(Box::new(f));
        }
    }

    /// The settings to write and the revision they hold. Only the holder of
    /// `saving` copies, so the changes made before are in the copy and no
    /// longer needed on top of it.
    fn copy(&self) -> (Settings, u64) {
        let mut current = self.current.lock().unwrap();
        current.since_copy.clear();
        (current.settings.clone(), current.revision)
    }
}

/// Sparse JSON object for `settings`: only fields that differ from the
/// defaults, within groups of settings as well.
pub(super) fn saved_value(settings: &Settings) -> serde_json::Result<serde_json::Value> {
    let mut value = serde_json::to_value(settings)?;
    without_defaults(&mut value, &serde_json::to_value(Settings::default())?);
    Ok(value)
}

/// The file's contents for `settings`: what differs from the defaults,
/// within groups of settings as well.
pub(super) fn saved(settings: &Settings) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&saved_value(settings)?)
}

fn without_defaults(value: &mut serde_json::Value, default: &serde_json::Value) {
    let (serde_json::Value::Object(fields), serde_json::Value::Object(defaults)) = (value, default)
    else {
        return;
    };
    fields.retain(|name, field| match defaults.get(name) {
        Some(default) if field == default => false,
        Some(default) => {
            without_defaults(field, default);
            true
        }
        None => true,
    });
}

/// The saved settings; None means defaults. A file that cannot be read
/// within `patience` or kept aside after a parse error must not be
/// overwritten. `attempt` reads the file; `wait` pauses
/// between two attempts and returns the time passed since the first.
/// Whatever stands in the way is logged by kind, never by content: settings
/// lost across a restart can then be told apart (no file, an empty or zeroed
/// one, one that does not parse). A file that does not parse is kept as
/// `settings.json.bad`, since the next change would overwrite it.
fn read(
    path: &Path,
    patience: Duration,
    mut attempt: impl FnMut() -> std::io::Result<Vec<u8>>,
    mut wait: impl FnMut(Duration) -> Duration,
) -> std::io::Result<Option<Settings>> {
    let mut passed = Duration::ZERO;
    let bytes = loop {
        match attempt() {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::info!("settings: none saved, using defaults");
                return Ok(None);
            }
            // Another program (a virus scanner, say) may hold it for a while;
            // defaults now would overwrite it with the next change.
            Err(_) if passed < patience => passed = wait(READ_RETRY),
            // Logged once the log is open (`SettingsStore::start_failure`).
            Err(e) => return Err(e),
        }
    };
    match serde_json::from_slice::<Settings>(&bytes) {
        Ok(settings) => {
            log::info!("settings: loaded (onboarding {})", settings.onboarding);
            Ok(Some(settings))
        }
        Err(e) => {
            let kind = if bytes.is_empty() {
                "empty"
            } else if bytes.iter().all(|&b| b == 0) {
                "all zero bytes"
            } else {
                "not valid"
            };
            log::warn!(
                "settings: {} bytes, {kind} ({:?} error at line {}, column {}), path={}, using defaults",
                bytes.len(),
                e.classify(),
                e.line(),
                e.column(),
                argus_core::diagnostics::path(path)
            );
            if let Err(error) = std::fs::rename(path, path.with_extension("json.bad")) {
                argus_core::diagnostics::warn(
                    "preserve invalid settings",
                    format!(
                        "{}; source={}; destination={}",
                        argus_core::diagnostics::io(&error),
                        argus_core::diagnostics::path(path),
                        argus_core::diagnostics::path(&path.with_extension("json.bad"))
                    ),
                );
                return Err(error);
            }
            Ok(None)
        }
    }
}

/// Writes through a temporary file that reaches the disk before it replaces
/// the old one, so a crash, a forced restart or a power cut leaves the old
/// settings or the new ones, never an empty or cut-off file.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut stage = "create settings directory";
    let result = write_with_stage(path, bytes, &mut stage);
    if let Err(error) = &result {
        argus_core::diagnostics::warn(
            stage,
            format!(
                "{}; path={}",
                argus_core::diagnostics::io(error),
                argus_core::diagnostics::path(path)
            ),
        );
    }
    result
}

fn write_with_stage(path: &Path, bytes: &[u8], stage: &mut &'static str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    *stage = "create temporary settings file";
    let (partial, mut file) = crate::staging::create(path)?;
    let result = (|| {
        *stage = "write temporary settings file";
        file.write_all(bytes)?;
        *stage = "flush settings file";
        file.sync_all()
    })();
    drop(file);
    let result = result.and_then(|_| {
        *stage = "replace settings file";
        crate::staging::replace(&partial, path)
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests;
