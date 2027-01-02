use std::sync::atomic::Ordering;
use std::time::Instant;

use argus_core::tr;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

use super::foreground::{
    hide_main, resync_visibility, show_main, toggle_main_by_click, warm_flyouts,
};
use super::{
    Anchor, RUNTIME, TRAY_MESSAGE, sync_frame_theme, sync_system_theme, taskbar, taskbar_light,
    taskbar_monitor_anchor, tray_anchor, wide,
};
use crate::{
    native_runtime::{Host, HostEvent},
    sampler::Control,
    settings::TrayMenu,
};

/// The hover card waits this long after the shell reports the pointer
/// resting on the tray icon (`NIN_POPUPOPEN`), so that a pointer passing
/// over the icon opens nothing.
const CARD_DELAY_MS: u32 = 400;
/// The main window's timer for the hover card, and where it opens.
const CARD_TIMER: usize = 0x4152_4344;

/// The hover card opens beside `anchor` once the pointer has rested a
/// little longer, unless `cancel_card` comes first.
fn delay_card(hwnd: HWND, anchor: Anchor) {
    *RUNTIME.card_due.lock().unwrap() = Some(anchor);
    unsafe {
        SetTimer(Some(hwnd), CARD_TIMER, CARD_DELAY_MS, None);
    }
}

/// The hover card's wait ends: it opens, unless it was cancelled meanwhile.
fn card_due(app: &Host, hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), CARD_TIMER);
    }
    if let Some(anchor) = RUNTIME.card_due.lock().unwrap().take() {
        RUNTIME.card_open.store(true, Ordering::Relaxed);
        app.emit(HostEvent::TrayCard {
            open: true,
            anchor: Some(anchor),
        });
    }
}

/// Closes any open or pending hover card without waking GPUI when none was active.
fn dismiss_card(app: &Host, hwnd: Option<HWND>) {
    if let Some(hwnd) = hwnd {
        cancel_card(hwnd);
    }
    if RUNTIME.card_open.swap(false, Ordering::Relaxed) {
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    }
}

/// The pointer resting on the tray icon (`rest`) or leaving it, as the
/// shell reports it, at the sample tray position (the tests' `trayHover`):
/// the hover card waits as it does for the shell.
pub fn tray_hover(app: &Host, rest: bool) {
    let Some(hwnd) = app.get_window("main").and_then(|window| window.hwnd().ok()) else {
        return;
    };
    if rest {
        delay_card(hwnd, sample_anchor());
    } else {
        dismiss_card(app, Some(hwnd));
    }
}

/// The pointer left the icon, or clicked it: a card on its way stays away.
fn cancel_card(hwnd: HWND) {
    if RUNTIME.card_due.lock().unwrap().take().is_some() {
        unsafe {
            let _ = KillTimer(Some(hwnd), CARD_TIMER);
        }
    }
}

/// When the right button last went down on the tray icon or the taskbar
/// monitor.
pub fn right_press() -> Option<Instant> {
    *RUNTIME.right_press.lock().unwrap()
}

/// The right button went down on the tray icon or the taskbar monitor (the
/// tests' `trayPress`).
pub fn mark_right_press() {
    *RUNTIME.right_press.lock().unwrap() = Some(Instant::now());
}

pub(super) fn taskbar_created_message() -> u32 {
    *RUNTIME
        .taskbar_created_msg
        .get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn tray_menu(app: &Host, hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let show = wide(&tr!("tray.show"));
        let quit = wide(&tr!("tray.quit"));
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(show.as_ptr()));
        if let Some(version) = RUNTIME.update.lock().unwrap().as_deref() {
            let text = wide(&tr!("tray.update", version = version));
            let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(text.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(quit.as_ptr()));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let idle = gpui_windows::ui_activity::enter(gpui_windows::ui_activity::Stage::Idle);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0;
        drop(idle);
        let _ = DestroyMenu(menu);
        match selected {
            1 => show_main(app),
            2 => {
                show_main(app);
                app.emit(HostEvent::ShowUpdate);
            }
            3 => app.exit(0),
            _ => {}
        }
    }
}

/// `NIN_SELECT | NINF_KEY`, which the `windows` crate does not export.
const NIN_KEYSELECT: u32 = WM_USER | 1;

/// What a tray callback asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayAction {
    /// A click: show or hide the window.
    Toggle,
    /// Enter or Space on the icon.
    KeyToggle,
    /// A right click or the menu key: the quick panel or the menu.
    Context,
    /// The right button went down on the icon.
    Press,
    /// The pointer rests on the icon / left it.
    CardOpen,
    CardClose,
    /// The pointer moved over the icon: a flyout may follow.
    Warm,
    /// A click on the icon's notification (`notify_update`), on screen or
    /// in the notification center.
    Notification,
}

/// The action of a tray callback's event. With version 4 a right click
/// comes as `WM_CONTEXTMENU` after `WM_RBUTTONUP`; before it, only the latter.
fn tray_action(event: u32, version_4: bool) -> Option<TrayAction> {
    match event {
        WM_LBUTTONUP => Some(TrayAction::Toggle),
        NIN_KEYSELECT => Some(TrayAction::KeyToggle),
        WM_CONTEXTMENU => Some(TrayAction::Context),
        WM_RBUTTONUP if !version_4 => Some(TrayAction::Context),
        WM_RBUTTONDOWN => Some(TrayAction::Press),
        NIN_POPUPOPEN => Some(TrayAction::CardOpen),
        NIN_POPUPCLOSE => Some(TrayAction::CardClose),
        WM_MOUSEMOVE => Some(TrayAction::Warm),
        NIN_BALLOONUSERCLICK => Some(TrayAction::Notification),
        _ => None,
    }
}

/// The tray icon and its display; when the shell cannot say where the icon
/// is, a one-pixel icon at `point`.
fn tray_anchor_at(hwnd: HWND, point: POINT) -> Anchor {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        guidItem: RUNTIME.tray_id.get().copied().unwrap_or_default(),
    };
    let query = gpui_windows::ui_activity::enter(gpui_windows::ui_activity::Stage::TrayRect);
    let icon = unsafe { Shell_NotifyIconGetRect(&id) }.unwrap_or(RECT {
        left: point.x,
        top: point.y,
        right: point.x + 1,
        bottom: point.y + 1,
    });
    drop(query);
    anchor_around(icon)
}

/// A flyout's anchor beside `icon` and its display, and the hidden icons
/// flyout when the icon is in it.
pub(super) fn anchor_around(icon: RECT) -> Anchor {
    Anchor {
        overflow: overflow_at(&icon).map(|(window, rect)| tray_anchor::Overflow {
            rect: corners(rect),
            window: window.0 as isize,
        }),
        ..anchor_at(icon)
    }
}

/// A flyout's anchor beside `window` on the desktop (the desktop
/// monitor's), level with `part` of it, inside the work area of its
/// display.
pub(super) fn anchor_beside(part: RECT, window: RECT) -> Anchor {
    Anchor {
        aside: Some(corners(window)),
        ..anchor_at(part)
    }
}

/// A flyout's anchor at `rect` on its display, beside nothing else.
fn anchor_at(rect: RECT) -> Anchor {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    Anchor {
        icon: corners(rect),
        work: corners(info.rcWork),
        monitor: corners(info.rcMonitor),
        scale: dpi_x.max(96) as f32 / 96.,
        overflow: None,
        aside: None,
    }
}

fn corners(rect: RECT) -> [i32; 4] {
    [rect.left, rect.top, rect.right, rect.bottom]
}

/// What a pointer on the taskbar monitor asks for: a click shows or hides
/// the window, as on the tray icon; a right click opens or closes the
/// monitor's panel over it (`argus-taskbar-monitor`). A test instance's
/// monitor sits on a stand-in taskbar and never shows the window or the
/// panel this way.
fn taskbar_action(app: &Host, action: taskbar::Action) {
    let test = std::env::args().any(|arg| arg == "--test");
    let hwnd = app.get_window("main").and_then(|window| window.hwnd().ok());
    match action {
        taskbar::Action::Toggle => {
            dismiss_card(app, hwnd);
            close_taskbar_card(app);
            if !test {
                toggle_main_by_click(app);
            }
        }
        taskbar::Action::Context => {
            dismiss_card(app, hwnd);
            close_taskbar_card(app);
            if !test && let Some(anchor) = taskbar_monitor_anchor() {
                app.emit(HostEvent::TaskbarMonitor(anchor));
            }
        }
        taskbar::Action::Warm => warm_flyouts(true),
        taskbar::Action::Press => mark_right_press(),
        // Resting on a test instance's monitor on its stand-in opens
        // nothing: tests open the cards themselves (`taskbarCard`).
        taskbar::Action::Rest => {
            if !test && taskbar::hovered().is_some() {
                RUNTIME.taskbar_card.store(true, Ordering::Relaxed);
                app.emit(HostEvent::TaskbarCard(true));
            }
        }
        taskbar::Action::Leave => close_taskbar_card(app),
        taskbar::Action::Cut => app.emit(HostEvent::TaskbarCut),
        taskbar::Action::Reach => app.emit(HostEvent::TaskbarReach),
        taskbar::Action::Adjust => app.emit(HostEvent::TaskbarAdjust),
    }
}

/// Sends the card that resting on the taskbar monitor opened away, without
/// waking the interface when none was asked for.
fn close_taskbar_card(app: &Host) {
    if RUNTIME.taskbar_card.swap(false, Ordering::Relaxed) {
        app.emit(HostEvent::TaskbarCard(false));
    }
}

/// The shell's hidden icons flyout, when the icon at `icon` is in it: the
/// top-level window there belongs to the shell (the taskbar's process) and
/// is not a taskbar. Its class differs between Windows versions
/// (`TopLevelWindowForOverflowXamlIsland`, `NotifyIconOverflowWindow`).
fn overflow_at(icon: &RECT) -> Option<(HWND, RECT)> {
    let centre = POINT {
        x: (icon.left + icon.right) / 2,
        y: (icon.top + icon.bottom) / 2,
    };
    unsafe {
        let window = GetAncestor(WindowFromPoint(centre), GA_ROOT);
        if window.is_invalid() || !IsWindowVisible(window).as_bool() {
            return None;
        }
        let mut class = [0u16; 64];
        let length = GetClassNameW(window, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..length]);
        if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return None;
        }
        let taskbar = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).ok()?;
        let (mut shell, mut owner) = (0u32, 0u32);
        GetWindowThreadProcessId(taskbar, Some(&mut shell));
        GetWindowThreadProcessId(window, Some(&mut owner));
        if shell == 0 || owner != shell {
            return None;
        }
        let mut rect = RECT::default();
        GetWindowRect(window, &mut rect).ok()?;
        // A flyout, not a desktop-sized shell window.
        let mut taskbar_rect = RECT::default();
        GetWindowRect(taskbar, &mut taskbar_rect).ok()?;
        let wide =
            (taskbar_rect.right - taskbar_rect.left).max(taskbar_rect.bottom - taskbar_rect.top);
        ((rect.right - rect.left) < wide / 2 && (rect.bottom - rect.top) < wide / 2)
            .then_some((window, rect))
    }
}

/// Where a tray icon near the right end of the primary display's taskbar
/// would be, for test instances, which open the flyouts without the shell.
pub fn sample_anchor() -> Anchor {
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let scale = |logical: i32| {
        logical * unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96) as i32 / 96
    };
    let (work, whole) = (info.rcWork, info.rcMonitor);
    Anchor {
        icon: [
            work.right - scale(160),
            whole.bottom - scale(40),
            work.right - scale(136),
            whole.bottom - scale(8),
        ],
        work: [work.left, work.top, work.right, work.bottom],
        monitor: [whole.left, whole.top, whole.right, whole.bottom],
        scale: unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() }.max(96) as f32 / 96.,
        overflow: None,
        aside: None,
    }
}

fn tray_callback(app: &Host, hwnd: HWND, w: WPARAM, l: LPARAM) {
    let version_4 = RUNTIME.version_4.load(Ordering::Relaxed);
    let Some(action) = tray_action((l.0 as u32) & 0xffff, version_4) else {
        return;
    };
    // Version 4 gives the anchor point with the event; otherwise the pointer.
    let point = if version_4 {
        POINT {
            x: (w.0 & 0xffff) as u16 as i16 as i32,
            y: ((w.0 >> 16) & 0xffff) as u16 as i16 as i32,
        }
    } else {
        let mut point = POINT::default();
        let _ = unsafe { GetCursorPos(&mut point) };
        point
    };
    let close_card = || dismiss_card(app, Some(hwnd));
    match action {
        TrayAction::Toggle => {
            close_card();
            toggle_main_by_click(app);
        }
        TrayAction::KeyToggle => {
            let mut last = RUNTIME.key_select.lock().unwrap();
            if last.is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(300)) {
                return;
            }
            *last = Some(Instant::now());
            drop(last);
            toggle_main_by_click(app);
        }
        TrayAction::Context => {
            close_card();
            if app.settings().get().tray_menu == TrayMenu::Menu {
                tray_menu(app, hwnd);
            } else {
                app.emit(HostEvent::TrayPanel(tray_anchor_at(hwnd, point)));
            }
        }
        TrayAction::CardOpen => {
            if app.settings().get().tray_card {
                delay_card(hwnd, tray_anchor_at(hwnd, point));
            }
        }
        TrayAction::CardClose => close_card(),
        TrayAction::Warm => warm_flyouts(true),
        TrayAction::Press => mark_right_press(),
        TrayAction::Notification => {
            close_card();
            // The dialog first: the window coming back then finds it open
            // and says nothing about the background refresh rate.
            app.emit(HostEvent::ShowUpdate);
            show_main(app);
        }
    }
}

fn apply_standby(paused: bool) {
    if let Some(app) = RUNTIME.host.get() {
        app.app().sampler.send(Control::Standby(paused));
        if let Some(worker) = RUNTIME.tray.lock().unwrap().as_ref() {
            worker.set_standby(paused);
        }
        if let Some(monitor) = RUNTIME.taskbar.lock().unwrap().as_ref() {
            monitor.power_changed();
        }
    }
}

pub(crate) fn sync_history_power() {
    if let Some(app) = RUNTIME.host.get() {
        let settings = app.settings().get();
        if let Some(paused) = crate::memory_report::recording_changed(
            settings.history && !app.settings().unread(),
            settings.history_screen_off_on_ac,
        ) {
            apply_standby(paused);
        }
    }
}

pub(super) unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_DISPLAYCHANGE {
        super::displays::forget();
    }
    let _work = gpui_windows::ui_activity::subclass_dispatch(message);
    if let Some(paused) = crate::memory_report::message(hwnd, message, w, l) {
        apply_standby(paused);
    }
    if let Some(app) = RUNTIME.host.get() {
        if message != 0
            && message == taskbar_created_message()
            && let Some(worker) = RUNTIME.tray.lock().unwrap().clone()
        {
            worker.recreate();
        }
        if message == TRAY_MESSAGE {
            tray_callback(app, hwnd, w, l);
            return LRESULT(0);
        }
        if message == WM_TIMER && w.0 == CARD_TIMER {
            card_due(app, hwnd);
            return LRESULT(0);
        }
        if message == taskbar::MESSAGE {
            if let Some(action) = taskbar::Action::from(w.0) {
                taskbar_action(app, action);
            }
            return LRESULT(0);
        }
        if message == WM_CLOSE {
            let settings = app.settings().get();
            let takes = settings.closing_takes();
            if settings.close_to_tray {
                if let Some(window) = app.get_window("main") {
                    hide_main(&window);
                }
            } else if takes.any() {
                // The monitors would go with Argus: the interface asks
                // whether to keep it running instead.
                app.emit(HostEvent::CloseQuits(takes));
            } else {
                app.exit(0);
            }
            return LRESULT(0);
        }
        if message == WM_SETFOCUS {
            app.app().sampler.send(Control::Refresh);
            super::hotkey::retry_failed(app);
        }
        if message == WM_KILLFOCUS {
            app.emit(HostEvent::Blur);
        }
        if message == WM_SETTINGCHANGE {
            sync_system_theme(app);
            // The taskbar's theme can change apart from the apps'.
            if let Some(worker) = RUNTIME.tray.lock().unwrap().clone() {
                worker.taskbar(taskbar_light());
            }
        }
    }
    let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
    // GPUI resets DWMWA_USE_IMMERSIVE_DARK_MODE to the system appearance on
    // `ImmersiveColorSet`, which flips the Mica backdrop behind an explicit
    // theme while text and ClearType keep the chosen theme. Reassert Argus's
    // frame theme synchronously before the message returns.
    if message == WM_SETTINGCHANGE
        && w.0 == 0
        && is_immersive_color_set(l)
        && let Some(app) = RUNTIME.host.get()
    {
        sync_frame_theme(app, hwnd);
    }
    // A fade reports the completed change itself (window_motion).
    if message == WM_WINDOWPOSCHANGED && !crate::window_motion::changing_visibility() {
        resync_visibility(hwnd);
    }
    result
}

/// Whether `WM_SETTINGCHANGE`'s `lParam` names `ImmersiveColorSet`.
fn is_immersive_color_set(l: LPARAM) -> bool {
    if l.0 == 0 {
        return false;
    }
    let parameter = PCWSTR::from_raw(l.0 as _);
    unsafe {
        !parameter.is_null()
            && !parameter.is_empty()
            && parameter
                .to_string()
                .is_ok_and(|name| name.eq_ignore_ascii_case("ImmersiveColorSet"))
    }
}

#[cfg(test)]
mod tray_action_tests {
    use super::{NIN_KEYSELECT, TrayAction, tray_action};
    use windows::Win32::UI::Shell::{
        NIN_BALLOONHIDE, NIN_BALLOONSHOW, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NIN_POPUPCLOSE,
        NIN_POPUPOPEN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    };

    #[test]
    fn a_right_click_opens_once_with_either_callback_version() {
        assert_eq!(tray_action(WM_RBUTTONUP, true), None);
        assert_eq!(tray_action(WM_CONTEXTMENU, true), Some(TrayAction::Context));
        assert_eq!(tray_action(WM_RBUTTONUP, false), Some(TrayAction::Context));
        for version_4 in [true, false] {
            assert_eq!(
                tray_action(WM_LBUTTONUP, version_4),
                Some(TrayAction::Toggle)
            );
            assert_eq!(tray_action(WM_LBUTTONDOWN, version_4), None);
            assert_eq!(
                tray_action(WM_RBUTTONDOWN, version_4),
                Some(TrayAction::Press)
            );
            assert_eq!(tray_action(WM_MOUSEMOVE, version_4), Some(TrayAction::Warm));
        }
        assert_eq!(
            tray_action(NIN_KEYSELECT, true),
            Some(TrayAction::KeyToggle)
        );
        assert_eq!(tray_action(NIN_POPUPOPEN, true), Some(TrayAction::CardOpen));
        assert_eq!(
            tray_action(NIN_POPUPCLOSE, true),
            Some(TrayAction::CardClose)
        );
        assert_eq!(
            tray_action(NIN_BALLOONUSERCLICK, true),
            Some(TrayAction::Notification)
        );
        // Shown, closed or timed out by itself: nothing to do.
        for event in [NIN_BALLOONSHOW, NIN_BALLOONHIDE, NIN_BALLOONTIMEOUT] {
            assert_eq!(tray_action(event, true), None);
        }
    }

    #[test]
    fn immersive_color_set_matches_only_theme_setting_changes() {
        use super::is_immersive_color_set;
        use crate::shell::wide;
        use windows::Win32::Foundation::LPARAM;

        assert!(!is_immersive_color_set(LPARAM(0)));

        let empty = wide("");
        assert!(!is_immersive_color_set(LPARAM(empty.as_ptr() as isize)));

        let other = wide("Environment");
        assert!(!is_immersive_color_set(LPARAM(other.as_ptr() as isize)));

        let exact = wide("ImmersiveColorSet");
        assert!(is_immersive_color_set(LPARAM(exact.as_ptr() as isize)));

        let mixed = wide("immersivecolorset");
        assert!(is_immersive_color_set(LPARAM(mixed.as_ptr() as isize)));
    }

    #[test]
    fn dark_frame_restores_explicit_theme_after_system_override() {
        use crate::shell::dark_frame;
        use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmGetWindowAttribute};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
        };
        use windows::core::w;

        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("argus-dwm-theme-test"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                160,
                120,
                None,
                None,
                None,
                None,
            )
            .expect("hidden test window")
        };

        let read_dark = || -> i32 {
            let mut value: i32 = -1;
            unsafe {
                DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    (&raw mut value).cast(),
                    std::mem::size_of::<i32>() as u32,
                )
                .expect("read DWMWA_USE_IMMERSIVE_DARK_MODE");
            }
            value
        };

        // Simulate GPUI flipping a fixed light window to dark on ImmersiveColorSet,
        // then reasserting the chosen light frame (and vice versa).
        dark_frame(hwnd, true);
        assert_eq!(read_dark(), 1);
        dark_frame(hwnd, false);
        assert_eq!(read_dark(), 0);
        dark_frame(hwnd, true);
        assert_eq!(read_dark(), 1);

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
