//! The shell surface the interface uses on macOS.
//!
//! The menu bar item stands in for the Windows tray: it shows the processor
//! load, brings the main window forward and hides it again. The desktop and
//! taskbar monitors, the flyouts and the global hotkey have no macOS
//! implementation in this build; the functions the interface shares with the
//! Windows host exist so the interface compiles and runs, and those that
//! would change something outside the main window do nothing rather than
//! pretending to have worked.
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use std::time::Duration;

use crate::macos_native;
use crate::native_runtime::{HWND, Host, HostEvent};
use crate::sampler::WindowState;
use crate::settings::{Settings, TaskbarMonitor, Theme, Thresholds, ValueFormat};

pub(crate) use crate::tray_anchor::Anchor;
pub(crate) use argus_view_logic::taskbar_layout::{
    Group as TaskbarGroup, Look as TaskbarLook, Target as TaskbarTarget,
};

/// The main window, as the shell names it. macOS windows are owned by GPUI;
/// the value only tells "there is a window" from "there is none".
#[derive(Clone, Copy)]
pub(crate) struct WindowHandle(pub(crate) isize);

static FLYOUT_OPEN: AtomicBool = AtomicBool::new(false);
static DESK_SHOWN: AtomicBool = AtomicBool::new(false);
static MOTION: AtomicBool = AtomicBool::new(true);
/// The system appearance the main window last reported, for the host paths
/// that answer the theme without a window of their own.
static SYSTEM_DARK: AtomicBool = AtomicBool::new(false);
/// The appearance the interface last applied: 0 unknown, 1 light, 2 dark.
static APPLIED_DARK: AtomicU8 = AtomicU8::new(0);
/// The last reading, kept so the menu bar item can be rewritten when the
/// language or the update notice changes without waiting for a sample.
static TRAY_CPU: AtomicU8 = AtomicU8::new(0);
static TRAY_MEMORY: AtomicU8 = AtomicU8::new(0);
static TRAY_READY: AtomicBool = AtomicBool::new(false);
/// Set when the menu bar item exists, so the sampling thread hands text
/// updates to the main thread through the host.
static TRAY_HOST: OnceLock<Host> = OnceLock::new();
static TRAY_UPDATE: Mutex<Option<String>> = Mutex::new(None);

pub mod displays {
    //! Displays, as far as the interface lists them. Reading the real ones
    //! needs AppKit; until then the list is empty rather than made up.

    #[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub struct Display {
        pub key: String,
        pub name: String,
        pub primary: bool,
        pub rect: [i32; 4],
        #[serde(skip)]
        pub monitor: isize,
    }

    impl Display {
        pub fn width(&self) -> i32 {
            self.rect[2] - self.rect[0]
        }

        pub fn height(&self) -> i32 {
            self.rect[3] - self.rect[1]
        }
    }

    pub fn displays() -> Vec<Display> {
        Vec::new()
    }

    pub fn forget() {}

    pub fn changes() -> u64 {
        0
    }

    pub fn set_test(_displays: Option<Vec<Display>>) {}

    pub fn testing() -> bool {
        false
    }
}

pub mod desk {
    //! The desktop monitor's window. Not implemented on macOS yet.

    use super::WindowHandle;

    #[derive(Clone, Debug, PartialEq)]
    pub struct Spot {
        pub reading: String,
        pub rect: [i32; 4],
    }

    pub(crate) fn install(_window: &gpui_kit::gpui::Window) -> WindowHandle {
        WindowHandle(0)
    }

    pub(crate) fn on_screen(_window: WindowHandle) -> bool {
        false
    }

    pub(crate) fn show(
        _window: WindowHandle,
        _monitor: &crate::settings::DesktopMonitor,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
    ) {
    }

    pub(crate) fn position(_window: WindowHandle) -> (i32, i32) {
        (0, 0)
    }

    pub(crate) fn visible(_window: WindowHandle) -> bool {
        false
    }

    pub fn origin(position: Option<[i32; 2]>, width: i32, height: i32, margin: i32) -> (i32, i32) {
        if let Some([x, y]) = position {
            return (x, y);
        }
        // The primary display is not readable without AppKit; place the
        // monitor at the top right of a 1920×1080 work area.
        (1920 - width.max(1) - margin, margin + height.min(0))
    }

    pub fn work_width(_at: Option<(i32, i32)>) -> i32 {
        1920
    }

    pub fn resized(_x: i32, _y: i32, _old_width: i32, _width: i32, _height: i32) -> (i32, i32) {
        (0, 0)
    }

    pub(crate) fn set_spots(_spots: Vec<Spot>) {}

    pub(crate) fn spot_count() -> usize {
        0
    }

    pub(crate) fn spot(_reading: &str) -> Option<Spot> {
        None
    }

    pub(crate) fn hovered() -> Option<Spot> {
        None
    }

    pub(crate) fn shown_rect() -> Option<[i32; 4]> {
        None
    }
}

pub mod flyout {
    //! The tray flyouts' windows. There is no tray on macOS yet.

    use super::WindowHandle;

    pub(crate) fn install(_window: &gpui_kit::gpui::Window) -> WindowHandle {
        WindowHandle(0)
    }

    pub(crate) fn set_passive(_passive: bool) {}

    pub(crate) fn set_alpha(_window: WindowHandle, _alpha: Option<u8>) {}

    pub(crate) fn place(_window: WindowHandle, _x: i32, _y: i32, _width: i32, _height: i32) {}

    pub(crate) fn move_to(_window: WindowHandle, _x: i32, _y: i32) {}

    pub(crate) fn activate(_window: WindowHandle) {}

    pub(crate) fn dismiss_on_foreground(_pair: Option<(WindowHandle, isize)>) {}

    pub(crate) fn hide(_window: WindowHandle) {}

    pub(crate) fn visible(_window: WindowHandle) -> bool {
        false
    }

    pub(crate) fn rect(_window: WindowHandle) -> [i32; 4] {
        [0, 0, 0, 0]
    }
}

// ---- Foreground and visibility -------------------------------------------

pub fn open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn show_main(app: &Host) {
    // The interface restores the window: only it can order the GPUI window
    // front on the main thread.
    app.emit(HostEvent::ShowMain);
}

pub fn hide_main(_window: &crate::native_runtime::NativeWindow) {
    macos_native::hide_main_window();
}

pub fn toggle_main(app: &Host) {
    show_main(app);
}

/// A click on the menu bar item: hides the window when it is in use in front,
/// and brings it forward otherwise (also from the Dock and a second launch).
pub fn toggle_main_by_click(app: &Host) {
    let (visible, minimized) = macos_native::main_window_state();
    if visible && !minimized && macos_native::app_active() {
        if let Some(window) = app.get_window("main") {
            hide_main(&window);
        }
    } else {
        show_main(app);
    }
}

pub fn window_state(_hwnd: HWND) -> WindowState {
    let (visible, minimized) = macos_native::main_window_state();
    if minimized {
        WindowState::Minimized
    } else if visible {
        WindowState::Shown
    } else {
        WindowState::Hidden
    }
}

pub fn started_hidden(_shown_when_ready: bool) {}

pub fn resync_visibility(_hwnd: HWND) {}

pub fn follow_visibility(_window: &crate::native_runtime::NativeWindow) {}

pub fn dismiss_on_foreground(_watch: Option<(HWND, HWND)>) {}

pub(crate) fn ignores_pointer(_message: u32) -> bool {
    false
}

// ---- Queries the interface makes -----------------------------------------

pub fn test_tray_delay() -> Option<Duration> {
    None
}

pub(crate) fn taskbar_light() -> bool {
    false
}

pub fn app_title() -> String {
    argus_app::config::app_title()
}

pub fn animations_enabled() -> bool {
    MOTION.load(Ordering::Acquire)
}

pub(crate) fn set_system_motion(enabled: bool) {
    MOTION.store(enabled, Ordering::Release);
}

pub fn supports_mica() -> bool {
    false
}

/// Records whether the system is in its dark appearance, as the main window
/// reports it through AppKit's effective appearance.
pub(crate) fn note_system_dark(dark: bool) {
    SYSTEM_DARK.store(dark, Ordering::Release);
}

pub fn dark(theme: Theme) -> bool {
    match theme {
        Theme::Light => false,
        Theme::Dark => true,
        // Light until a window reports the system's appearance.
        Theme::System => SYSTEM_DARK.load(Ordering::Acquire),
    }
}

pub fn apply_theme(app: &Host, theme: Theme) {
    let is_dark = dark(theme);
    APPLIED_DARK.store(if is_dark { 2 } else { 1 }, Ordering::Relaxed);
    // The interface rebuilds its palette from the event, as on Windows.
    app.emit(HostEvent::ThemeChanged { dark: is_dark });
}

/// Re-applies the system theme after AppKit reported a new appearance,
/// skipping the wakeup when the interface already draws it.
pub(crate) fn sync_system_theme(app: &Host) {
    if app.settings().get().theme != Theme::System {
        return;
    }
    let is_dark = dark(Theme::System);
    let code = if is_dark { 2 } else { 1 };
    if APPLIED_DARK.load(Ordering::Relaxed) == code {
        return;
    }
    apply_theme(app, Theme::System);
}

pub fn apply_language(app: &Host) {
    // The menu bar item's reading and tooltip, and the app menu built by the
    // platform.
    refresh_tray_text();
    app.emit(HostEvent::LanguageChanged);
}

/// The menu bar item's text: the processor load, and a tooltip with the same
/// readings the Windows tray shows.
fn refresh_tray_text() {
    let cpu = TRAY_CPU.load(Ordering::Acquire);
    let memory = TRAY_MEMORY.load(Ordering::Acquire);
    let title = argus_core::tr!("tray.title", cpu = cpu);
    let mut tooltip = if TRAY_READY.load(Ordering::Acquire) {
        format!(
            "{}\n{}",
            app_title(),
            argus_core::tr!("tray.tooltip", cpu = cpu, memory = memory)
        )
    } else {
        app_title()
    };
    if let Some(version) = TRAY_UPDATE.lock().unwrap().clone() {
        tooltip.push('\n');
        tooltip.push_str(&argus_core::tr!("tray.update", version = version));
    }
    macos_native::update_status_item(&title, &tooltip);
}

pub fn build_tray(app: &Host) -> anyhow::Result<()> {
    if app.exit_code().is_some() {
        return Ok(());
    }
    let _ = TRAY_HOST.set(app.clone());
    let clicked = {
        let app = app.clone();
        Box::new(move || toggle_main_by_click(&app))
    };
    let cpu = TRAY_CPU.load(Ordering::Acquire);
    let title = argus_core::tr!("tray.title", cpu = cpu);
    macos_native::install_status_item(clicked, &title, &app_title())?;
    refresh_tray_text();
    Ok(())
}

pub fn shutdown(_app: &Host) {
    macos_native::remove_status_item();
}

pub fn apply_taskbar_monitor(_app: &Host, _monitor: &TaskbarMonitor) {}

pub fn apply_tray(_settings: &Settings) {}

pub fn apply_thresholds(_thresholds: &Thresholds) {}

pub fn set_tray_reading(cpu: f64, memory: f64) {
    let cpu = cpu.round().clamp(0., 100.) as u8;
    let memory = memory.round().clamp(0., 100.) as u8;
    TRAY_CPU.store(cpu, Ordering::Release);
    TRAY_MEMORY.store(memory, Ordering::Release);
    TRAY_READY.store(true, Ordering::Release);
    // The sample runs on the sampling thread; AppKit is touched only on the
    // main thread.
    if let Some(app) = TRAY_HOST.get() {
        let _ = app.run_on_main_thread(refresh_tray_text);
    }
}

pub fn set_tray_tooltip(_app: &Host, _text: &str) {}

pub fn set_tray_update(app: &Host, version: Option<&str>) {
    *TRAY_UPDATE.lock().unwrap() = version.map(str::to_owned);
    let _ = app.run_on_main_thread(refresh_tray_text);
}

pub fn notify_update(_title: &str, _text: &str) {}

pub fn set_flyout_open(open: bool) {
    FLYOUT_OPEN.store(open, Ordering::Release);
}

pub(crate) fn flyout_open() -> bool {
    FLYOUT_OPEN.load(Ordering::Acquire)
}

pub(crate) fn set_card_open(_open: bool) {}

pub(crate) fn mark_right_press() {}

pub(crate) fn right_press() -> Option<std::time::Instant> {
    None
}

pub(crate) fn tray_hover(_app: &Host, _resting: bool) {}

pub(crate) fn sample_anchor() -> Option<Anchor> {
    None
}

pub fn set_desktop_monitor_shown(shown: bool) {
    DESK_SHOWN.store(shown, Ordering::Release);
}

pub fn sampling_state(hwnd: HWND) -> WindowState {
    window_state(hwnd)
}

pub fn cursor() -> [i32; 2] {
    [0, 0]
}

// ---- Taskbar monitor, which macOS does not have --------------------------

pub fn taskbar_cut() -> Vec<String> {
    Vec::new()
}

pub fn set_taskbar_readings(_groups: Vec<TaskbarGroup>, _format: ValueFormat) {}

pub fn taskbar_monitor_anchor() -> Option<Anchor> {
    None
}

pub fn taskbar_monitor_rect() -> Option<[i32; 4]> {
    None
}

pub fn taskbar_hovered() -> Option<(TaskbarTarget, Anchor)> {
    None
}

pub fn taskbar_lit() -> Option<(TaskbarTarget, [i32; 4], Vec<[i32; 4]>)> {
    None
}

pub fn taskbar_monitor_on() -> Option<(String, bool)> {
    None
}

pub fn rest_on_test_taskbar(_target: TaskbarTarget) -> Option<(TaskbarTarget, Anchor)> {
    None
}

pub fn set_test_taskbar_edge(_edge: &str) -> bool {
    false
}

pub fn set_test_taskbar_length(_length: Option<i32>) {}

pub fn set_test_taskbar_work(_height: Option<i32>) {}

pub fn set_test_taskbar_hover(_target: Option<TaskbarTarget>) {}

pub fn taskbar_color(light: bool) -> u32 {
    if light { 0x00f3_f3f3 } else { 0x0020_2020 }
}

pub fn taskbar_preview(
    _groups: &[TaskbarGroup],
    _look: TaskbarLook,
    _family: &str,
    _light: bool,
    _scale: f32,
) -> Option<(u32, u32, Vec<u8>)> {
    None
}

pub(crate) fn clear_preview_painter() {}

pub(crate) fn taskbar_default_family() -> &'static str {
    ".AppleSystemUIFont"
}

pub fn desk_hovered() -> Option<(String, Anchor)> {
    None
}

pub fn desk_spot(_reading: &str) -> Option<Anchor> {
    None
}

pub fn desk_monitor_rect() -> Option<[i32; 4]> {
    None
}

pub mod hotkey {
    //! The show/hide hotkey. Registering a global shortcut needs Carbon
    //! Event Manager; until that is wired up, changes report that the
    //! combination could not be registered.

    use std::sync::Mutex;
    use std::time::Duration;

    use crate::hotkey::{Accelerator, HotkeyError, Issue, RegisterError, Registrar, Staged, parse};
    use crate::native_runtime::{Host, HostEvent};
    use crate::settings::Unsaved;

    const SUSPEND_LIMIT: Duration = Duration::from_secs(60);

    struct System<'a>(&'a Host);

    impl Registrar for System<'_> {
        fn register(&mut self, _a: &Accelerator) -> Result<(), RegisterError> {
            Err(RegisterError::Os(45))
        }

        fn unregister(&mut self, _a: &Accelerator) {}
    }

    /// A hotkey change checked and staged; completing it after the save is
    /// the caller's next step.
    pub struct HotkeyChange {
        pub unsaved: Unsaved,
        pub finish: HotkeyFinish,
    }

    pub struct HotkeyFinish {
        staged: Staged,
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
            let undo = app.settings().change(move |s| {
                if s.hotkey == after.0 && s.hotkey_enabled == after.1 {
                    s.hotkey.clone_from(&before.0);
                    s.hotkey_enabled = before.1;
                }
            });
            (result, Some(undo))
        }
    }

    pub fn init(_app: &Host, _window: &crate::native_runtime::NativeWindow) {}

    pub fn error(app: &Host) -> Option<HotkeyError> {
        app.hotkey().0.lock().unwrap().error().cloned()
    }

    fn refuse_unread(app: &Host, what: &str) -> Result<(), HotkeyError> {
        if app.settings().unread() {
            log::warn!("hotkey not {what}: the saved settings could not be read at start");
            return Err(HotkeyError::SaveFailed);
        }
        Ok(())
    }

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

    pub fn set_enabled(app: &Host, enabled: bool) -> Result<HotkeyChange, HotkeyError> {
        refuse_unread(app, "turned on or off")?;
        let saved = app.settings().get().hotkey;
        let staged =
            app.hotkey()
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

    fn saved_hotkey(app: &Host) -> Option<String> {
        let settings = app.settings().get();
        (settings.hotkey_enabled && !app.settings().unread()).then_some(settings.hotkey)
    }

    pub fn resume(app: &Host) -> bool {
        let saved = saved_hotkey(app);
        app.hotkey()
            .0
            .lock()
            .unwrap()
            .restore(&mut System(app), saved.as_deref())
    }

    pub fn resume_if_suspended(app: &Host) {
        let suspended = app.hotkey().0.lock().unwrap().suspended();
        if suspended && resume(app) {
            app.emit(HostEvent::HotkeyChanged);
        }
    }

    pub fn retry_failed(app: &Host) {
        let failed = {
            let hotkey = app.hotkey().0.lock().unwrap();
            matches!(
                hotkey.error(),
                Some(HotkeyError::Taken { .. } | HotkeyError::Failed { .. })
            )
        };
        if failed {
            resume(app);
        }
    }

    /// Whether the stored text is a combination this build accepts; the
    /// settings page checks with it before saving.
    pub fn check(text: &str) -> Result<String, Issue> {
        parse(text).and_then(|a| crate::hotkey::check(&a).map(|()| a.canonical()))
    }

    pub fn install_key_context(_hwnd: isize) {}

    #[allow(dead_code)]
    pub(crate) fn state_is_off(app: &Host) -> bool {
        let _ = app;
        false
    }

    #[allow(dead_code)]
    pub(crate) static SUSPENDED: Mutex<()> = Mutex::new(());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_taskbar_monitor_is_reported() {
        assert_eq!(taskbar_monitor_rect(), None);
        assert_eq!(taskbar_cut(), Vec::<String>::new());
    }
}
