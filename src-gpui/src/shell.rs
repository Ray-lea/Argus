//! Native window lifecycle, backdrop, tray, the taskbar monitor and
//! visibility-driven sampling.
pub(crate) mod desk;
pub(crate) mod displays;
pub(crate) mod flyout;
mod foreground;
mod gdi_icon;
pub(crate) mod hotkey;
mod main_wndproc;
mod pixels;
mod taskbar;
mod taskbar_draw;
mod tray;
mod tray_icon;
mod tray_identity;

use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering},
};
use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, w},
};

use crate::{
    native_runtime::{Host, HostEvent},
    sampler::{Control, WindowState},
    settings::{Metric, Settings, TaskbarMonitor, TaskbarPlace, Theme, Thresholds, ValueFormat},
};

use crate::tray_anchor;
pub(crate) use argus_view_logic::taskbar_layout::Target as TaskbarTarget;
pub use foreground::{
    dismiss_on_foreground, follow_visibility, hide_main, open_url, resync_visibility, show_main,
    show_main_at_page, started_hidden, toggle_main, window_state,
};
pub(crate) use foreground::{ignored_pointer, ignores_pointer, show_task_manager};
pub(crate) use gdi_icon::{TaskbarGroup, TaskbarLook, clear_preview_painter};
pub use gdi_icon::{taskbar_color, taskbar_preview};
pub use main_wndproc::{mark_right_press, right_press, sample_anchor, tray_hover};
pub(crate) use taskbar::{Adjust as TaskbarAdjust, Adjusted as TaskbarAdjusted};
pub(crate) use taskbar_draw::default_family as taskbar_default_family;
pub(crate) use taskbar_draw::text_image;
pub(crate) use tray_anchor::Anchor;

use foreground::unhook_foreground;
use gdi_icon::NativeTray;
use main_wndproc::{anchor_around, anchor_beside, taskbar_created_message};

pub(super) const TRAY_MESSAGE: u32 = WM_APP + 82;

/// Consolidated host shell runtime state shared across the main window, tray
/// worker, taskbar monitor, and WinEvent foreground hooks.
struct ShellRuntime {
    pub(super) host: OnceLock<Host>,
    pub(super) view: AtomicU8,
    pub(super) has_shown: AtomicBool,
    /// Set while `show_main_at_page` shows the window.
    pub(super) page_asked: AtomicBool,
    pub(super) away: Mutex<Option<(bool, Option<Instant>)>>,
    pub(super) update: Mutex<Option<String>>,
    tray: Mutex<Option<Arc<tray::Worker>>>,
    pub(super) taskbar: Mutex<Option<taskbar::Monitor>>,
    pub(super) tray_id: OnceLock<GUID>,
    pub(super) version_4: AtomicBool,
    pub(super) key_select: Mutex<Option<Instant>>,
    pub(super) right_press: Mutex<Option<Instant>>,
    pub(super) card_due: Mutex<Option<Anchor>>,
    pub(super) card_open: AtomicBool,
    /// The card of the readings the taskbar monitor has no room for was
    /// asked for, and not sent away since.
    pub(super) taskbar_card: AtomicBool,
    pub(super) tray_delay: OnceLock<Option<Duration>>,
    pub(super) active_app: AtomicIsize,
    pub(super) active_app_hook: AtomicIsize,
    pub(super) watching_active_app: AtomicBool,
    pub(super) system_dark: AtomicU8,
    pub(super) warmed: Mutex<Option<Instant>>,
    pub(super) mica_supported: OnceLock<bool>,
    pub(super) os_build: OnceLock<Option<u32>>,
    /// What a test instance has in place of Windows' animation effects.
    pub(super) test_animations: OnceLock<Option<bool>>,
    pub(super) flyout: AtomicBool,
    pub(super) desktop_monitor: AtomicBool,
    pub(super) taskbar_created_msg: OnceLock<u32>,
    pub(super) dismiss: Mutex<Option<(isize, isize, isize)>>,
}

impl ShellRuntime {
    const fn new() -> Self {
        Self {
            host: OnceLock::new(),
            view: AtomicU8::new(WindowState::Hidden as u8),
            has_shown: AtomicBool::new(false),
            page_asked: AtomicBool::new(false),
            away: Mutex::new(None),
            update: Mutex::new(None),
            tray: Mutex::new(None),
            taskbar: Mutex::new(None),
            tray_id: OnceLock::new(),
            version_4: AtomicBool::new(false),
            key_select: Mutex::new(None),
            right_press: Mutex::new(None),
            card_due: Mutex::new(None),
            card_open: AtomicBool::new(false),
            taskbar_card: AtomicBool::new(false),
            tray_delay: OnceLock::new(),
            active_app: AtomicIsize::new(0),
            active_app_hook: AtomicIsize::new(0),
            watching_active_app: AtomicBool::new(false),
            system_dark: AtomicU8::new(0),
            warmed: Mutex::new(None),
            mica_supported: OnceLock::new(),
            os_build: OnceLock::new(),
            test_animations: OnceLock::new(),
            flyout: AtomicBool::new(false),
            desktop_monitor: AtomicBool::new(false),
            taskbar_created_msg: OnceLock::new(),
            dismiss: Mutex::new(None),
        }
    }
}

static RUNTIME: ShellRuntime = ShellRuntime::new();

/// Opaque native window handle kept inside `shell` so frontend modules stay
/// free of Win32 imports.
#[derive(Clone, Copy)]
pub(crate) struct WindowHandle(pub(crate) HWND);

impl WindowHandle {
    pub(crate) fn raw(self) -> isize {
        self.0.0 as isize
    }
}

pub(crate) fn hwnd_of(window: &gpui_kit::gpui::Window) -> HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => HWND(handle.hwnd.get() as _),
        _ => HWND::default(),
    }
}

/// The window's title on the desktop, by which tests tell windows apart
/// (GPUI reads it only on macOS).
pub(crate) fn window_title(window: &gpui_kit::gpui::Window) -> String {
    let mut title = [0u16; 256];
    let length = unsafe { GetWindowTextW(hwnd_of(window), &mut title) };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

/// Rounds a pop-up's corners and keeps the system's border along them, as
/// the system's own flyouts have it: GPUI takes the border off pop-ups.
pub(crate) fn round_corners(hwnd: HWND) {
    set_edge(hwnd, true);
}

/// Has the system round a pop-up's corners and draw its border and shadow
/// along them, or leave its edges alone.
fn set_edge(hwnd: HWND, on: bool) {
    // Fails before Windows 11, which does neither.
    let (corners, border) = if on {
        (DWMWCP_ROUND, DWMWA_COLOR_DEFAULT)
    } else {
        (DWMWCP_DONOTROUND, DWMWA_COLOR_NONE)
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of_val(&corners) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&raw const border).cast(),
            size_of_val(&border) as u32,
        );
    }
}

pub(crate) fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}

/// Fault injection stays inside an explicitly isolated test instance.
pub(crate) fn test_tray_delay() -> Option<Duration> {
    *RUNTIME.tray_delay.get_or_init(|| {
        if !isolated_test() {
            return None;
        }
        let millis = std::env::var("ARGUS_TEST_TRAY_DELAY_MS")
            .ok()?
            .parse::<u64>()
            .ok()?;
        (1..=10_000)
            .contains(&millis)
            .then(|| Duration::from_millis(millis))
    })
}

pub(super) fn notify_icon(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    if let Some(delay) = test_tray_delay() {
        std::thread::sleep(delay);
        return true;
    }
    unsafe { Shell_NotifyIconW(message, data).as_bool() }
}

/// Whether the taskbar is light (`SystemUsesLightTheme`; dark when unset,
/// as on Windows 10 by default).
pub(crate) fn taskbar_light() -> bool {
    use windows::Win32::System::Registry::*;
    let mut light = 0u32;
    let mut bytes = 4;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut bytes),
        );
    }
    light != 0
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn app_title() -> String {
    argus_app::config::app_title()
}

/// Windows' animation effects. An isolated development test instance may
/// stand in for them (`ARGUS_TEST_SYSTEM_ANIMATIONS`): hosted CI runners
/// turn them off, which steps that watch a transition cannot do without.
pub fn animations_enabled() -> bool {
    if let Some(enabled) = *RUNTIME.test_animations.get_or_init(test_animations) {
        return enabled;
    }
    let mut enabled = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled.as_bool()
}

/// `ARGUS_TEST_SYSTEM_ANIMATIONS` in an isolated development test instance:
/// `1` as if Windows' animation effects were on, `0` off.
fn test_animations() -> Option<bool> {
    if !cfg!(debug_assertions) || !isolated_test() {
        return None;
    }
    match std::env::var("ARGUS_TEST_SYSTEM_ANIMATIONS").ok()?.as_str() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Whether this is an explicitly isolated test instance (`--test` with a
/// `dev.argus.taskmanager.test.*` identifier): the only one test overrides
/// reach.
fn isolated_test() -> bool {
    let args: Vec<_> = std::env::args().collect();
    args.iter().any(|arg| arg == "--test")
        && args.windows(2).any(|pair| {
            pair[0] == "--identifier" && pair[1].starts_with("dev.argus.taskmanager.test.")
        })
}

pub fn supports_mica() -> bool {
    *RUNTIME.mica_supported.get_or_init(detect_mica)
}

fn detect_mica() -> bool {
    // An HWND swap chain ignores alpha. Paint the theme background in that
    // mode so translucent controls and charts have the intended backdrop.
    if gpui_kit::gpui::windows_opaque_window_requested() {
        return false;
    }
    let build = os_build();
    // Only isolated development tests may substitute the backdrop's OS build.
    // Keep the composition renderer unchanged to exercise the real solid fallback.
    let test_build = if cfg!(debug_assertions) {
        isolated_test()
            .then(|| {
                std::env::var("ARGUS_TEST_BACKDROP_BUILD")
                    .ok()?
                    .parse()
                    .ok()
            })
            .flatten()
    } else {
        None
    };
    supports_system_backdrop(test_build.or(build))
}

/// The Windows build number, as the system reports it whatever the
/// compatibility settings.
fn os_build() -> Option<u32> {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> NTSTATUS;
    }
    *RUNTIME.os_build.get_or_init(|| {
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        unsafe { RtlGetVersion(&mut info) }
            .is_ok()
            .then_some(info.dwBuildNumber)
    })
}

fn supports_system_backdrop(build: Option<u32>) -> bool {
    // The renderer uses DWMWA_SYSTEMBACKDROP_TYPE, introduced in Windows 11 22H2.
    // On build 22000, requesting Mica would leave the transparent surface unfilled.
    build.is_some_and(|build| build >= 22621)
}

pub fn dark(theme: Theme) -> bool {
    match theme {
        Theme::Dark => true,
        Theme::Light => false,
        Theme::System => {
            use windows::Win32::System::Registry::*;
            let mut light = 1u32;
            let mut bytes = 4;
            unsafe {
                let _ = RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&raw mut light).cast()),
                    Some(&mut bytes),
                );
            }
            light == 0
        }
    }
}

pub fn apply_theme(app: &Host, theme: Theme) {
    let is_dark = dark(theme);
    RUNTIME
        .system_dark
        .store(if is_dark { 2 } else { 1 }, Ordering::Relaxed);
    if let Some(window) = app.get_window("main")
        && let Ok(hwnd) = window.hwnd()
    {
        dark_frame(hwnd, is_dark);
    }
    app.emit(HostEvent::ThemeChanged { dark: is_dark });
}

/// Has Windows draw the window's frame and backdrop dark, or light.
pub(crate) fn dark_frame(hwnd: HWND, dark: bool) {
    let dark = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            4,
        );
    }
}

/// Re-evaluates system theme on `WM_SETTINGCHANGE`, skipping GPUI wakeups when
/// the app uses an explicit theme or `AppsUseLightTheme` did not change.
pub(super) fn sync_system_theme(app: &Host) {
    let theme = app.settings().get().theme;
    if theme != Theme::System {
        return;
    }
    let is_dark = dark(Theme::System);
    let code = if is_dark { 2 } else { 1 };
    if RUNTIME.system_dark.load(Ordering::Relaxed) == code {
        return;
    }
    apply_theme(app, Theme::System);
}

pub fn apply_language(app: &Host) {
    if let Some(window) = app.get_window("main") {
        let _ = window.set_title(&app_title());
    }
    set_tray_tooltip(app, &app_title());
    app.emit(HostEvent::LanguageChanged);
}

fn tray_usage(load: u8, memory: f64) -> (String, u8) {
    let memory = memory.round().clamp(0., 100.) as u8;
    let usage = argus_core::tr!("tray.tooltip", cpu = load, memory = memory);
    (format!("{}\n{usage}", app_title()), memory)
}

pub fn build_tray(app: &Host) -> anyhow::Result<()> {
    if app.exit_code().is_some() {
        return Ok(());
    }
    let Some(window) = app.get_window("main") else {
        return Ok(());
    };
    let hwnd = window.hwnd()?.0 as isize;
    let mut slot = RUNTIME.tray.lock().unwrap();
    if let Some(worker) = slot.as_ref() {
        worker.recreate();
        return Ok(());
    }
    let guid = tray_identity::guid(&app.config().identifier, &std::env::current_exe()?);
    let _ = RUNTIME.tray_id.set(guid);
    let mut native = NativeTray::new(hwnd, guid);
    let settings = app.settings().get();
    apply_thresholds(&settings.thresholds);
    let initial = tray::Update {
        title: app_title(),
        hidden: !settings.tray_visible,
        look: settings.tray_icon,
        tip: !settings.tray_card,
        light: taskbar_light(),
        ..Default::default()
    };
    let worker =
        tray::Worker::spawn(initial, move |update| native.write(update)).inspect_err(|error| {
            argus_core::diagnostics::warn(
                "tray worker creation",
                argus_core::diagnostics::io(error),
            )
        })?;
    worker.badge(RUNTIME.update.lock().unwrap().is_some());
    *slot = Some(Arc::new(worker));
    Ok(())
}

pub fn shutdown(_app: &Host) {
    unhook_foreground();
    clear_preview_painter();
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().take() {
        monitor.close(Duration::from_millis(200));
    }
    if let Some(worker) = RUNTIME.tray.lock().unwrap().take() {
        worker.shutdown(Duration::from_millis(100));
    }
}

/// Puts the taskbar monitor on the taskbar, takes it off, or moves it, as
/// its settings say. A test instance (`--test`) puts it on a stand-in
/// taskbar of its own and never touches the shell's.
pub fn apply_taskbar_monitor(app: &Host, monitor: &TaskbarMonitor) {
    let mut running = RUNTIME.taskbar.lock().unwrap();
    if !monitor.enabled {
        // Waited for outside the lock: the interface hands it readings.
        let stopping = running.take();
        drop(running);
        if let Some(stopping) = stopping {
            stopping.close(Duration::from_millis(200));
        }
        return;
    }
    let look = TaskbarLook::from(monitor);
    if let Some(running) = running.as_ref() {
        running.place(
            monitor.place,
            monitor.offsets,
            look,
            monitor.display.clone(),
            monitor.font.clone(),
        );
        return;
    }
    let Some(main) = app.get_window("main").and_then(|window| window.hwnd().ok()) else {
        return;
    };
    let test = std::env::args().any(|arg| arg == "--test");
    match taskbar::Monitor::spawn(
        main,
        monitor.place,
        monitor.offsets,
        look,
        monitor.display.clone(),
        monitor.font.clone(),
        test,
    ) {
        Ok(started) => *running = Some(started),
        Err(error) => argus_core::diagnostics::warn(
            "taskbar monitor creation",
            argus_core::diagnostics::io(&error),
        ),
    }
}

/// Where the taskbar monitor is set to sit: the place chosen, or the usual
/// one on the taskbar of its display (`TaskbarPlace::usual`). Where it lies
/// may differ (`taskbar::Reach::side`).
pub fn taskbar_place(monitor: &TaskbarMonitor) -> TaskbarPlace {
    monitor.place.unwrap_or_else(|| {
        let test = std::env::args().any(|arg| arg == "--test");
        taskbar::usual_place(&monitor.display, test)
    })
}

/// Puts a test instance's stand-in taskbars, and the taskbar monitor with
/// them, on an edge of the primary display: "bottom", "top", "left" or
/// "right"; false for another.
pub fn set_test_taskbar_edge(edge: &str) -> bool {
    use tray_anchor::Edge;
    let edge = match edge {
        "bottom" => Edge::Bottom,
        "top" => Edge::Top,
        "left" => Edge::Left,
        "right" => Edge::Right,
        _ => return false,
    };
    taskbar::set_test_edge(edge);
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.look();
    }
    true
}

/// Makes a test instance's stand-in taskbars `length` logical pixels long
/// along their edge, or as long as before for none, and the taskbar monitor
/// looks for its room on them again.
pub fn set_test_taskbar_length(length: Option<i32>) {
    taskbar::set_test_length(length);
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.look();
    }
}

/// The readings the taskbar monitor has no room for, by their keys as
/// saved, in its order: all of them while none fits, none while it is not
/// on a taskbar.
pub fn taskbar_cut() -> Vec<String> {
    taskbar::cut()
}

/// Where the taskbar monitor lies, as the settings page offers its offset;
/// asked, the monitor keeps working it out for a few seconds more (the page
/// asks each time it is drawn) and says when it changes
/// (`HostEvent::TaskbarReach`). None while the monitor shows nowhere or has
/// not worked it out yet.
pub fn taskbar_reach() -> Option<taskbar::Reach> {
    let (reach, watched) = taskbar::watch_reach();
    if !watched && let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.wake();
    }
    reach
}

/// Asks something of the taskbar monitor being moved along the taskbar by
/// hand: to begin, move or end (`HostEvent::TaskbarAdjust` follows).
pub fn taskbar_adjust(ask: TaskbarAdjust) {
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.adjust(ask);
    }
}

/// The taskbar monitor being moved along the taskbar, as last laid out;
/// none while it is not being moved.
pub fn taskbar_adjusted() -> Option<TaskbarAdjusted> {
    taskbar::adjusted()
}

/// New readings for the taskbar monitor, one group per metric it shows.
pub fn set_taskbar_readings(groups: Vec<TaskbarGroup>, format: ValueFormat) {
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.readings(groups, format);
    }
}

/// Where the taskbar monitor's panel opens: over the monitor, as a tray
/// flyout over the tray icon; none while the monitor does not show.
pub fn taskbar_monitor_anchor() -> Option<Anchor> {
    taskbar::shown_rect().map(anchor_of)
}

/// The taskbar monitor's window on screen, physical pixels (left, top,
/// right, bottom), while it shows.
pub fn taskbar_monitor_rect() -> Option<[i32; 4]> {
    taskbar::shown_rect()
}

/// What the pointer rests on in the taskbar monitor (a block of readings
/// of one device, by its first, or the mark counting those cut), and where
/// the card about it opens: beside it, as a tray flyout beside the tray
/// icon.
pub fn taskbar_hovered() -> Option<(TaskbarTarget, Anchor)> {
    let hovered = taskbar::hovered()?;
    Some((hovered.target, anchor_of(hovered.rect)))
}

/// The block `target` is in and where the card about it opens while the
/// taskbar monitor shows it, as if the pointer rested there: for tests,
/// whose instances do not receive the system's pointer (`taskbarCard`).
pub fn rest_on_test_taskbar(target: TaskbarTarget) -> Option<(TaskbarTarget, Anchor)> {
    let (target, anchor) = taskbar::spot(&target)
        .map(|(block, rect)| (block, anchor_of(rect)))
        .or_else(|| taskbar_monitor_anchor().map(|anchor| (target, anchor)))?;
    // Synthetic rests bypass the native Rest message that arms the close event.
    RUNTIME.taskbar_card.store(true, Ordering::Relaxed);
    Some((target, test_work(anchor, *TEST_WORK.lock().unwrap())))
}

/// Where a test opens the taskbar monitor's panel (`taskbarPanel`): as
/// `taskbar_monitor_anchor`, in the work area `taskbarWork` sets.
pub fn test_taskbar_panel_anchor() -> Option<Anchor> {
    taskbar_monitor_anchor().map(|anchor| test_work(anchor, *TEST_WORK.lock().unwrap()))
}

/// How tall the work area is that a test's cards and panel of the taskbar
/// monitor open in, logical pixels; none for their display's
/// (`taskbarWork`).
static TEST_WORK: Mutex<Option<i32>> = Mutex::new(None);

/// Has a test's cards and panel of the taskbar monitor open in a work area
/// `height` logical pixels tall, or in their display's for none: what fits
/// in them then does not depend on the display the test runs on.
pub fn set_test_taskbar_work(height: Option<i32>) {
    *TEST_WORK.lock().unwrap() = height;
}

/// `anchor` with a work area `height` logical pixels tall, or as it is for
/// none: its edge by the taskbar kept (the top for a taskbar at the top,
/// the bottom otherwise), and no taller than the display's.
fn test_work(mut anchor: Anchor, height: Option<i32>) -> Anchor {
    let Some(height) = height else {
        return anchor;
    };
    let height = (height as f32 * anchor.scale).round() as i32;
    let [left, top, right, bottom] = anchor.work;
    anchor.work = if anchor.edge() == tray_anchor::Edge::Top {
        [left, top, right, bottom.min(top + height)]
    } else {
        [left, top.max(bottom - height), right, bottom]
    };
    anchor
}

/// A test's pointer on `target` of the taskbar monitor, or off the monitor
/// for none: what it is on lights up as under the system's pointer
/// (`taskbarHover`).
pub fn set_test_taskbar_hover(target: Option<TaskbarTarget>) {
    if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
        monitor.test_hover(target);
    }
}

/// What lit up under the pointer as the taskbar monitor was last drawn
/// (a block of readings, by its first, or the mark), and where in its
/// window, physical pixels (left, top, right, bottom): all of it, and each
/// part (`Glow::rects`).
pub fn taskbar_lit() -> Option<(TaskbarTarget, [i32; 4], Vec<[i32; 4]>)> {
    taskbar::lit().map(|lit| (lit.target.clone(), lit.bounds(), lit.rects))
}

fn anchor_of(rect: [i32; 4]) -> Anchor {
    anchor_around(rect_of(rect))
}

/// What the pointer rests on in the desktop monitor (a group, by its first
/// reading's key), and where the card about it opens: beside the monitor,
/// level with the group.
pub fn desk_hovered() -> Option<(String, Anchor)> {
    let hovered = desk::hovered()?;
    Some((hovered.reading.clone(), anchor_beside_desk(&hovered)))
}

/// Where the card of the desktop monitor's group whose first reading is
/// `reading` opens while the monitor shows it, as if the pointer rested
/// there: for tests (`desktopCard`).
pub fn desk_spot(reading: &str) -> Option<Anchor> {
    desk::spot(reading).map(|placed| anchor_beside_desk(&placed))
}

/// The desktop monitor's client area on screen, physical pixels (left,
/// top, right, bottom), while it shows.
pub fn desk_monitor_rect() -> Option<[i32; 4]> {
    desk::shown_rect()
}

fn anchor_beside_desk(placed: &desk::Placed) -> Anchor {
    anchor_beside(rect_of(placed.part), rect_of(placed.window))
}

fn rect_of([left, top, right, bottom]: [i32; 4]) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// Where the pointer is on screen, physical pixels.
pub fn cursor() -> [i32; 2] {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    [point.x, point.y]
}

/// The display the taskbar monitor was put on (empty for the primary one)
/// and whether the primary display's taskbar stands in for its; none while
/// it is not shown.
pub fn taskbar_monitor_on() -> Option<(String, bool)> {
    taskbar::shown_on()
}

pub fn set_tray_tooltip(_app: &Host, text: &str) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.title(text);
    }
}

pub fn set_flyout_open(open: bool) {
    RUNTIME.flyout.store(open, Ordering::Relaxed);
}

pub(crate) fn flyout_open() -> bool {
    RUNTIME.flyout.load(Ordering::Relaxed)
}

pub(crate) fn set_card_open(open: bool) {
    RUNTIME.card_open.store(open, Ordering::Relaxed);
}

pub(crate) fn taskbar_window_count() -> Option<u8> {
    RUNTIME
        .taskbar
        .try_lock()
        .ok()
        .map(|worker| u8::from(worker.is_some()))
}

pub fn set_desktop_monitor_shown(shown: bool) {
    let before = RUNTIME.desktop_monitor.swap(shown, Ordering::Relaxed);
    // Shown while the window is away: a fresh sample at the faster pace.
    if shown
        && !before
        && let Some(app) = RUNTIME.host.get()
    {
        app.app().sampler.send(Control::Refresh);
    }
}

/// The window's state as the sampler paces itself by it.
pub fn sampling_state(hwnd: HWND) -> WindowState {
    if RUNTIME.flyout.load(Ordering::Relaxed)
        || RUNTIME.desktop_monitor.load(Ordering::Relaxed)
        || taskbar::live()
    {
        WindowState::Shown
    } else {
        window_state(hwnd)
    }
}

/// The limits the tray icon colours the CPU load by, as the settings last
/// said (`apply_thresholds`).
static TRAY_LIMITS: Mutex<Thresholds> = Mutex::new(Thresholds(std::collections::BTreeMap::new()));
/// How long the tray's CPU load has been past its limits, for a hold.
static TRAY_HEAT: std::sync::LazyLock<Mutex<argus_view_logic::heat::Heat>> =
    std::sync::LazyLock::new(Default::default);

/// The limits that colour the readings, as saved: the tray icon follows
/// them with its next sample (the monitors follow the interface's copy).
pub fn apply_thresholds(thresholds: &Thresholds) {
    *TRAY_LIMITS.lock().unwrap() = thresholds.clone();
}

/// What the tray shows of a sample's CPU load at `now`: its whole percent,
/// and how it stands against the CPU's `limits`, held in `heat` as they say
/// (0 normal, 1 high, 2 critical). The load is measured as the monitors
/// measure the CPU's, to the precision of its limits.
fn tray_cpu(
    cpu: f64,
    limits: &Thresholds,
    heat: &mut argus_view_logic::heat::Heat,
    now: Instant,
) -> (u8, u8) {
    use argus_view_logic::heat::{Bounds, HIGH, Level};
    use argus_view_logic::monitor_projection::measured;
    let load = cpu.clamp(0., 100.);
    let level = Bounds::of(Metric::Cpu, limits, Some(HIGH)).map_or(0, |bounds| {
        match heat.settle("cpu", Some(measured(load, &bounds)), &bounds, now) {
            Level::Normal => 0,
            Level::High => 1,
            Level::Critical => 2,
        }
    });
    (load.round() as u8, level)
}

/// A new sample for the tray: its tooltip, CPU load and memory use.
pub fn set_tray_reading(cpu: f64, memory: f64) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        let (load, level) = tray_cpu(
            cpu,
            &TRAY_LIMITS.lock().unwrap(),
            &mut TRAY_HEAT.lock().unwrap(),
            Instant::now(),
        );
        let (text, memory) = tray_usage(load, memory);
        worker.reading(&text, load, level, memory);
    }
}

/// Whether the tray icon shows, its look, its hover card and what a right
/// click opens.
pub fn apply_tray(settings: &Settings) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.style(
            settings.tray_visible,
            settings.tray_icon,
            !settings.tray_card,
        );
    }
    if (!settings.tray_card || !settings.tray_visible)
        && RUNTIME.card_open.swap(false, Ordering::Relaxed)
        && let Some(app) = RUNTIME.host.get()
    {
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    }
}

/// `text` in a fixed-size, null-terminated UTF-16 field, cut between characters.
pub(super) fn fill_wide(field: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let mut units = [0u16; 2];
        let units = c.encode_utf16(&mut units);
        if at + units.len() >= field.len() {
            break;
        }
        field[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    if let Some(end) = field.get_mut(at) {
        *end = 0;
    }
}

/// A Windows notification from the tray icon that an update waits; a click
/// on it shows the window with the update dialog (`TrayAction::Notification`).
/// Windows shows it under the program's name and icon, with no registration:
/// it drops notifications of an AppUserModelID that only the registry names,
/// and only an installation has a Start menu shortcut to name one.
pub fn notify_update(title: &str, text: &str) {
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.notify(title, text);
    }
}

pub fn set_tray_update(_app: &Host, version: Option<&str>) {
    *RUNTIME.update.lock().unwrap() = version.map(str::to_owned);
    if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
        worker.badge(version.is_some());
    }
}

#[cfg(test)]
mod tray_level_tests {
    use super::tray_cpu;
    use crate::settings::Thresholds;
    use argus_core::monitors::Limit;
    use argus_view_logic::heat::Heat;
    use std::time::Instant;

    #[test]
    fn tooltip_percentages_match_the_icon_at_half_values() {
        let (load, _) = tray_cpu(
            80.5,
            &Thresholds::default(),
            &mut Heat::default(),
            Instant::now(),
        );
        let expected = argus_core::tr!("tray.tooltip", cpu = "81", memory = "63");
        let (text, memory) = super::tray_usage(load, 62.5);
        assert_eq!((load, memory), (81, 63));
        assert!(text.ends_with(&expected));
    }

    /// CPU samples are widened from f32 before threshold comparison.
    #[test]
    fn the_tray_measures_the_load_as_the_monitors_do() {
        let shown = |high: f64, load: f32| {
            let limit = Limit {
                high: Some(high),
                ..Default::default()
            };
            let thresholds = Thresholds([("cpu".to_owned(), limit)].into());
            tray_cpu(
                f64::from(load),
                &thresholds,
                &mut Heat::default(),
                Instant::now(),
            )
        };
        for (high, load, expected) in [
            (80.2, 80.3, (80, 1)),
            (79.9, 79.8, (80, 0)),
            (80.5, 80.4, (80, 0)),
            // 80.449997: 80.4.
            (80.5, 80.45, (80, 0)),
            (80.5, 80.46, (80, 1)),
            (80.5, 80.6, (81, 1)),
            (80., 79.6, (80, 1)),
            (80., 79.4, (79, 0)),
        ] {
            assert_eq!(shown(high, load), expected, "{load} against {high}");
        }
    }
}

#[cfg(test)]
mod backdrop_tests {
    use super::supports_system_backdrop;

    #[test]
    fn system_backdrop_requires_the_api_available_since_windows_11_22h2() {
        for build in [None, Some(19045), Some(22000), Some(22620)] {
            assert!(!supports_system_backdrop(build), "build={build:?}");
        }
        for build in [22621, 22631, 26100] {
            assert!(supports_system_backdrop(Some(build)), "build={build}");
        }
    }
}
