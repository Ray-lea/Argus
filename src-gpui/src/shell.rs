//! Native window lifecycle, backdrop, tray, the taskbar monitor and
//! visibility-driven sampling.
pub(crate) mod desk;
pub(crate) mod displays;
pub(crate) mod flyout;
mod taskbar;
mod taskbar_draw;
mod tray;
mod tray_anchor;
mod tray_icon;
mod tray_identity;
use crate::{
    native_runtime::{Host, HostEvent, NativeWindow, RestoredInfo},
    sampler::{Control, WindowState},
    settings::{Settings, TaskbarMonitor, Theme, TrayIcon, TrayMenu},
};
use argus_core::tr;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering},
};
use std::time::Instant;
pub(crate) use taskbar_draw::{Group as TaskbarGroup, Look as TaskbarLook};
pub(crate) use tray_anchor::Anchor;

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

pub(crate) fn round_corners(hwnd: HWND) {
    unsafe {
        let round = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
    }
}

pub(crate) fn is_visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd).as_bool() }
}
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{GUID, PCWSTR, w},
};
static HOST: OnceLock<Host> = OnceLock::new();
static VIEW: AtomicU8 = AtomicU8::new(WindowState::Hidden as u8);
static HAS_SHOWN: AtomicBool = AtomicBool::new(false);
static AWAY: Mutex<Option<(bool, Option<Instant>)>> = Mutex::new(None);
static UPDATE: Mutex<Option<String>> = Mutex::new(None);
static TRAY: Mutex<Option<Arc<tray::Worker>>> = Mutex::new(None);
/// The taskbar monitor, while it is turned on.
static TASKBAR: Mutex<Option<taskbar::Monitor>> = Mutex::new(None);
/// The tray icon's identity, for finding it on screen.
static TRAY_ID: OnceLock<GUID> = OnceLock::new();
/// The shell took `NOTIFYICON_VERSION_4`: callbacks carry the event in the
/// low word and the anchor point in `wParam`, and a right click arrives as
/// `WM_CONTEXTMENU`.
static VERSION_4: AtomicBool = AtomicBool::new(false);
/// When the keyboard last selected the icon; the shell can report one
/// press twice.
static KEY_SELECT: Mutex<Option<Instant>> = Mutex::new(None);
/// When the right button last went down on the tray icon or the taskbar
/// monitor: the right click that follows closes a panel that was open then.
static RIGHT_PRESS: Mutex<Option<Instant>> = Mutex::new(None);
/// The hover card waits this long after the shell reports the pointer
/// resting on the tray icon (`NIN_POPUPOPEN`), so that a pointer passing
/// over the icon opens nothing.
const CARD_DELAY_MS: u32 = 400;
/// The main window's timer for the hover card, and where it opens.
const CARD_TIMER: usize = 0x4152_4344;
static CARD_DUE: Mutex<Option<Anchor>> = Mutex::new(None);

/// The hover card opens beside `anchor` once the pointer has rested a
/// little longer, unless `cancel_card` comes first.
fn delay_card(hwnd: HWND, anchor: Anchor) {
    *CARD_DUE.lock().unwrap() = Some(anchor);
    unsafe {
        SetTimer(Some(hwnd), CARD_TIMER, CARD_DELAY_MS, None);
    }
}

/// The hover card's wait ends: it opens, unless it was cancelled meanwhile.
fn card_due(app: &Host, hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), CARD_TIMER);
    }
    if let Some(anchor) = CARD_DUE.lock().unwrap().take() {
        app.emit(HostEvent::TrayCard {
            open: true,
            anchor: Some(anchor),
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
        cancel_card(hwnd);
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    }
}

/// The pointer left the icon, or clicked it: a card on its way stays away.
fn cancel_card(hwnd: HWND) {
    if CARD_DUE.lock().unwrap().take().is_some() {
        unsafe {
            let _ = KillTimer(Some(hwnd), CARD_TIMER);
        }
    }
}

/// When the right button last went down on the tray icon or the taskbar
/// monitor.
pub fn right_press() -> Option<Instant> {
    *RIGHT_PRESS.lock().unwrap()
}
/// The right button went down on the tray icon or the taskbar monitor (the
/// tests' `trayPress`).
pub fn mark_right_press() {
    *RIGHT_PRESS.lock().unwrap() = Some(Instant::now());
}
/// Whether `message` comes from the system's pointer while this instance
/// leaves it out: a test instance answers its test controls alone, so the
/// pointer of whoever uses the desktop neither hovers nor clicks its windows
/// (`gpui::set_windows_system_pointer_ignored`; GPUI's own windows do the
/// same in the platform). For the windows Argus handles the pointer of itself.
pub(crate) fn ignores_pointer(message: u32) -> bool {
    gpui_kit::gpui::windows_system_pointer_ignored()
        && matches!(
            message,
            WM_MOUSEACTIVATE
                | WM_MOUSEMOVE
                | windows::Win32::UI::Controls::WM_MOUSELEAVE
                | WM_LBUTTONDOWN
                | WM_LBUTTONUP
                | WM_LBUTTONDBLCLK
                | WM_RBUTTONDOWN
                | WM_RBUTTONUP
                | WM_RBUTTONDBLCLK
                | WM_MBUTTONDOWN
                | WM_MBUTTONUP
                | WM_MOUSEWHEEL
                | WM_MOUSEHWHEEL
                | WM_CONTEXTMENU
        )
}
/// The answer to a message [`ignores_pointer`] leaves out: no activation and
/// the click dropped, nothing for the rest.
pub(crate) fn ignored_pointer(message: u32) -> LRESULT {
    LRESULT(if message == WM_MOUSEACTIVATE {
        MA_NOACTIVATEANDEAT as isize
    } else {
        0
    })
}
const TRAY_MESSAGE: u32 = WM_APP + 82;
const BADGE_COLOR: [u8; 4] = [0x38, 0xBD, 0xF8, 0xFF];

/// Fault injection stays inside an explicitly isolated test instance.
pub(crate) fn test_tray_delay() -> Option<std::time::Duration> {
    static DELAY: OnceLock<Option<std::time::Duration>> = OnceLock::new();
    *DELAY.get_or_init(|| {
        let args: Vec<_> = std::env::args().collect();
        if !args.iter().any(|arg| arg == "--test")
            || !args.windows(2).any(|pair| {
                pair[0] == "--identifier" && pair[1].starts_with("dev.argus.taskmanager.test.")
            })
        {
            return None;
        }
        let millis = std::env::var("ARGUS_TEST_TRAY_DELAY_MS")
            .ok()?
            .parse::<u64>()
            .ok()?;
        (1..=10_000)
            .contains(&millis)
            .then(|| std::time::Duration::from_millis(millis))
    })
}

fn notify_icon(message: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    if let Some(delay) = test_tray_delay() {
        std::thread::sleep(delay);
        return true;
    }
    unsafe { Shell_NotifyIconW(message, data).as_bool() }
}

pub fn draw_badge(rgba: &mut [u8], size: u32, color: [u8; 4]) {
    if size < 12 || rgba.len() < (size * size * 4) as usize {
        return;
    }
    let s = size as f32;
    let cx = s * 0.76;
    let cy = s * 0.76;
    let r_inner = (s * 0.19).max(2.0);
    let r_outer = r_inner + (s * 0.06).max(1.0);
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r_outer + 0.5 {
                continue;
            }
            let outer_cov = (r_outer + 0.5 - dist).clamp(0.0, 1.0);
            let inner_cov = (r_inner + 0.5 - dist).clamp(0.0, 1.0);
            let ring_cov = (outer_cov - inner_cov).clamp(0.0, 1.0);
            let src_r = (color[0] as f32 * inner_cov + 15.0 * ring_cov) / outer_cov.max(1e-5);
            let src_g = (color[1] as f32 * inner_cov + 23.0 * ring_cov) / outer_cov.max(1e-5);
            let src_b = (color[2] as f32 * inner_cov + 42.0 * ring_cov) / outer_cov.max(1e-5);
            let src_a = (color[3] as f32 / 255.0) * outer_cov;
            let idx = ((y * size + x) * 4) as usize;
            let dst_a = rgba[idx + 3] as f32 / 255.0;
            let out_a = src_a + dst_a * (1.0 - src_a);
            if out_a > 0.0 {
                rgba[idx] = ((src_r * src_a + rgba[idx] as f32 * dst_a * (1.0 - src_a)) / out_a)
                    .round() as u8;
                rgba[idx + 1] = ((src_g * src_a + rgba[idx + 1] as f32 * dst_a * (1.0 - src_a))
                    / out_a)
                    .round() as u8;
                rgba[idx + 2] = ((src_b * src_a + rgba[idx + 2] as f32 * dst_a * (1.0 - src_a))
                    / out_a)
                    .round() as u8;
                rgba[idx + 3] = (out_a * 255.0).round() as u8;
            }
        }
    }
}

/// The app icon at the notification area's size. LoadIcon would give the
/// large size, which the shell and `create_badged_icon` shrink until the dots
/// run together; at this size Windows picks the icon's pixel master for it.
/// Shared, so the repeated loads on every update return the same handle.
unsafe fn base_tray_icon() -> windows::core::Result<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16);
        LoadImageW(
            Some(GetModuleHandleW(None)?.into()),
            PCWSTR(1usize as _),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
        .map(|icon| HICON(icon.0))
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
    }
}

unsafe fn create_badged_icon(base: HICON) -> Option<HICON> {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(color_bmp) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        if bits.is_null() {
            let _ = DeleteObject(color_bmp.into());
            let _ = DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, color_bmp.into());
        let _ = DrawIconEx(dc, 0, 0, base, size as i32, size as i32, 0, None, DI_NORMAL);
        let slice = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (size * size * 4) as usize);
        for px in slice.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        draw_badge(slice, size, BADGE_COLOR);
        for px in slice.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let mask_bmp = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let icon_info = ICONINFO {
            fIcon: windows::core::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&icon_info).ok();
        let _ = DeleteObject(mask_bmp.into());
        let _ = DeleteObject(color_bmp.into());
        icon
    }
}
/// An icon from straight RGBA pixels, `size` square.
fn icon_from_rgba(rgba: &[u8], size: u32) -> Option<HICON> {
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() || rgba.len() != (size * size * 4) as usize {
            let _ = DeleteObject(color.into());
            return None;
        }
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u8>(), rgba.len());
        for (to, from) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(rgba.as_chunks::<4>().0)
        {
            *to = [from[2], from[1], from[0], from[3]];
        }
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: windows::core::BOOL(1),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        })
        .ok();
        let _ = DeleteObject(mask.into());
        let _ = DeleteObject(color.into());
        icon
    }
}

/// The coverage of `text` set in bold Segoe UI of `font` pixels, centred in
/// `rect` on a `size` square: grey-scale antialiasing drawn white on black,
/// one byte per pixel.
fn text_coverage(text: &str, size: u32, rect: tray_icon::Rect, font: f32) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
        else {
            let _ = DeleteDC(dc);
            return None;
        };
        let face = wide("Segoe UI");
        let mut name = [0u16; 32];
        name[..face.len()].copy_from_slice(&face);
        let font = CreateFontIndirectW(&LOGFONTW {
            lfHeight: -(font.round() as i32).max(1),
            lfWeight: FW_BOLD.0 as i32,
            lfQuality: ANTIALIASED_QUALITY,
            lfFaceName: name,
            ..Default::default()
        });
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00ff_ffff));
        let mut area = RECT {
            left: rect[0].round() as i32,
            top: rect[1].round() as i32,
            right: rect[2].round() as i32,
            bottom: rect[3].round() as i32,
        };
        let mut text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut text,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        let _ = GdiFlush();
        let coverage = (!bits.is_null()).then(|| {
            std::slice::from_raw_parts(bits.cast::<u8>(), (size * size * 4) as usize)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| pixel[1])
                .collect()
        });
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        coverage
    }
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

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
/// Opens a web address in the default browser, from a command thread. The
/// shell hands it to the browser directly: a new `explorer.exe` process
/// would start first and pass it on to the running shell, a noticeable wait
/// before the page appears.
pub fn open_url(url: &str) -> Result<(), String> {
    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    };
    use windows::core::HSTRING;
    // Shell extensions that handle the address may need COM on this thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    // The click that asked for it lets a browser already running come forward
    // with the page.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    let file = HSTRING::from(url);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    let opened = unsafe { ShellExecuteExW(&mut info) }.map_err(|e| e.to_string());
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    opened
}

pub fn app_title() -> String {
    argus_app::config::app_title()
}
pub fn animations_enabled() -> bool {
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
pub fn show_main(app: &Host) {
    if let Some(window) = app.get_window("main") {
        if let Ok(hwnd) = window.hwnd() {
            crate::window_state::prepare_show(hwnd);
            crate::window_motion::show(hwnd);
        }
        let _ = window.set_focus();
    }
    crate::hotkey::retry_failed(app);
}
pub fn hide_main(window: &NativeWindow) {
    if let Ok(hwnd) = window.hwnd() {
        crate::window_motion::hide(hwnd);
    }
    crate::hotkey::resume_if_suspended(window.app_handle());
}
/// The hotkey: hides the window when it is the one in use, or else shows
/// it in front.
pub fn toggle_main(app: &Host) {
    toggle(app, false);
}
/// A click on the tray icon or the taskbar monitor: hides the window when
/// it can be seen (no other window covers it) or is the one in use, and
/// shows it in front when covered, minimized, hidden or on another virtual
/// desktop. Which window is the foreground one says little here: a click
/// on the taskbar makes the taskbar the foreground window, and one on the
/// monitor, a child window that does not take activation, may leave none.
pub fn toggle_main_by_click(app: &Host) {
    toggle(app, true);
}
fn toggle(app: &Host, click: bool) {
    let Some(window) = app.get_window("main") else {
        return;
    };
    let shown = window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(false)
        && window
            .hwnd()
            .is_ok_and(|hwnd| !crate::activation::cloaked(hwnd));
    let seen = || {
        click
            && window
                .hwnd()
                .is_ok_and(|hwnd| !crate::activation::covered(hwnd))
    };
    if shown && !crate::window_motion::is_leaving() && (was_active(&window) || seen()) {
        hide_main(&window);
    } else {
        show_main(app);
    }
}
/// The last window to take the foreground that is not the taskbar's: the
/// application the user was in before clicking the taskbar.
static ACTIVE_APP: AtomicIsize = AtomicIsize::new(0);

/// Whether the main window is the active one, or was until the click that
/// asks for it: a click on the tray icon or the taskbar monitor makes the
/// taskbar the foreground window first.
fn was_active(window: &NativeWindow) -> bool {
    let Ok(main) = window.hwnd() else {
        return false;
    };
    let foreground = unsafe { GetForegroundWindow() };
    active_before(
        main.0 as isize,
        foreground.0 as isize,
        // None while activation moves: the last window before stands.
        foreground.is_invalid() || is_taskbar(foreground),
        ACTIVE_APP.load(Ordering::Relaxed),
    )
}

/// Whether `main` was active: it is the foreground window, or the taskbar
/// is and `main` was the last other window before it.
fn active_before(main: isize, foreground: isize, taskbar: bool, last_app: isize) -> bool {
    foreground == main || (taskbar && last_app == main)
}

/// Whether `window` belongs to a taskbar: one of the shell's taskbars or
/// its hidden icons flyout (its class differs between Windows versions).
fn is_taskbar(window: HWND) -> bool {
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    let root = if root.is_invalid() { window } else { root };
    let mut class = [0u16; 64];
    let length = unsafe { GetClassNameW(root, &mut class) } as usize;
    matches!(
        String::from_utf16_lossy(&class[..length]).as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "TopLevelWindowForOverflowXamlIsland"
            | "NotifyIconOverflowWindow"
    )
}

/// Follows the foreground window for `was_active`, from now on.
fn watch_active_app() {
    use windows::Win32::UI::Accessibility::SetWinEventHook;
    static WATCHING: AtomicBool = AtomicBool::new(false);
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    let foreground = unsafe { GetForegroundWindow() };
    if !is_taskbar(foreground) {
        ACTIVE_APP.store(foreground.0 as isize, Ordering::Relaxed);
    }
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(active_app_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
}

unsafe extern "system" fn active_app_changed(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if !window.is_invalid() && !is_taskbar(window) {
        let root = unsafe { GetAncestor(window, GA_ROOT) };
        let root = if root.is_invalid() { window } else { root };
        ACTIVE_APP.store(root.0 as isize, Ordering::Relaxed);
    }
}

pub fn window_state(hwnd: HWND) -> WindowState {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            WindowState::Hidden
        } else if IsIconic(hwnd).as_bool() {
            WindowState::Minimized
        } else {
            WindowState::Shown
        }
    }
}
pub fn started_hidden(shown_when_ready: bool) {
    *AWAY.lock().unwrap() = Some((true, (!shown_when_ready).then(Instant::now)));
}
pub fn resync_visibility(hwnd: HWND) {
    let next = window_state(hwnd);
    let before = VIEW.swap(next as u8, Ordering::Relaxed);
    if before == next as u8 {
        return;
    }
    if next == WindowState::Shown {
        let first_show = !HAS_SHOWN.swap(true, Ordering::Relaxed);
        if let Some(app) = HOST.get() {
            let away = AWAY.lock().unwrap().take();
            app.app().sampler.send(Control::Refresh);
            app.emit(HostEvent::Restored(RestoredInfo {
                from: if away.is_some_and(|a| a.0) {
                    "tray".into()
                } else {
                    "minimized".into()
                },
                away_ms: away
                    .and_then(|a| a.1)
                    .map_or(0, |i| i.elapsed().as_millis() as u64),
                first_show: Some(first_show),
            }));
        }
    } else {
        *AWAY.lock().unwrap() = Some((next == WindowState::Hidden, Some(Instant::now())));
        // In the tray, the tray's flyouts are the window: have theirs ready.
        if next == WindowState::Hidden {
            warm_flyouts(false);
        }
    }
}
/// When the interface was last asked to make the flyout window ahead of use.
static WARMED: Mutex<Option<Instant>> = Mutex::new(None);
/// Asks the interface to make the tray's flyout window ahead of use: `soon`
/// when one may be asked for in a moment (the pointer reached the icon),
/// otherwise once it is idle. A pointer moving over the icon asks at most
/// once a second; the interface ignores the request once the window exists.
fn warm_flyouts(soon: bool) {
    if soon {
        let mut warmed = WARMED.lock().unwrap();
        if warmed.is_some_and(|at| at.elapsed() < std::time::Duration::from_secs(1)) {
            return;
        }
        *warmed = Some(Instant::now());
    }
    if let Some(app) = HOST.get() {
        app.emit(HostEvent::TrayWarm { soon });
    }
}
pub fn follow_visibility(window: &NativeWindow) {
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let _ = HOST.set(window.app_handle().clone());
    watch_active_app();
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(procedure), 0x415247, 0);
    }
    let state = window_state(hwnd);
    VIEW.store(state as u8, Ordering::Relaxed);
    HAS_SHOWN.store(state == WindowState::Shown, Ordering::Relaxed);
}

pub fn supports_mica() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(detect_mica)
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
        let args: Vec<_> = std::env::args().collect();
        (args.iter().any(|arg| arg == "--test")
            && args.windows(2).any(|pair| {
                pair[0] == "--identifier" && pair[1].starts_with("dev.argus.taskmanager.test.")
            }))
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
    static BUILD: OnceLock<Option<u32>> = OnceLock::new();
    *BUILD.get_or_init(|| {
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
    let dark = i32::from(dark(theme));
    if let Some(window) = app.get_window("main")
        && let Ok(hwnd) = window.hwnd()
    {
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark as *const i32).cast(),
                4,
            );
        }
    }
    app.emit(HostEvent::ThemeChanged { dark: dark != 0 });
}
pub fn apply_language(app: &Host) {
    if let Some(window) = app.get_window("main") {
        let _ = window.set_title(&app_title());
    }
    set_tray_tooltip(app, &app_title());
    app.emit(HostEvent::LanguageChanged);
}
pub fn tray_tooltip(usage: &str) -> String {
    format!("{}\n{usage}", app_title())
}
pub fn build_tray(app: &Host) -> anyhow::Result<()> {
    if app.exit_code().is_some() {
        return Ok(());
    }
    let Some(window) = app.get_window("main") else {
        return Ok(());
    };
    let hwnd = window.hwnd()?.0 as isize;
    let mut slot = TRAY.lock().unwrap();
    if let Some(worker) = slot.as_ref() {
        worker.recreate();
        return Ok(());
    }
    let guid = tray_identity::guid(&app.config().identifier, &std::env::current_exe()?);
    let _ = TRAY_ID.set(guid);
    let mut native = NativeTray {
        hwnd,
        guid,
        badge: None,
        generation: None,
        live: None,
        runner: None,
        notified: 0,
    };
    let settings = app.settings().get();
    let initial = tray::Update {
        title: app_title(),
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
    worker.badge(UPDATE.lock().unwrap().is_some());
    *slot = Some(Arc::new(worker));
    drop(slot);
    // Started in the tray: have the flyout window ready.
    if !window.is_visible().unwrap_or(true) {
        warm_flyouts(false);
    }
    Ok(())
}
pub fn shutdown(_app: &Host) {
    if let Some(monitor) = TASKBAR.lock().unwrap().take() {
        monitor.close(std::time::Duration::from_millis(200));
    }
    if let Some(worker) = TRAY.lock().unwrap().take() {
        worker.shutdown(std::time::Duration::from_millis(100));
    }
}
/// Puts the taskbar monitor on the taskbar, takes it off, or moves it, as
/// its settings say. A test instance (`--test`) puts it on a stand-in
/// taskbar of its own and never touches the shell's.
pub fn apply_taskbar_monitor(app: &Host, monitor: &TaskbarMonitor) {
    let mut running = TASKBAR.lock().unwrap();
    if !monitor.enabled {
        // Waited for outside the lock: the interface hands it readings.
        let stopping = running.take();
        drop(running);
        if let Some(stopping) = stopping {
            stopping.close(std::time::Duration::from_millis(200));
        }
        return;
    }
    let look = TaskbarLook::from(monitor);
    if let Some(running) = running.as_ref() {
        running.place(monitor.place, look, monitor.display.clone());
        return;
    }
    let Some(main) = app.get_window("main").and_then(|window| window.hwnd().ok()) else {
        return;
    };
    let test = std::env::args().any(|arg| arg == "--test");
    match taskbar::Monitor::spawn(main, monitor.place, look, monitor.display.clone(), test) {
        Ok(started) => *running = Some(started),
        Err(error) => argus_core::diagnostics::warn(
            "taskbar monitor creation",
            argus_core::diagnostics::io(&error),
        ),
    }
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
    if let Some(monitor) = TASKBAR.lock().unwrap().as_ref() {
        monitor.look();
    }
    true
}
/// New readings for the taskbar monitor, one group per metric it shows.
pub fn set_taskbar_readings(groups: Vec<TaskbarGroup>) {
    if let Some(monitor) = TASKBAR.lock().unwrap().as_ref() {
        monitor.readings(groups);
    }
}
/// Where the taskbar monitor's panel opens: over the monitor, as a tray
/// flyout over the tray icon; none while the monitor does not show.
pub fn taskbar_monitor_anchor() -> Option<Anchor> {
    let [left, top, right, bottom] = taskbar::shown_rect()?;
    Some(anchor_around(RECT {
        left,
        top,
        right,
        bottom,
    }))
}
/// A taskbar's colour, as `0x00bbggrr`: the test stand-in's, and the
/// ground of the monitor's previews.
pub fn taskbar_color(light: bool) -> u32 {
    if light { 0x00f3_f3f3 } else { 0x0020_2020 }
}
/// The taskbar monitor's look in `look` with `groups`, as it would show
/// on the taskbar at `scale` (light or dark, `light`): an opaque image on
/// the taskbar's colour, straight BGRA, its width and height in pixels.
pub fn taskbar_preview(
    groups: &[TaskbarGroup],
    look: TaskbarLook,
    light: bool,
    scale: f32,
) -> Option<(u32, u32, Vec<u8>)> {
    use std::cell::RefCell;
    thread_local! {
        static PAINTER: RefCell<Option<taskbar_draw::Painter>> = const { RefCell::new(None) };
    }
    let font = taskbar_draw::font_size(scale * look.size.factor());
    PAINTER.with_borrow_mut(|painter| {
        if painter.as_ref().is_none_or(|painter| painter.font != font) {
            *painter = taskbar_draw::Painter::new(font);
        }
        let painter = painter.as_ref()?;
        // Laid out as on Windows 11's 48 px taskbar, then cut to the middle
        // band where every style's readings lie (44 px at Large so its 44 px
        // curve tiles and two rows stay whole, 40 px otherwise).
        let height = (48. * scale).round() as i32;
        let layout = taskbar_draw::lay_out(groups, height, scale, look, painter, None);
        let pixels = painter.paint(&layout, light, false, scale)?;
        let trim = if look.size == crate::settings::TaskbarSize::Large {
            2.
        } else {
            4.
        };
        let cut = ((trim * scale).round() as i32).clamp(0, height / 2 - 1);
        let row = layout.width as usize * 4;
        let mut pixels = pixels[cut as usize * row..(height - cut) as usize * row].to_vec();
        let [red, green, blue, _] = taskbar_color(light).to_le_bytes();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let clear = 1. - f32::from(pixel[3]) / 255.;
            for (channel, ground) in pixel.iter_mut().zip([blue, green, red]) {
                *channel = (f32::from(*channel) + f32::from(ground) * clear).round() as u8;
            }
            pixel[3] = 255;
        }
        Some((layout.width as u32, (height - 2 * cut) as u32, pixels))
    })
}
/// The taskbar monitor's window on screen, physical pixels (left, top,
/// right, bottom), while it shows.
pub fn taskbar_monitor_rect() -> Option<[i32; 4]> {
    taskbar::shown_rect()
}

/// The display the taskbar monitor was put on (empty for the primary one)
/// and whether the primary display's taskbar stands in for its; none while
/// it is not shown.
pub fn taskbar_monitor_on() -> Option<(String, bool)> {
    taskbar::shown_on()
}
pub fn set_tray_tooltip(_app: &Host, text: &str) {
    if let Some(worker) = TRAY.lock().unwrap().clone() {
        worker.title(text);
    }
}
/// A tray flyout is open: it shows live readings, so sampling keeps the
/// shown window's pace meanwhile.
static FLYOUT: AtomicBool = AtomicBool::new(false);
pub fn set_flyout_open(open: bool) {
    FLYOUT.store(open, Ordering::Relaxed);
}
/// The desktop monitor shows live readings, as does the taskbar monitor
/// (`taskbar::live`): sampling keeps the shown window's pace meanwhile.
static DESKTOP_MONITOR: AtomicBool = AtomicBool::new(false);
pub fn set_desktop_monitor_shown(shown: bool) {
    let before = DESKTOP_MONITOR.swap(shown, Ordering::Relaxed);
    // Shown while the window is away: a fresh sample at the faster pace.
    if shown
        && !before
        && let Some(app) = HOST.get()
    {
        app.app().sampler.send(Control::Refresh);
    }
}
/// The window's state as the sampler paces itself by it.
pub fn sampling_state(hwnd: HWND) -> WindowState {
    if FLYOUT.load(Ordering::Relaxed) || DESKTOP_MONITOR.load(Ordering::Relaxed) || taskbar::live()
    {
        WindowState::Shown
    } else {
        window_state(hwnd)
    }
}
/// A new sample for the tray: its tooltip, CPU load and memory use.
pub fn set_tray_reading(_app: &Host, text: &str, cpu: f64, memory: u8) {
    if let Some(worker) = TRAY.lock().unwrap().clone() {
        worker.reading(text, cpu.round().clamp(0., 100.) as u8, memory);
    }
}
/// The tray icon's look, its hover card and what a right click opens.
pub fn apply_tray(settings: &Settings) {
    if let Some(worker) = TRAY.lock().unwrap().clone() {
        worker.style(settings.tray_icon, !settings.tray_card);
    }
    if !settings.tray_card
        && let Some(app) = HOST.get()
    {
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    }
}
/// `text` in a fixed-size, null-terminated UTF-16 field, cut between characters.
fn fill_wide(field: &mut [u16], text: &str) {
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
    if let Some(worker) = TRAY.lock().unwrap().clone() {
        worker.notify(title, text);
    }
}
pub fn set_tray_update(_app: &Host, version: Option<&str>) {
    *UPDATE.lock().unwrap() = version.map(str::to_owned);
    if let Some(worker) = TRAY.lock().unwrap().clone() {
        worker.badge(version.is_some());
    }
}

/// The icon a tray update shows.
enum Live {
    /// The app's icon (with its badge).
    Logo,
    /// An icon already held by `NativeTray`.
    Same(HICON),
    /// A newly drawn live icon and its pixels.
    New(HICON, Vec<u8>),
    /// A newly drawn runner frame (`key`, `slot`, `icon`).
    Runner((u32, bool, u8, bool), usize, HICON),
}

/// The runner's five frames as `HICON`s for one `(size, light, tier, badge)`
/// state, so cycling frames at up to 40 Hz reuses handles without resampling
/// or GDI allocation on every tick.
struct RunnerIcons {
    key: (u32, bool, u8, bool),
    frames: [Option<isize>; tray_icon::FRAMES],
}

struct NativeTray {
    hwnd: isize,
    guid: GUID,
    badge: Option<isize>,
    generation: Option<u64>,
    /// The live icon shown, and the pixels it was made from: a sample that
    /// draws the same pixels keeps it.
    live: Option<(isize, Vec<u8>)>,
    /// Cached `HICON` handles for the five runner frames.
    runner: Option<RunnerIcons>,
    /// The number of the last notification the shell took (`tray::Notification`).
    notified: u64,
}

impl NativeTray {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: HWND(self.hwnd as _),
            uID: 1,
            uFlags: NIF_GUID,
            guidItem: self.guid,
            ..Default::default()
        }
    }

    fn write(&mut self, update: tray::Update) {
        self.write_with(update, notify_icon);
    }

    fn write_with(
        &mut self,
        update: tray::Update,
        mut notify: impl FnMut(NOTIFY_ICON_MESSAGE, &NOTIFYICONDATAW) -> bool,
    ) {
        let mut data = self.data();
        if update.closed {
            let _ = notify(NIM_DELETE, &data);
            return;
        }
        // A new live icon replaces the one shown only after the shell took it.
        let mut replaced_live = None;
        let mut replaced_runner = None;
        data.hIcon = match self.live_icon(&update) {
            Live::New(icon, pixels) => {
                replaced_live = Some((icon, pixels));
                icon
            }
            Live::Runner(key, slot, icon) => {
                replaced_runner = Some((key, slot, icon));
                icon
            }
            Live::Same(icon) => icon,
            Live::Logo => {
                let Ok(base) = (unsafe { base_tray_icon() }) else {
                    return;
                };
                if update.badge && self.badge.is_none() {
                    self.badge = unsafe { create_badged_icon(base) }.map(|icon| icon.0 as isize);
                }
                if update.badge {
                    self.badge.map(|icon| HICON(icon as _)).unwrap_or(base)
                } else {
                    base
                }
            }
        };
        data.uFlags |= NIF_MESSAGE | NIF_ICON | NIF_TIP;
        if update.tip {
            data.uFlags |= NIF_SHOWTIP;
        }
        data.uCallbackMessage = TRAY_MESSAGE;
        let title = wide(&update.title);
        let length = title.len().saturating_sub(1).min(data.szTip.len() - 1);
        data.szTip[..length].copy_from_slice(&title[..length]);
        // A notification the shell has not taken yet goes with this write.
        let notification = update
            .notification
            .as_ref()
            .filter(|notification| notification.number != self.notified);
        if let Some(notification) = notification {
            data.uFlags |= NIF_INFO;
            // No icon in the body: the notification's header shows the
            // program's own. Quiet time (a new account's first hour) holds it.
            data.dwInfoFlags = NIIF_NONE | NIIF_RESPECT_QUIET_TIME;
            fill_wide(&mut data.szInfoTitle, &notification.title);
            fill_wide(&mut data.szInfo, &notification.text);
        }
        let known = self.generation == Some(update.generation);
        let (first, retry) = if known {
            (NIM_MODIFY, NIM_ADD)
        } else {
            (NIM_ADD, NIM_MODIFY)
        };
        let added = if notify(first, &data) {
            Some(!known)
        } else if notify(retry, &data) {
            Some(known)
        } else {
            None
        };
        match replaced_live {
            Some((icon, pixels)) if added.is_some() => {
                self.clear_runner();
                self.set_live(Some((icon.0 as isize, pixels)));
            }
            Some((icon, _)) => unsafe {
                let _ = DestroyIcon(icon);
            },
            // Switched away from a single-image live icon: release it.
            None if added.is_some()
                && !matches!(
                    update.look,
                    TrayIcon::Load | TrayIcon::Share | TrayIcon::Number
                ) =>
            {
                self.set_live(None);
            }
            None => {}
        }
        match replaced_runner {
            Some((key, slot, icon)) if added.is_some() => {
                self.set_live(None);
                if self.runner.as_ref().is_none_or(|cached| cached.key != key) {
                    self.clear_runner();
                    self.runner = Some(RunnerIcons {
                        key,
                        frames: [None; tray_icon::FRAMES],
                    });
                }
                if let Some(previous) =
                    self.runner.as_mut().unwrap().frames[slot].replace(icon.0 as isize)
                {
                    unsafe {
                        let _ = DestroyIcon(HICON(previous as _));
                    }
                }
            }
            Some((_, _, icon)) => unsafe {
                let _ = DestroyIcon(icon);
            },
            None if added.is_some() && update.look != TrayIcon::Runner => self.clear_runner(),
            None => {}
        }
        match added {
            Some(added) => {
                if added {
                    // Version 4: the hover card, and the anchor point with each click.
                    let mut version = self.data();
                    version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                    VERSION_4.store(notify(NIM_SETVERSION, &version), Ordering::Relaxed);
                }
                self.generation = Some(update.generation);
                if let Some(notification) = notification {
                    self.notified = notification.number;
                }
            }
            None => {
                self.generation = None;
                argus_core::diagnostics::warn("tray update", "Shell_NotifyIconW returned false");
            }
        }
    }

    /// The live icon for `update`: a new one when its pixels changed, the
    /// one shown when they did not.
    fn live_icon(&mut self, update: &tray::Update) -> Live {
        let look = match update.look {
            TrayIcon::Logo => return Live::Logo,
            TrayIcon::Load => tray_icon::Look::Load,
            TrayIcon::Share => tray_icon::Look::Share,
            TrayIcon::Number => tray_icon::Look::Number,
            TrayIcon::Runner => tray_icon::Look::Runner,
        };
        let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
        if look == tray_icon::Look::Runner {
            let key = (
                size,
                update.light,
                tray_icon::memory_tier(update.memory),
                update.badge,
            );
            let slot = usize::from(update.frame) % tray_icon::FRAMES;
            if let Some(cached) = &self.runner
                && cached.key == key
                && let Some(icon) = cached.frames[slot]
            {
                return Live::Same(HICON(icon as _));
            }
            let spec = tray_icon::Spec {
                look,
                load: update.load,
                recent: update.recent,
                memory: update.memory,
                frame: slot as u8,
                light: update.light,
                badge: update.badge,
            };
            let pixels = tray_icon::render(spec, size, &|_, _, _| None);
            return match icon_from_rgba(&pixels, size) {
                Some(icon) => Live::Runner(key, slot, icon),
                None => Live::Logo,
            };
        }
        let spec = tray_icon::Spec {
            look,
            load: update.load,
            recent: update.recent,
            memory: update.memory,
            frame: update.frame,
            light: update.light,
            badge: update.badge,
        };
        let pixels = tray_icon::render(spec, size, &|text, rect, font| {
            text_coverage(text, size, rect, font)
        });
        if let Some((icon, shown)) = &self.live
            && *shown == pixels
        {
            return Live::Same(HICON(*icon as _));
        }
        match icon_from_rgba(&pixels, size) {
            Some(icon) => Live::New(icon, pixels),
            // Without a drawn icon the app's stands in.
            None => Live::Logo,
        }
    }

    fn set_live(&mut self, live: Option<(isize, Vec<u8>)>) {
        if let Some((icon, _)) = std::mem::replace(&mut self.live, live) {
            unsafe {
                let _ = DestroyIcon(HICON(icon as _));
            }
        }
    }

    fn clear_runner(&mut self) {
        if let Some(cached) = self.runner.take() {
            for icon in cached.frames.into_iter().flatten() {
                unsafe {
                    let _ = DestroyIcon(HICON(icon as _));
                }
            }
        }
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        self.set_live(None);
        self.clear_runner();
        if let Some(icon) = self.badge.take() {
            unsafe {
                let _ = DestroyIcon(HICON(icon as _));
            }
        }
    }
}

#[cfg(test)]
mod tray_tests {
    use super::{NativeTray, tray, tray_identity};
    use crate::settings::TrayIcon;
    use std::path::Path;
    use windows::Win32::UI::Shell::{
        NIF_GUID, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_RESPECT_QUIET_TIME,
        NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    };

    #[test]
    fn a_notification_goes_with_writes_until_the_shell_takes_it_and_then_never_again() {
        let mut icon = NativeTray {
            hwnd: 1,
            guid: tray_identity::guid(
                "dev.argus.taskmanager.test.tray",
                Path::new(r"C:\Argus\argus.exe"),
            ),
            badge: None,
            generation: None,
            live: None,
            runner: None,
            notified: 0,
        };
        let update = tray::Update {
            title: "Argus".into(),
            look: TrayIcon::Logo,
            notification: Some(tray::Notification {
                number: 1,
                title: "Argus 1.2.0 已准备就绪".into(),
                text: "更".repeat(300),
            }),
            ..Default::default()
        };
        let mut carried = Vec::new();
        for shell_answers in [false, true, true] {
            icon.write_with(update.clone(), |message, data| {
                if message == NIM_ADD || message == NIM_MODIFY {
                    let info = data.uFlags.contains(NIF_INFO);
                    carried.push(info);
                    if info {
                        let title = data.szInfoTitle.split(|unit| *unit == 0).next().unwrap();
                        assert_eq!(String::from_utf16_lossy(title), "Argus 1.2.0 已准备就绪");
                        // Cut to the field, with room for the terminating null.
                        assert_eq!(data.szInfo.iter().position(|unit| *unit == 0), Some(255));
                        assert!(data.dwInfoFlags.contains(NIIF_RESPECT_QUIET_TIME));
                    }
                }
                shell_answers
            });
        }
        // Refused (both attempts carried it), taken, then not sent again.
        assert_eq!(carried, [true, true, true, false]);
    }

    #[test]
    fn tray_requests_keep_identity_through_changes_recreation_retry_and_deletion() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.tray",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut icon = NativeTray {
            hwnd: 1,
            guid,
            badge: None,
            generation: None,
            live: None,
            runner: None,
            notified: 0,
        };
        let mut calls = Vec::new();
        let mut icons = Vec::new();
        let mut adds = 0;
        for (title, badge, generation, closed, look, tip) in [
            ("initial", false, 0, false, TrayIcon::Load, false),
            ("changed tooltip", true, 0, false, TrayIcon::Load, false),
            ("Explorer restarted", false, 1, false, TrayIcon::Load, false),
            ("same pixels", false, 1, false, TrayIcon::Load, true),
            ("app icon", false, 1, false, TrayIcon::Logo, true),
            ("", false, 1, true, TrayIcon::Logo, true),
        ] {
            icon.write_with(
                tray::Update {
                    title: title.into(),
                    badge,
                    generation,
                    closed,
                    look,
                    load: Some(35),
                    tip,
                    ..Default::default()
                },
                |message, data| {
                    assert_eq!(data.guidItem, guid);
                    assert!(data.uFlags.contains(NIF_GUID));
                    if message == NIM_ADD || message == NIM_MODIFY {
                        assert!(data.uFlags.contains(NIF_ICON | NIF_MESSAGE | NIF_TIP));
                        assert_eq!(data.uFlags.contains(NIF_SHOWTIP), tip);
                        icons.push(data.hIcon.0 as isize);
                    }
                    calls.push(message);
                    // Exercise the NIM_ADD -> NIM_MODIFY retry after recreation.
                    if message == NIM_ADD {
                        adds += 1;
                        return adds != 2;
                    }
                    true
                },
            );
        }
        assert_eq!(
            calls,
            [
                NIM_ADD,
                NIM_SETVERSION,
                NIM_MODIFY,
                NIM_ADD,
                NIM_MODIFY,
                NIM_MODIFY,
                NIM_MODIFY,
                NIM_DELETE
            ]
        );
        // The badge drew new pixels; the same pixels keep the icon shown.
        assert_ne!(icons[0], icons[1]);
        assert_eq!(icons[3], icons[4]);
        assert!(icon.live.is_none(), "the app's icon replaced the live one");
        let restarted = NativeTray {
            hwnd: 2,
            guid,
            badge: None,
            generation: None,
            live: None,
            runner: None,
            notified: 0,
        };
        assert_eq!(restarted.data().guidItem, icon.data().guidItem);
        assert_ne!(restarted.data().hWnd, icon.data().hWnd);
    }

    #[test]
    fn the_runner_reuses_each_frame_handle_and_replaces_them_when_tier_or_look_changes() {
        let guid = tray_identity::guid(
            "dev.argus.taskmanager.test.runner",
            Path::new(r"C:\Argus\argus.exe"),
        );
        let mut tray = NativeTray {
            hwnd: 1,
            guid,
            badge: None,
            generation: None,
            live: None,
            runner: None,
            notified: 0,
        };
        let mut write = |look: TrayIcon, frame: u8, memory: u8| {
            let mut shown = 0isize;
            tray.write_with(
                tray::Update {
                    title: "Argus".into(),
                    look,
                    frame,
                    load: Some(50),
                    memory: Some(memory),
                    ..Default::default()
                },
                |message, data| {
                    if message == NIM_ADD || message == NIM_MODIFY {
                        shown = data.hIcon.0 as isize;
                    }
                    true
                },
            );
            shown
        };
        let first_cycle: Vec<_> = (0..5).map(|f| write(TrayIcon::Runner, f, 45)).collect();
        // Subsequent cycles and readings in the same memory tier reuse the five handles.
        for f in 0..10 {
            assert_eq!(
                write(TrayIcon::Runner, f, 69),
                first_cycle[(f % 5) as usize]
            );
        }
        // Crossing into the amber memory tier draws a fresh set and retires the previous one.
        let amber_zero = write(TrayIcon::Runner, 0, 70);
        assert!(!first_cycle.contains(&amber_zero));
        assert_eq!(write(TrayIcon::Runner, 0, 89), amber_zero);
        // Switching back to another look releases the runner cache.
        let _ = write(TrayIcon::Logo, 0, 70);
        assert!(tray.runner.is_none());
    }
}

#[cfg(test)]
mod toggle_tests {
    use super::active_before;

    #[test]
    fn a_click_on_the_taskbar_hides_the_window_that_was_active_before_it() {
        let (main, other, taskbar) = (1, 2, 3);
        // Active: hidden by a hotkey, or a click that left it active.
        assert!(active_before(main, main, false, main));
        // The click made the taskbar the foreground window; Argus was the
        // application in use before it.
        assert!(active_before(main, taskbar, true, main));
        // Another application was: Argus comes forward instead.
        assert!(!active_before(main, taskbar, true, other));
        assert!(!active_before(main, other, false, main));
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

fn taskbar_created_message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}
fn tray_menu(app: &Host, hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let show = wide(&tr!("tray.show"));
        let quit = wide(&tr!("tray.quit"));
        let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(show.as_ptr()));
        if let Some(version) = UPDATE.lock().unwrap().as_deref() {
            let text = wide(&tr!("tray.update", version = version));
            let _ = AppendMenuW(menu, MF_STRING, 2, PCWSTR(text.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 3, PCWSTR(quit.as_ptr()));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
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
fn tray_anchor(hwnd: HWND, point: POINT) -> Anchor {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        guidItem: TRAY_ID.get().copied().unwrap_or_default(),
    };
    let icon = unsafe { Shell_NotifyIconGetRect(&id) }.unwrap_or(RECT {
        left: point.x,
        top: point.y,
        right: point.x + 1,
        bottom: point.y + 1,
    });
    anchor_around(icon)
}

/// A flyout's anchor beside `icon` and its display, and the hidden icons
/// flyout when the icon is in it.
fn anchor_around(icon: RECT) -> Anchor {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let monitor = unsafe { MonitorFromRect(&icon, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(monitor, &mut info) };
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let corners = |r: RECT| [r.left, r.top, r.right, r.bottom];
    Anchor {
        icon: corners(icon),
        work: corners(info.rcWork),
        monitor: corners(info.rcMonitor),
        scale: dpi_x.max(96) as f32 / 96.,
        overflow: overflow_at(&icon).map(|(window, rect)| tray_anchor::Overflow {
            rect: corners(rect),
            window: window.0 as isize,
        }),
    }
}

/// What a pointer on the taskbar monitor asks for: a click shows or hides
/// the window, as on the tray icon; a right click opens or closes the
/// monitor's panel over it (`argus-taskbar-monitor`). A test instance's
/// monitor sits on a stand-in taskbar and never shows the window or the
/// panel this way.
fn taskbar_action(app: &Host, action: taskbar::Action) {
    let test = std::env::args().any(|arg| arg == "--test");
    let close_card = || {
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    };
    match action {
        taskbar::Action::Toggle => {
            close_card();
            if !test {
                toggle_main_by_click(app);
            }
        }
        taskbar::Action::Context => {
            close_card();
            if !test && let Some(anchor) = taskbar_monitor_anchor() {
                app.emit(HostEvent::TaskbarMonitor(anchor));
            }
        }
        taskbar::Action::Warm => warm_flyouts(true),
        taskbar::Action::Press => mark_right_press(),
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

/// The hook that dismisses a flyout which did not take the foreground, the
/// flyout, and the window it leaves active (the hidden icons flyout).
static DISMISS: Mutex<Option<(isize, isize, isize)>> = Mutex::new(None);

/// While `watch` holds a flyout and the window it opened from, another
/// window taking the foreground asks the interface to close the flyout
/// (`argus-tray-dismiss`): it did not take the foreground itself, so it
/// sees no deactivation. None stops watching.
pub fn dismiss_on_foreground(watch: Option<(isize, isize)>) {
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
    let mut dismiss = DISMISS.lock().unwrap();
    if let Some((hook, ..)) = dismiss.take() {
        unsafe {
            let _ = UnhookWinEvent(HWINEVENTHOOK(hook as _));
        }
    }
    let Some((flyout, opener)) = watch else {
        return;
    };
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if !hook.is_invalid() {
        *dismiss = Some((hook.0 as isize, flyout, opener));
    }
}

unsafe extern "system" fn foreground_changed(
    _hook: windows::Win32::UI::Accessibility::HWINEVENTHOOK,
    _event: u32,
    window: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let Some((_, flyout, opener)) = *DISMISS.lock().unwrap() else {
        return;
    };
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    let root = if root.is_invalid() { window } else { root };
    if root.0 as isize != flyout
        && root.0 as isize != opener
        && let Some(app) = HOST.get()
    {
        app.emit(HostEvent::TrayDismiss);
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
    }
}

fn tray_callback(app: &Host, hwnd: HWND, w: WPARAM, l: LPARAM) {
    let version_4 = VERSION_4.load(Ordering::Relaxed);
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
    let close_card = || {
        cancel_card(hwnd);
        app.emit(HostEvent::TrayCard {
            open: false,
            anchor: None,
        });
    };
    match action {
        TrayAction::Toggle => {
            close_card();
            toggle_main_by_click(app);
        }
        TrayAction::KeyToggle => {
            let mut last = KEY_SELECT.lock().unwrap();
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
                app.emit(HostEvent::TrayPanel(tray_anchor(hwnd, point)));
            }
        }
        TrayAction::CardOpen => {
            if app.settings().get().tray_card {
                delay_card(hwnd, tray_anchor(hwnd, point));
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

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if let Some(app) = HOST.get() {
        if message != 0
            && message == taskbar_created_message()
            && let Some(worker) = TRAY.lock().unwrap().clone()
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
            if app.settings().get().close_to_tray {
                if let Some(window) = app.get_window("main") {
                    hide_main(&window);
                }
            } else {
                app.exit(0);
            }
            return LRESULT(0);
        }
        if message == WM_SETFOCUS {
            app.app().sampler.send(Control::Refresh);
            crate::hotkey::retry_failed(app);
        }
        if message == WM_KILLFOCUS {
            app.emit(HostEvent::Blur);
        }
        if message == WM_SETTINGCHANGE {
            apply_theme(app, app.settings().get().theme);
            // The taskbar's theme can change apart from the apps'.
            if let Some(worker) = TRAY.lock().unwrap().clone() {
                worker.taskbar(taskbar_light());
            }
        }
    }
    let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
    // A fade reports the completed change itself (window_motion).
    if message == WM_WINDOWPOSCHANGED && !crate::window_motion::changing_visibility() {
        resync_visibility(hwnd);
    }
    result
}
