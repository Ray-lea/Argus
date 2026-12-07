use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::graphics::SelectedAdapter;
use super::{DEFAULT_HOTKEY, Settings};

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
    pub fn load(path: PathBuf) -> Self {
        let mut current = read(&path).unwrap_or_default();
        current.migrate();
        Self::holding(path, current)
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
        }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().settings.clone()
    }

    /// Saves the settings as `f` changes them, and only then lets readers see
    /// the change: a failed save leaves them as they were. Takes as long as
    /// the file takes to reach the disk: not for the interface thread.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
        let mut written = self.saving.lock().unwrap();
        let (mut next, revision) = self.copy();
        f(&mut next);
        write(&self.path, &saved(&next)?)?;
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
        current.since_copy.push(Box::new(f));
        current.revision += 1;
        Unsaved(current.revision)
    }

    /// Writes the settings unless the file already holds `change`: with every
    /// change made before it, so saves started in any order end with the
    /// latest settings on disk. A failure leaves the change in memory, and
    /// the next save writes it.
    pub fn save(&self, change: &Unsaved) -> std::io::Result<()> {
        let mut written = self.saving.lock().unwrap();
        if *written >= change.0 {
            return Ok(());
        }
        let (settings, revision) = self.copy();
        write(&self.path, &saved(&settings)?)?;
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
        current.since_copy.push(Box::new(f));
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

/// The file's contents for `settings`: what differs from the defaults,
/// within groups of settings as well.
pub(super) fn saved(settings: &Settings) -> serde_json::Result<Vec<u8>> {
    let mut value = serde_json::to_value(settings)?;
    without_defaults(&mut value, &serde_json::to_value(Settings::default())?);
    serde_json::to_vec_pretty(&value)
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

/// The saved settings; None means defaults. Whatever stands in the way is
/// logged by kind, never by content: settings lost across a restart can then
/// be told apart (no file, an empty or zeroed one, one that does not parse).
/// A file that does not parse is kept as `settings.json.bad`, since the next
/// change would overwrite it.
fn read(path: &Path) -> Option<Settings> {
    let mut retries = 3;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                log::info!("settings: none saved, using defaults");
                return None;
            }
            // Another program (a virus scanner, say) may hold it for a moment;
            // defaults now would overwrite it with the next change.
            Err(_) if retries > 0 => {
                retries -= 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => {
                log::warn!(
                    "settings: not read ({}), path={}, using defaults",
                    argus_core::diagnostics::io(&e),
                    argus_core::diagnostics::path(path)
                );
                return None;
            }
        }
    };
    match serde_json::from_slice::<Settings>(&bytes) {
        Ok(settings) => {
            log::info!("settings: loaded (onboarding {})", settings.onboarding);
            Some(settings)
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
            }
            None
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
    let partial = path.with_extension("json.partial");
    *stage = "create temporary settings file";
    let result = std::fs::File::create(&partial)
        .and_then(|mut file| {
            *stage = "write temporary settings file";
            file.write_all(bytes)?;
            *stage = "flush settings file";
            file.sync_all()
        })
        .and_then(|_| {
            *stage = "replace settings file";
            std::fs::rename(&partial, path)
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result
}

#[cfg(test)]
mod tests;
