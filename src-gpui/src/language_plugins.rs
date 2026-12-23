//! The language plugin whose texts show, and the way back to a built-in
//! language when it cannot be used (`argus_app::plugins` keeps the files,
//! `argus_plugin` checks them).
//!
//! At start the chosen plugin is read off the interface thread while the
//! rest is prepared. A marker file stands from then until its texts have
//! been drawn: found by the next start, the plugin is left out once, so that
//! one that brings Argus down cannot do so at every start.
use argus_app::plugins::{Plugin, PluginFailure, PluginStore};
use argus_core::i18n::Locale;
use argus_view_logic::plugins::BuiltIn;
use gpui_kit::gpui::Window;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::graphics_startup::remove_marker;
use crate::native_runtime::Host;

/// How long a start waits for the plugin before it goes on without it: a
/// profile on a network share may not answer.
const WAIT: Duration = Duration::from_millis(250);

/// Why the plugin the settings name is not in use.
#[derive(Debug)]
pub(crate) enum Problem {
    /// The last start did not get as far as drawing its texts.
    Interrupted,
    Unusable(PluginFailure),
}

struct State {
    shown: Option<Arc<Plugin>>,
    problem: Option<Arc<Problem>>,
    marker: Option<PathBuf>,
}

static STATE: Mutex<State> = Mutex::new(State {
    shown: None,
    problem: None,
    marker: None,
});
static STORE: OnceLock<Option<PluginStore>> = OnceLock::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Where plugins are kept; none before `begin`.
pub(crate) fn store() -> Option<PluginStore> {
    STORE.get().cloned().flatten()
}

/// The plugin whose texts show.
pub(crate) fn shown() -> Option<Arc<Plugin>> {
    state().shown.clone()
}

/// Why the plugin the settings name does not show.
pub(crate) fn problem() -> Option<Arc<Problem>> {
    state().problem.clone()
}

/// A plugin being read at start.
pub(crate) struct Loading {
    id: String,
    read: Receiver<Result<Plugin, PluginFailure>>,
}

/// Begins reading the plugin the settings name.
pub(crate) fn begin(local_data: &Path, id: Option<&str>) -> Option<Loading> {
    let store = STORE.get_or_init(|| PluginStore::new(local_data)).clone()?;
    let id = id?.to_owned();
    match mark(local_data) {
        Ok(marker) => state().marker = marker,
        Err(Interrupted) => {
            state().problem = Some(Arc::new(Problem::Interrupted));
            log::warn!("language plugin: left out, the last start with it was interrupted");
            return None;
        }
    }
    let (done, read) = sync_channel(1);
    let wanted = id.clone();
    let reader = std::thread::Builder::new()
        .name("language-plugin".into())
        .spawn(move || {
            let _ = done.send(store.load(&wanted, BuiltIn::get()));
        });
    match reader {
        Ok(_) => Some(Loading { id, read }),
        Err(error) => {
            finish();
            argus_core::diagnostics::warn(
                "language plugin thread",
                argus_core::diagnostics::io(&error),
            );
            None
        }
    }
}

impl Loading {
    /// Lays the plugin's texts over the built-in ones, before the interface
    /// uses any. One that takes too long is shown once it has been read.
    pub(crate) fn settle(self, host: &Host) {
        let asked = Instant::now();
        match self.read.recv_timeout(WAIT) {
            Ok(read) => {
                let waited = asked.elapsed().as_secs_f64() * 1e3;
                log::info!("language plugin: start waited {waited:.1} ms");
                if let Some(plugin) = take(read) {
                    lay(&plugin);
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                log::warn!("language plugin: not read in time; starting without it");
                self.follow(host);
            }
            Err(RecvTimeoutError::Disconnected) => {}
        }
    }

    /// Shows the plugin once it has been read after all, unless the language
    /// was changed meanwhile.
    fn follow(self, host: &Host) {
        let host = host.clone();
        std::thread::spawn(move || {
            let Ok(read) = self.read.recv() else {
                return;
            };
            let on_main = host.clone();
            let _ = host.run_on_main_thread(move || {
                let wanted = on_main.settings().get().language_plugin;
                if wanted.as_deref() == Some(self.id.as_str())
                    && shown().is_none()
                    && let Some(plugin) = take(read)
                {
                    show(&on_main, Some(plugin));
                }
            });
        });
    }
}

fn take(read: Result<Plugin, PluginFailure>) -> Option<Arc<Plugin>> {
    match read {
        Ok(plugin) => {
            log_plugin(&plugin);
            Some(Arc::new(plugin))
        }
        Err(failure) => {
            log::warn!("language plugin: not usable; {}", failure.code());
            state().problem = Some(Arc::new(Problem::Unusable(failure)));
            None
        }
    }
}

/// Never its name or a text of it: the log goes into public reports.
fn log_plugin(plugin: &Plugin) {
    let report = &plugin.report;
    log::info!(
        "language plugin: tag={}; fallback={}; used={}; refused={}; stale={}; missing={}",
        plugin.manifest.tag.as_str(),
        plugin.fallback.tag(),
        report.used,
        report.refused.len(),
        report.stale.len(),
        report.missing.len(),
    );
}

fn lay(plugin: &Arc<Plugin>) {
    crate::catalog::set_language(plugin.fallback, Some(plugin.overlay.clone()));
    let mut state = state();
    state.shown = Some(plugin.clone());
    state.problem = None;
}

/// Goes to a built-in language, chosen by the user.
pub(crate) fn leave(locale: Locale) {
    crate::catalog::set_locale(locale);
    let mut state = state();
    state.shown = None;
    state.problem = None;
}

/// Shows a plugin's texts, or the built-in language of the settings, at
/// once; the settings are not changed. On the interface thread.
pub(crate) fn show(host: &Host, plugin: Option<Arc<Plugin>>) {
    match &plugin {
        Some(plugin) => lay(plugin),
        None => leave(host.settings().get().language.resolve()),
    }
    crate::shell::apply_language(host);
    crate::updater::language_changed(host);
}

struct Interrupted;

fn marker_path(dir: &Path) -> PathBuf {
    dir.join("language-plugin-start.pending")
}

/// Puts the marker there. Without one, where it cannot be written, the start
/// goes on unguarded.
fn mark(dir: &Path) -> Result<Option<PathBuf>, Interrupted> {
    let marker = marker_path(dir);
    // Never opens a file that is there, nor follows a link.
    match std::fs::File::create_new(&marker) {
        Ok(_) => Ok(Some(marker)),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && remove_marker(&marker) => {
            Err(Interrupted)
        }
        Err(_) => Ok(None),
    }
}

/// The main window has its first snapshot: once it is drawn, the plugin's
/// texts have been. A window that starts hidden draws nothing for hours,
/// which must not look like an interrupted start.
pub(crate) fn first_snapshot(window: &mut Window) {
    if state().marker.is_none() {
        return;
    }
    let done = || smol::spawn(smol::unblock(finish)).detach();
    if window.is_visible() {
        window.on_next_frame(move |window, _| window.on_next_frame(move |_, _| done()));
    } else {
        done();
    }
}

/// Removes the marker: the texts have been drawn, or Argus exits normally.
pub(crate) fn finish() {
    let marker = state().marker.take();
    if let Some(marker) = marker {
        remove_marker(&marker);
    }
}

#[cfg(test)]
mod tests {
    use super::{mark, marker_path, remove_marker};
    use std::fs;

    #[test]
    fn an_interrupted_start_leaves_the_plugin_out_once() {
        let dir = std::env::temp_dir().join(format!("argus-plugin-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        let marker = mark(&dir).ok().flatten().unwrap();
        // The process ends here. The next start leaves the plugin out and
        // the one after it tries again.
        assert!(mark(&dir).is_err());
        assert!(mark(&dir).ok().flatten().is_some());
        assert!(remove_marker(&marker));
        assert!(!marker_path(&dir).exists());
        // Something else of that name is neither removed nor taken for one.
        fs::write(&marker, b"unrelated").unwrap();
        assert!(mark(&dir).is_ok_and(|marker| marker.is_none()));
        assert_eq!(fs::read(&marker).unwrap(), b"unrelated");
        fs::remove_dir_all(dir).unwrap();
    }
}
