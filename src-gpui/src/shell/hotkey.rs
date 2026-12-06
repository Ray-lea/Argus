//! The show/hide hotkey on the main window: its registration with Windows
//! and the WM_HOTKEY that toggles the window. Which combinations are
//! accepted, and what is registered when, are in `crate::hotkey`.
//!
//! Registration goes to the main window and runs on the main thread, which
//! owns it; synchronous commands run there.

use std::sync::OnceLock;
use std::thread::ThreadId;
use std::time::Duration;

use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY;

use crate::hotkey::{Accelerator, HotkeyError, RegisterError, Registrar, Staged, parse};
use crate::native_runtime::{Host, HostEvent, NativeWindow};
use crate::settings::{SettingsStore, Unsaved};

/// A suspended hotkey comes back on its own after this, should the page that
/// suspended it never resume it.
const SUSPEND_LIMIT: Duration = Duration::from_secs(60);

/// RegisterHotKey on the main window, from the thread that owns it.
struct System<'a>(&'a Host);

static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();
static APP: OnceLock<Host> = OnceLock::new();

impl Registrar for System<'_> {
    fn register(&mut self, a: &Accelerator) -> Result<(), RegisterError> {
        debug_assert_eq!(MAIN_THREAD.get(), Some(&std::thread::current().id()));
        let Some(hwnd) = self.0.hwnd() else {
            return Err(RegisterError::Os(0));
        };
        let mods = HOT_KEY_MODIFIERS(a.modifiers()) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(hwnd), a.id(), mods, u32::from(a.virtual_key())) }.map_err(
            |e| {
                let code = (e.code().0 as u32) & 0xFFFF;
                if code == ERROR_HOTKEY_ALREADY_REGISTERED.0 {
                    RegisterError::Taken
                } else {
                    RegisterError::Os(code)
                }
            },
        )
    }

    fn unregister(&mut self, a: &Accelerator) {
        if let Some(hwnd) = self.0.hwnd() {
            let _ = unsafe { UnregisterHotKey(Some(hwnd), a.id()) };
        }
    }
}

const HOTKEY_SUBCLASS: usize = 1;

/// Takes WM_HOTKEY on the main window and registers the saved hotkey;
/// called once from setup, on the main thread.
pub fn init(app: &Host, window: &NativeWindow) {
    let Ok(hwnd) = window.hwnd() else { return };
    let hwnd = HWND(hwnd.0 as _);
    let _ = MAIN_THREAD.set(std::thread::current().id());
    let _ = APP.set(app.clone());
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(hotkey_proc), HOTKEY_SUBCLASS, 0);
    }
    let store = app.settings();
    let saved = store.get().hotkey;
    // A hand-written value reads the same from now on; it is written back
    // with the next change.
    if let Ok(a) = parse(&saved) {
        store.amend(move |settings| settings.hotkey = a.canonical());
    }
    let state = app.hotkey();
    let mut hotkey = state.0.lock().unwrap();
    hotkey.restore(&mut System(app), saved_hotkey(store).as_deref());
    if let Some(e) = hotkey.error() {
        log::warn!("hotkey not registered: {}", e.summary());
    }
}

unsafe extern "system" fn hotkey_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // Negative ids are the system's own (snapshot hotkeys).
    if msg == WM_HOTKEY
        && (wparam.0 as isize) > 0
        && let Some(app) = APP.get()
    {
        crate::shell::toggle_main(app);
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// The combination to register; `None` while the hotkey is off, and for the
/// whole run when the saved settings that say whether it is could not be
/// read at start (`SettingsStore::unread`).
fn saved_hotkey(store: &SettingsStore) -> Option<String> {
    let settings = store.get();
    (settings.hotkey_enabled && !store.unread()).then_some(settings.hotkey)
}

/// No hotkey change is made when the saved settings could not be read at
/// start: none is registered this run, and the change could not be saved.
fn refuse_unread(app: &Host, what: &str) -> Result<(), HotkeyError> {
    if app.settings().unread() {
        log::warn!("hotkey not {what}: the saved settings could not be read at start");
        return Err(HotkeyError::SaveFailed);
    }
    Ok(())
}

pub fn error(app: &Host) -> Option<HotkeyError> {
    app.hotkey().0.lock().unwrap().error().cloned()
}

/// A hotkey change registered and made in the settings: `unsaved` is saved
/// off the main thread, then `finish` completes the change on it.
pub struct HotkeyChange {
    pub unsaved: Unsaved,
    pub finish: HotkeyFinish,
}

/// What completes a hotkey change once its save is over.
pub struct HotkeyFinish {
    staged: Staged,
    /// The combination and whether it is on, before and after the change.
    before: (String, bool),
    after: (String, bool),
    what: &'static str,
}

impl HotkeyChange {
    fn new(app: &Host, staged: Staged, after: (String, bool), what: &'static str) -> Self {
        let store = app.settings();
        let settings = store.get();
        let before = (settings.hotkey, settings.hotkey_enabled);
        let value = after.clone();
        let unsaved = store.change(move |s| {
            s.hotkey.clone_from(&value.0);
            s.hotkey_enabled = value.1;
        });
        Self {
            unsaved,
            finish: HotkeyFinish {
                staged,
                before,
                after,
                what,
            },
        }
    }
}

impl HotkeyFinish {
    /// On the main thread, after the save: the old combination goes, or,
    /// if the save failed, the new one, and the settings change back. That
    /// change back is returned to save in turn.
    pub fn run(
        self,
        app: &Host,
        saved: std::io::Result<()>,
    ) -> (Result<(), HotkeyError>, Option<Unsaved>) {
        let result =
            app.hotkey()
                .0
                .lock()
                .unwrap()
                .finish(&mut System(app), self.staged, saved.is_ok());
        let Err(e) = &result else {
            return (result, None);
        };
        log::warn!("hotkey not {}: {}", self.what, e.summary());
        let (before, after) = (self.before, self.after);
        // Unless a later change replaced these values meanwhile.
        let undo = app.settings().change(move |s| {
            if s.hotkey == after.0 && s.hotkey_enabled == after.1 {
                s.hotkey.clone_from(&before.0);
                s.hotkey_enabled = before.1;
            }
        });
        (result, Some(undo))
    }
}

/// Replaces the hotkey with `text` and turns it on: registered at once,
/// left to save.
pub fn set(app: &Host, text: &str) -> Result<HotkeyChange, HotkeyError> {
    refuse_unread(app, "changed")?;
    let staged = app
        .hotkey()
        .0
        .lock()
        .unwrap()
        .stage_change(&mut System(app), text);
    let (staged, canonical) =
        staged.inspect_err(|e| log::warn!("hotkey not changed: {}", e.summary()))?;
    Ok(HotkeyChange::new(app, staged, (canonical, true), "changed"))
}

/// Turns the hotkey on or off, keeping the combination: registered or
/// unregistered at once, left to save.
pub fn set_enabled(app: &Host, enabled: bool) -> Result<HotkeyChange, HotkeyError> {
    refuse_unread(app, "turned on or off")?;
    let saved = app.settings().get().hotkey;
    let staged = app
        .hotkey()
        .0
        .lock()
        .unwrap()
        .stage_enabled(&mut System(app), enabled, &saved);
    let staged =
        staged.inspect_err(|e| log::warn!("hotkey not turned on or off: {}", e.summary()))?;
    Ok(HotkeyChange::new(
        app,
        staged,
        (saved, enabled),
        "turned on or off",
    ))
}

/// Unregisters the hotkey while the page records a new one; it comes back
/// with [`resume`], when the window hides, or after [`SUSPEND_LIMIT`].
pub fn suspend(app: &Host) {
    let generation = {
        let mut hotkey = app.hotkey().0.lock().unwrap();
        hotkey.suspend(&mut System(app));
        hotkey.generation()
    };
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SUSPEND_LIMIT);
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let stale = {
                let hotkey = handle.hotkey().0.lock().unwrap();
                !hotkey.suspended() || hotkey.generation() != generation
            };
            if !stale && resume(&handle) {
                handle.emit(HostEvent::HotkeyChanged);
            }
        });
    });
}

/// Registers the saved hotkey again (ends a suspension, retries a failure).
/// Returns whether anything changed.
pub fn resume(app: &Host) -> bool {
    let saved = saved_hotkey(app.settings());
    app.hotkey()
        .0
        .lock()
        .unwrap()
        .restore(&mut System(app), saved.as_deref())
}

/// Ends a suspension the page left behind when the window hides.
pub fn resume_if_suspended(app: &Host) {
    let suspended = app.hotkey().0.lock().unwrap().suspended();
    if suspended && resume(app) {
        app.emit(HostEvent::HotkeyChanged);
    }
}

/// Tries again a hotkey that was taken or failed, as the window shows or
/// comes to the front: the program holding it may have quit. Callers may be
/// on any thread.
pub fn retry_failed(app: &Host) {
    let failed = |app: &Host| {
        let hotkey = app.hotkey().0.lock().unwrap();
        !hotkey.suspended()
            && matches!(
                hotkey.error(),
                Some(HotkeyError::Taken { .. } | HotkeyError::Failed { .. })
            )
    };
    if failed(app) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            // Again on the main thread: a recording may have started since.
            if failed(&handle) && resume(&handle) {
                handle.emit(HostEvent::HotkeyChanged);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::saved_hotkey;
    use crate::settings::SettingsStore;
    use std::os::windows::fs::OpenOptionsExt;

    /// Settings that could not be read at start register no hotkey, though
    /// the defaults standing in for them turn it on; read, they do.
    #[test]
    fn settings_unread_register_no_hotkey() {
        let directory = std::env::temp_dir().join(format!(
            "argus-hotkey-unread-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("settings.json");
        std::fs::write(&file, b"{}").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        let unread = SettingsStore::load_waiting(file.clone(), std::time::Duration::ZERO);
        assert!(unread.get().hotkey_enabled);
        assert_eq!(saved_hotkey(&unread), None);
        drop(held);
        let read = SettingsStore::load(file);
        assert_eq!(saved_hotkey(&read), Some(read.get().hotkey));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
