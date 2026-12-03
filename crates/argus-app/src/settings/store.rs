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
    /// Locked only to copy the settings out or to put new ones in, never
    /// while the file is written: a reader does not wait for a save to reach
    /// the disk, which takes longer than a frame. The window procedure and
    /// the interface read the settings on the main thread.
    current: Mutex<Settings>,
    /// Held by a change from reading the settings to putting the changed
    /// ones in their place, so that one change does not undo another's.
    saving: Mutex<()>,
}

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
            current: Mutex::new(current),
            saving: Mutex::new(()),
        }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().clone()
    }

    /// Saves the settings as `f` changes them, and only then lets readers see
    /// the change: a failed save leaves them as they were.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> std::io::Result<Settings> {
        let _saving = self.saving.lock().unwrap();
        let mut next = self.get();
        f(&mut next);
        write(&self.path, &saved(&next)?)?;
        *self.current.lock().unwrap() = next.clone();
        Ok(next)
    }

    /// Changes the settings in memory without saving them: the change
    /// reaches the file with the next `update`.
    pub fn amend(&self, f: impl FnOnce(&mut Settings)) {
        let _saving = self.saving.lock().unwrap();
        f(&mut self.current.lock().unwrap());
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
