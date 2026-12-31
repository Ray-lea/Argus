//! The desktop monitor's window, as the system sees it: never activated by
//! a click, dragged by any point unless locked and never past its
//! display's work area, or made wider or narrower by its left or right edge
//! in the styles that can be; a double click showing
//! Argus and a right click opening its menu; above other windows or among
//! them, translucent or not, and passing clicks through when asked. The
//! interface draws its content (`frontend::monitors`).
//!
//! The pointer is handled here, before GPUI sees it: a drag moves the window
//! by the pointer's travel on the screen, which stays right however fast the
//! pointer goes, and the menu runs its own message loop outside GPUI's event
//! handling, as the tray's menu does. Resting on a group of readings opens
//! the card of its device beside the window (`hover`).
mod hover;

pub(crate) use hover::{Placed, Spot, hovered, set_spots, shown_rect, spot, spot_count};

use super::{RUNTIME, show_main, wide};
use crate::native_runtime::{DesktopMonitorEvent, Fixed, Stretch};
use crate::settings::{DeskLayout, DesktopMonitor};
use argus_core::tr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
    MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetDoubleClickTime, ReleaseCapture, SetCapture,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

/// The window cannot be dragged.
static LOCKED: AtomicBool = AtomicBool::new(false);
/// Its left and right edges can be (`DesktopMonitor::stretches`).
static STRETCHES: AtomicBool = AtomicBool::new(false);
/// How far from an edge the pointer takes hold of it, pixels at 100 %.
const GRIP: i32 = 6;
/// Last layered alpha applied to the desktop monitor window (`0` when unset).
static APPLIED_ALPHA: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
/// A press on the window: where the pointer and the window's client area
/// were (screen pixels), the edge it took hold of, and whether it has moved
/// the window or the edge yet.
static PRESS: Mutex<Option<Press>> = Mutex::new(None);
// Coalesce topology changes until the current pointer operation finishes.
static DEFERRED_DISPLAY: AtomicBool = AtomicBool::new(false);
/// When the last click without a drag ended, for a double click.
static CLICKED: Mutex<Option<Instant>> = Mutex::new(None);
/// Wake the view even if neither the readings nor the window size changed.
/// A burst of broadcasts only needs the latest display layout.
static DISPLAY_CHANGES: Mutex<Option<(isize, smol::channel::Sender<()>)>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct Press {
    pointer: POINT,
    origin: POINT,
    /// The edge across from the one held, and how wide the window was.
    held: Option<(Fixed, i32)>,
    moved: bool,
}

impl Press {
    /// The edge held as the pointer is at `x`: no further than the edges of
    /// the display it is on.
    fn stretch(&self, x: i32, done: bool) -> Option<Stretch> {
        let (fixed, width) = self.held?;
        let travel = x - self.pointer.x;
        let work = work_area(self.origin.x + width / 2, self.origin.y)?;
        let (wanted, room) = match fixed {
            Fixed::Left(left) => (width + travel, work.right - left),
            Fixed::Right(right) => (width - travel, right - work.left),
        };
        Some(Stretch {
            fixed,
            width: wanted.min(room).max(1),
            done,
        })
    }
}

/// The edge of the window the pointer at `x` would take hold of, `width`
/// wide at `left`, by the edge across from it.
fn grip(x: i32, left: i32, width: i32, reach: i32) -> Option<Fixed> {
    let within = x - left;
    if !(0..width).contains(&within) || width < 4 * reach {
        None
    } else if within < reach {
        Some(Fixed::Right(left + width))
    } else if within >= width - reach {
        Some(Fixed::Left(left))
    } else {
        None
    }
}

/// The edge under the pointer, if it can be dragged, and how wide the
/// window is.
fn grip_under(hwnd: HWND) -> Option<(Fixed, i32)> {
    if !STRETCHES.load(Ordering::Relaxed) {
        return None;
    }
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) }.max(96) as i32;
    let edge = grip(
        cursor().x,
        client_origin(hwnd).x,
        client.right,
        GRIP * dpi / 96,
    )?;
    Some((edge, client.right))
}

/// How far the pointer travels before a press becomes a drag.
fn drag_threshold() -> (i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_CXDRAG).max(1),
            GetSystemMetrics(SM_CYDRAG).max(1),
        )
    }
}

fn cursor() -> POINT {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    point
}

/// The client area's top-left corner on the screen.
fn client_origin(hwnd: HWND) -> POINT {
    let mut origin = POINT::default();
    let _ = unsafe { ClientToScreen(hwnd, &mut origin) };
    origin
}

fn emit(event: DesktopMonitorEvent) {
    if let Some(app) = RUNTIME.host.get() {
        app.emit(crate::native_runtime::HostEvent::DesktopMonitor(event));
    }
}

/// Handles the pointer, rounded corners and activation of the monitor's window before GPUI.
pub(crate) fn install(
    window: &gpui_kit::gpui::Window,
) -> (super::WindowHandle, smol::channel::Receiver<()>) {
    let hwnd = super::hwnd_of(window);
    let (wake, changes) = smol::channel::bounded(1);
    *DISPLAY_CHANGES.lock().unwrap() = Some((hwnd.0 as isize, wake));
    APPLIED_ALPHA.store(0, Ordering::Relaxed);
    super::round_corners(hwnd);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(procedure), 0x44_534B, 0);
    }
    hover::installed(hwnd);
    (super::WindowHandle(hwnd), changes)
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let _work = gpui_windows::ui_activity::subclass_dispatch(message);
    if super::ignores_pointer(message) {
        return super::ignored_pointer(message);
    }
    match message {
        // Clicks leave the active window active.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            hover::pressed();
            *PRESS.lock().unwrap() = Some(Press {
                pointer: cursor(),
                origin: client_origin(hwnd),
                held: grip_under(hwnd),
                moved: false,
            });
            unsafe { SetCapture(hwnd) };
            return LRESULT(0);
        }
        // Over an edge that can be dragged, the arrows that say so.
        WM_SETCURSOR if u32::from(l.0 as u16) == HTCLIENT && grip_under(hwnd).is_some() => {
            if let Ok(arrows) = unsafe { LoadCursorW(None, IDC_SIZEWE) } {
                unsafe { SetCursor(Some(arrows)) };
                return LRESULT(1);
            }
        }
        // Without a press, GPUI sees the move first: the request for the
        // pointer resting comes after its own for the pointer leaving.
        WM_MOUSEMOVE if PRESS.lock().unwrap().is_none() => {
            let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
            hover::moved(hwnd, l);
            return result;
        }
        WM_MOUSEMOVE => {
            let mut press = PRESS.lock().unwrap();
            if let Some(press) = press.as_mut()
                && !LOCKED.load(Ordering::Relaxed)
            {
                let now = cursor();
                let (dx, dy) = (now.x - press.pointer.x, now.y - press.pointer.y);
                let (tx, ty) = drag_threshold();
                if press.held.is_some() {
                    if press.moved || dx.abs() >= tx {
                        press.moved = true;
                        if let Some(stretch) = press.stretch(now.x, false) {
                            emit(DesktopMonitorEvent::Stretch(stretch));
                        }
                    }
                } else if (press.moved || dx.abs() >= tx || dy.abs() >= ty)
                    && let Some(work) = work_area(now.x, now.y)
                {
                    press.moved = true;
                    // Inside the work area of the display under the pointer.
                    let mut client = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut client) };
                    let (x, y) = inside(
                        press.origin.x + dx,
                        press.origin.y + dy,
                        client.right,
                        client.bottom,
                        work,
                    );
                    move_client(hwnd, x, y);
                }
                return LRESULT(0);
            }
        }
        WM_LBUTTONUP => {
            let press = PRESS.lock().unwrap().take();
            let defer = DEFERRED_DISPLAY.swap(false, Ordering::Relaxed);
            unsafe {
                let _ = ReleaseCapture();
            }
            if defer && !press.as_ref().is_some_and(|p| p.moved) {
                displays_changed(hwnd);
            }
            match press {
                Some(press) if press.moved => released(hwnd, &press),
                Some(_) => {
                    let mut clicked = CLICKED.lock().unwrap();
                    let double = unsafe { GetDoubleClickTime() } as u128;
                    if clicked.is_some_and(|at| at.elapsed().as_millis() <= double) {
                        *clicked = None;
                        drop(clicked);
                        if let Some(app) = RUNTIME.host.get() {
                            show_main(app);
                        }
                    } else {
                        *clicked = Some(Instant::now());
                    }
                }
                None => {}
            }
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            // Lost to another window mid-drag: where it got to stays.
            let press = PRESS.lock().unwrap().take();
            let defer = DEFERRED_DISPLAY.swap(false, Ordering::Relaxed);
            if let Some(press) = press {
                if press.moved {
                    released(hwnd, &press);
                } else if defer {
                    displays_changed(hwnd);
                }
            }
        }
        WM_RBUTTONDOWN => {
            hover::pressed();
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK => return LRESULT(0),
        // Passed on: GPUI learns of the pointer leaving from it too.
        windows::Win32::UI::Controls::WM_MOUSELEAVE => hover::left(),
        windows::Win32::UI::Controls::WM_MOUSEHOVER => {
            if PRESS.lock().unwrap().is_none() {
                hover::rested(hwnd, l);
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            menu(hwnd);
            return LRESULT(0);
        }
        WM_DISPLAYCHANGE => {
            super::displays::forget();
            if unsafe { GetCapture() } == hwnd {
                DEFERRED_DISPLAY.store(true, Ordering::Relaxed);
            } else {
                displays_changed(hwnd);
            }
        }
        // The new DPI can arrive after the display layout. Restore the
        // margin once GPUI has applied the suggested rectangle, but never
        // pull the window back while the user drags it across displays.
        WM_DPICHANGED if unsafe { GetCapture() } != hwnd => {
            let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
            displays_changed(hwnd);
            return result;
        }
        WM_NCDESTROY => {
            DEFERRED_DISPLAY.store(false, Ordering::Relaxed);
            DISPLAY_CHANGES
                .lock()
                .unwrap()
                .take_if(|(owner, _)| *owner == hwnd.0 as isize);
            *PRESS.lock().unwrap() = None;
            *CLICKED.lock().unwrap() = None;
            hover::destroyed(hwnd);
            APPLIED_ALPHA.store(0, Ordering::Relaxed);
            let result = unsafe { DefSubclassProc(hwnd, message, w, l) };
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(procedure), 0x44_534B);
            }
            crate::memory_pressure::decommit_unused_heaps();
            return result;
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

fn displays_changed(hwnd: HWND) {
    if let Some((owner, wake)) = &*DISPLAY_CHANGES.lock().unwrap()
        && *owner == hwnd.0 as isize
    {
        let _ = wake.try_send(());
    }
}

/// The end of a drag: where the window is, or how wide it is to be.
fn released(hwnd: HWND, press: &Press) {
    let event = match press.stretch(cursor().x, true) {
        Some(stretch) => DesktopMonitorEvent::Stretch(stretch),
        None => {
            let origin = client_origin(hwnd);
            DesktopMonitorEvent::Moved([origin.x, origin.y])
        }
    };
    emit(event);
}

/// Has the system draw the window's edge and shadow, or nothing of it: a
/// caption, which a pop-up of GPUI's has under its content, shows along the
/// top of one that lets what lies behind it through. The content stays
/// where it is on the screen.
pub(crate) fn set_framed(window: super::WindowHandle, on: bool) {
    let hwnd = window.0;
    super::set_edge(hwnd, on);
    let caption = WS_CAPTION.0 as isize;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let wanted = if on {
            style | caption
        } else {
            style & !caption
        };
        if wanted == style {
            return;
        }
        let kept = client_origin(hwnd);
        let mut size = RECT::default();
        let _ = GetClientRect(hwnd, &mut size);
        SetWindowLongPtrW(hwnd, GWL_STYLE, wanted);
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            flags | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
        );
        // The frame around the content is another now: put it back.
        let (mut frame, mut client) = (RECT::default(), RECT::default());
        let _ = GetWindowRect(hwnd, &mut frame);
        let _ = GetClientRect(hwnd, &mut client);
        let origin = client_origin(hwnd);
        let _ = SetWindowPos(
            hwnd,
            None,
            kept.x - (origin.x - frame.left),
            kept.y - (origin.y - frame.top),
            size.right + (frame.right - frame.left) - client.right,
            size.bottom + (frame.bottom - frame.top) - client.bottom,
            flags,
        );
    }
}

/// Where a client area of `width` × `height` goes whose left edge is to be
/// at `x`: inside the display's work area.
pub(crate) fn stretched(x: i32, y: i32, width: i32, height: i32) -> (i32, i32) {
    match work_area(x + width / 2, y) {
        Some(work) => inside(x, y, width, height, work),
        None => (x, y),
    }
}

/// Moves the window so that its client area's top-left corner is at (x, y).
fn move_client(hwnd: HWND, x: i32, y: i32) {
    let origin = client_origin(hwnd);
    let mut frame = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut frame) };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            frame.left + x - origin.x,
            frame.top + y - origin.y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// The monitor's menu at the pointer. Showing Argus happens here; the
/// interface changes the settings for the other items.
fn menu(hwnd: HWND) {
    let Some(app) = RUNTIME.host.get() else {
        return;
    };
    let monitor = app.settings().get().desktop_monitor;
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        // How it looks: a panel in one of its styles, or a strip.
        let Ok(looks) = CreatePopupMenu() else {
            let _ = DestroyMenu(menu);
            return;
        };
        let look_items = [
            (10, tr!("components.desktop.menu.tiles"), MF_STRING),
            (11, tr!("components.desktop.menu.matrix"), MF_STRING),
            (12, tr!("components.desktop.menu.list"), MF_STRING),
            (13, tr!("components.desktop.menu.curves"), MF_STRING),
            (14, tr!("components.desktop.menu.gauges"), MF_STRING),
            (0, String::new(), MF_SEPARATOR),
            (15, tr!("components.desktop.menu.strip"), MF_STRING),
        ];
        let look_texts: Vec<Vec<u16>> = look_items.iter().map(|(_, text, _)| wide(text)).collect();
        for ((id, _, flags), text) in look_items.iter().zip(&look_texts) {
            let text = if *flags == MF_SEPARATOR {
                PCWSTR::null()
            } else {
                PCWSTR(text.as_ptr())
            };
            let _ = AppendMenuW(looks, *flags, *id, text);
        }
        let chosen = match (monitor.layout, monitor.style) {
            (DeskLayout::Strip, _) => 15,
            (DeskLayout::Panel, DeskStyle::Tiles) => 10,
            (DeskLayout::Panel, DeskStyle::Matrix) => 11,
            (DeskLayout::Panel, DeskStyle::List) => 12,
            (DeskLayout::Panel, DeskStyle::Curves) => 13,
            (DeskLayout::Panel, DeskStyle::Gauges) => 14,
        };
        let _ = CheckMenuRadioItem(looks, 10, 15, chosen, MF_BYCOMMAND.0);
        let items = [
            (1, tr!("components.desktop.menu.open"), MF_STRING),
            (0, String::new(), MF_SEPARATOR),
            (
                looks.0 as usize,
                tr!("components.desktop.menu.look"),
                MF_POPUP,
            ),
            (
                2,
                tr!("components.desktop.menu.topmost"),
                MF_STRING | check(monitor.topmost),
            ),
            (
                3,
                tr!("components.desktop.menu.locked"),
                MF_STRING | check(monitor.locked),
            ),
            (
                6,
                tr!("components.desktop.menu.resetPosition"),
                if monitor.position.is_some() {
                    MF_STRING
                } else {
                    MF_GRAYED
                },
            ),
            (0, String::new(), MF_SEPARATOR),
            (4, tr!("components.desktop.menu.settings"), MF_STRING),
            (5, tr!("components.desktop.menu.hide"), MF_STRING),
        ];
        let texts: Vec<Vec<u16>> = items.iter().map(|(_, text, _)| wide(text)).collect();
        for ((id, _, flags), text) in items.iter().zip(&texts) {
            let text = if *flags == MF_SEPARATOR {
                PCWSTR::null()
            } else {
                PCWSTR(text.as_ptr())
            };
            let _ = AppendMenuW(menu, *flags, *id, text);
        }
        let point = cursor();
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
        use crate::native_runtime::DeskMenuAction;
        use argus_app::settings::DeskStyle;
        let item = match selected {
            1 => {
                show_main(app);
                return;
            }
            2 => DeskMenuAction::Topmost,
            3 => DeskMenuAction::Locked,
            4 => DeskMenuAction::Settings,
            5 => DeskMenuAction::Hide,
            6 => DeskMenuAction::ResetPosition,
            10 => DeskMenuAction::LookPanel(DeskStyle::Tiles),
            11 => DeskMenuAction::LookPanel(DeskStyle::Matrix),
            12 => DeskMenuAction::LookPanel(DeskStyle::List),
            13 => DeskMenuAction::LookPanel(DeskStyle::Curves),
            14 => DeskMenuAction::LookPanel(DeskStyle::Gauges),
            15 => DeskMenuAction::LookStrip,
            _ => return,
        };
        emit(DesktopMonitorEvent::Menu(item));
    }
}

/// Restore the default corner or a saved origin on a connected display.
/// The first move lets GPUI adopt the destination DPI before the view
/// fits its measured content again. While a saved display is missing,
/// keep the live window on the nearest work area without reporting a drag.
pub(crate) fn reposition(window: super::WindowHandle, saved: Option<[i32; 2]>) -> bool {
    let hwnd = window.0;
    if unsafe { GetCapture() } == hwnd {
        DEFERRED_DISPLAY.store(true, Ordering::Relaxed);
        return false;
    }
    let (x, y) = position(window);
    let mut client = RECT::default();
    if x <= -16_000
        || y <= -16_000
        || unsafe { GetClientRect(hwnd, &mut client) }.is_err()
        || client.right <= 0
        || client.bottom <= 0
    {
        return false;
    }
    let Some((target, restore)) = after_display_change(
        saved,
        (x, y),
        (client.right, client.bottom),
        saved_work,
        work_area,
    ) else {
        return false;
    };
    if target != (x, y) {
        move_client(hwnd, target.0, target.1);
    }
    restore && visible(window)
}

fn after_display_change(
    saved: Option<[i32; 2]>,
    (x, y): (i32, i32),
    (width, height): (i32, i32),
    connected: impl FnOnce(i32, i32) -> Option<RECT>,
    nearest: impl FnOnce(i32, i32) -> Option<RECT>,
) -> Option<((i32, i32), bool)> {
    let Some([left, top]) = saved else {
        // The primary display contains (0, 0). Even if the old position
        // still fits, ask the view to reapply the top-right margin at the
        // new scale, just as on first show.
        let primary = connected(0, 0)?;
        return Some((inside(x, y, width, height, primary), true));
    };
    if let Some(work) = connected(left, top) {
        return Some((inside(left, top, width, height, work), true));
    }
    let work = nearest(x + width / 2, y)?;
    Some((inside(x, y, width, height, work), false))
}

/// Look up the saved point itself. A window measured at another DPI may
/// extend across a display boundary even when its origin is still missing.
fn saved_work(x: i32, y: i32) -> Option<RECT> {
    monitor_work(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) })
}

/// The measured content in physical pixels at the window's current DPI.
pub(crate) fn client_size(width: f32, height: f32, scale: f32) -> (i32, i32) {
    (
        (width * scale).round() as i32,
        (height * scale).round() as i32,
    )
}

/// How long a window that lost its size again is left with the one it has:
/// a program or a driver that insists on another is not fought every frame.
const REFIT_PAUSE: Duration = Duration::from_secs(2);

/// The window's client area, physical pixels; none while it is hidden or
/// minimised, when its size says nothing.
pub(crate) fn client(window: super::WindowHandle) -> Option<(i32, i32)> {
    let mut client = RECT::default();
    unsafe { GetClientRect(window.0, &mut client) }.ok()?;
    (client.right > 0 && client.bottom > 0 && visible(window))
        .then_some((client.right, client.bottom))
}

/// Whether a window last given `wanted` is to be given it again, its client
/// area being `client` now. `since`: how long ago that was last done.
pub(crate) fn lost_size(
    client: Option<(i32, i32)>,
    wanted: (i32, i32),
    since: Option<Duration>,
) -> bool {
    client.is_some_and(|client| client != wanted) && since.is_none_or(|since| since >= REFIT_PAUSE)
}

/// Where the monitor opens, physical pixels: where it was left, if that is
/// still on a display, or else `margin` inside the top-right corner of the
/// primary display's work area. `width` and `height` are its client size.
pub fn origin(position: Option<[i32; 2]>, width: i32, height: i32, margin: i32) -> (i32, i32) {
    if let Some([x, y]) = position {
        if let Some(work) = saved_work(x, y) {
            return inside(x, y, width, height, work);
        }
        // Keep partially visible placements from earlier layouts usable.
        let rect = RECT {
            left: x,
            top: y,
            right: x.saturating_add(width.max(1)),
            bottom: y.saturating_add(height.max(1)),
        };
        if let Some(work) = monitor_work(unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) }) {
            return inside(x, y, width, height, work);
        }
    }
    let monitor = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let Some(work) = monitor_work(monitor) else {
        return (0, 0);
    };
    inside(
        work.right - width - margin,
        work.top + margin,
        width,
        height,
        work,
    )
}

/// The work area of the display nearest (x, y), physical pixels.
fn work_area(x: i32, y: i32) -> Option<RECT> {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    monitor_work(monitor)
}

/// A display's work area, physical pixels.
fn monitor_work(monitor: HMONITOR) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if monitor.is_invalid() || !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let work = info.rcWork;
    (work.right > work.left && work.bottom > work.top).then_some(work)
}

/// The width of the work area of the display at `at`, or the primary
/// display's, physical pixels.
pub fn work_width(at: Option<(i32, i32)>) -> i32 {
    let work = match at {
        Some((x, y)) => work_area(x, y),
        None => {
            monitor_work(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
        }
    };
    work.map_or_else(
        || unsafe { GetSystemMetrics(SM_CXSCREEN) },
        |r| r.right - r.left,
    )
}

/// A client area of `width` × `height` at (x, y) moved the least to lie
/// inside `work`; at its top-left corner when it is larger.
pub fn inside(x: i32, y: i32, width: i32, height: i32, work: RECT) -> (i32, i32) {
    (
        x.min(work.right - width).max(work.left),
        y.min(work.bottom - height).max(work.top),
    )
}

/// Where a window at (x, y) goes as its client area turns from
/// `old_width` wide to `width` × `height`: it keeps its right edge when
/// its middle is on the right half of its display, its left edge
/// otherwise, and stays inside that display's work area.
pub fn resized(x: i32, y: i32, old_width: i32, width: i32, height: i32) -> (i32, i32) {
    let Some(work) = work_area(x + old_width / 2, y) else {
        return (x, y);
    };
    inside(kept(x, old_width, width, work), y, width, height, work)
}

/// The left edge of a window `old_width` wide at `x` that turns `width`
/// wide, its right edge kept on the right half of `work`.
pub fn kept(x: i32, old_width: i32, width: i32, work: RECT) -> i32 {
    if x + old_width / 2 > work.left + (work.right - work.left) / 2 {
        x + old_width - width
    } else {
        x
    }
}

/// The window's client area lies inside its display's work area.
pub(crate) fn on_screen(window: super::WindowHandle) -> bool {
    let hwnd = window.0;
    let Some(work) = monitor_work(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
    else {
        return false;
    };
    let origin = client_origin(hwnd);
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    origin.x >= work.left
        && origin.y >= work.top
        && origin.x + client.right <= work.right
        && origin.y + client.bottom <= work.bottom
}

/// Gives the window a client area of `width` × `height` at (x, y) and the
/// monitor's settings, and shows it without activating it.
pub(crate) fn show(
    window: super::WindowHandle,
    monitor: &DesktopMonitor,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) {
    let hwnd = window.0;
    LOCKED.store(monitor.locked, Ordering::Relaxed);
    STRETCHES.store(monitor.stretches(), Ordering::Relaxed);
    let alpha = (f32::from(monitor.opacity.clamp(10, 100)) * 2.55).round() as u8;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let through = WS_EX_TRANSPARENT.0 as isize;
        let layered = WS_EX_LAYERED.0 as isize;
        // Clicks pass through a layered window marked transparent.
        let wanted = if monitor.click_through {
            style | through | layered
        } else if alpha < 255 {
            (style & !through) | layered
        } else {
            style & !through & !layered
        };
        let style_changed = wanted != style;
        if style_changed {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
        }
        if wanted & layered != 0 {
            let prev = APPLIED_ALPHA.swap(alpha, Ordering::Relaxed);
            if style_changed || prev != alpha {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
        } else {
            APPLIED_ALPHA.store(0, Ordering::Relaxed);
        }
        let mut frame = RECT::default();
        let mut client = RECT::default();
        let _ = GetWindowRect(hwnd, &mut frame);
        let _ = GetClientRect(hwnd, &mut client);
        let origin = client_origin(hwnd);
        let target_x = x - (origin.x - frame.left);
        let target_y = y - (origin.y - frame.top);
        let target_w = width + (frame.right - frame.left) - client.right;
        let target_h = height + (frame.bottom - frame.top) - client.bottom;
        // A test instance's monitor stays beneath the desktop's windows.
        let test = std::env::args().any(|arg| arg == "--test");
        let z_same = !test
            && ((wanted & (WS_EX_TOPMOST.0 as isize)) != 0) == monitor.topmost
            && IsWindowVisible(hwnd).as_bool();
        if !style_changed
            && z_same
            && frame.left == target_x
            && frame.top == target_y
            && (frame.right - frame.left) == target_w
            && (frame.bottom - frame.top) == target_h
        {
            return;
        }
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if style_changed {
            flags |= SWP_FRAMECHANGED;
        }
        let _ = SetWindowPos(
            hwnd,
            Some(if test {
                HWND_BOTTOM
            } else if monitor.topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            }),
            target_x,
            target_y,
            target_w,
            target_h,
            flags,
        );
    }
}

/// The client area's top-left corner, physical pixels.
pub(crate) fn position(window: super::WindowHandle) -> (i32, i32) {
    let origin = client_origin(window.0);
    (origin.x, origin.y)
}

/// Whether the desktop monitor window is currently visible.
pub(crate) fn visible(window: super::WindowHandle) -> bool {
    super::is_visible(window.0)
}

#[cfg(test)]
mod tests {
    use super::{
        Fixed, REFIT_PAUSE, after_display_change, client_size, grip, inside, kept, lost_size,
    };
    use std::time::Duration;
    use windows::Win32::Foundation::RECT;

    const WORK: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };

    #[test]
    fn the_saved_display_can_disappear_and_return_at_a_different_scale() {
        let second = RECT {
            left: 1920,
            right: 3840,
            ..WORK
        };
        let third = RECT {
            left: 3840,
            right: 5760,
            ..WORK
        };
        let connected = |x, y| {
            [WORK, second, third]
                .into_iter()
                .find(|r| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y))
        };
        let saved = Some([5400, 500]);
        let size = client_size(280., 525., 1.);
        let (temporary, restore) = after_display_change(
            saved,
            (5400, 500),
            size,
            |x, y| connected(x, y).filter(|r| *r != third),
            |x, y| {
                assert_eq!((x, y), (5540, 500));
                Some(second)
            },
        )
        .unwrap();
        assert!(!restore);
        assert_eq!(temporary, (3560, 500));
        let returned = |saved, size| {
            after_display_change(saved, temporary, size, connected, |_, _| unreachable!())
        };
        assert_eq!(returned(saved, size), Some(((5400, 500), true)));
        // At 150% the same client must move left and up to fit display 3.
        let larger = client_size(280., 525., 1.5);
        assert_eq!(larger, (420, 788));
        assert_eq!(returned(saved, larger), Some(((5340, 244), true)));
        // A drag while display 3 was away supersedes the old position.
        assert_eq!(returned(Some([100, 50]), size), Some(((100, 50), true)));
    }

    #[test]
    fn the_default_corner_follows_the_primary_even_when_the_old_position_still_fits() {
        let wide = RECT {
            right: 2560,
            bottom: 1440,
            ..WORK
        };
        let change = |at, primary| {
            after_display_change(
                None,
                at,
                (191, 77),
                |x, y| {
                    assert_eq!((x, y), (0, 0));
                    primary
                },
                |_, _| unreachable!(),
            )
        };
        // No preliminary move, but the view must still restore the corner.
        assert_eq!(change((1729, 30), Some(wide)), Some(((1729, 30), true)));
        // Move off the former primary before measuring at the new DPI.
        assert_eq!(change((3000, 300), Some(wide)), Some(((2369, 300), true)));
        assert_eq!(change((1729, 30), None), None);
    }

    #[test]
    fn a_missing_saved_display_keeps_the_current_display_or_waits_for_a_work_area() {
        let left = RECT {
            left: -1920,
            right: 0,
            ..WORK
        };
        // The saved point can be off-screen even if the client overlaps.
        let saved = Some([-1940, 40]);
        let change =
            |work| after_display_change(saved, (-700, 900), (250, 300), |_, _| None, |_, _| work);
        assert_eq!(change(Some(left)), Some(((-700, 732), false)));
        assert_eq!(change(None), None);
    }

    #[test]
    fn the_monitor_stays_inside_the_work_area() {
        assert_eq!(inside(100, 100, 264, 300, WORK), (100, 100));
        // Past each edge, back to it.
        assert_eq!(inside(-40, -10, 264, 300, WORK), (0, 0));
        assert_eq!(inside(1800, 900, 264, 300, WORK), (1656, 732));
        // Larger than the work area: its top-left corner shows.
        assert_eq!(inside(50, 50, 2400, 300, WORK), (0, 50));
        // On another display, left of the primary one.
        let left = RECT {
            left: -1280,
            top: 0,
            right: 0,
            bottom: 984,
        };
        assert_eq!(inside(-100, 20, 264, 300, left), (-264, 20));
    }

    #[test]
    fn an_edge_is_held_from_a_few_pixels_inside_it() {
        // At the left the right edge stays, at the right the left one.
        assert_eq!(grip(100, 100, 336, 6), Some(Fixed::Right(436)));
        assert_eq!(grip(105, 100, 336, 6), Some(Fixed::Right(436)));
        assert_eq!(grip(106, 100, 336, 6), None);
        assert_eq!(grip(430, 100, 336, 6), Some(Fixed::Left(100)));
        assert_eq!(grip(436, 100, 336, 6), None);
        assert_eq!(grip(99, 100, 336, 6), None);
        assert_eq!(Fixed::Right(436).left(200), 236);
        assert_eq!(Fixed::Left(100).left(200), 100);
    }

    #[test]
    fn a_lost_size_is_given_back_but_not_fought_over() {
        // Left at the size it had at 100 % on a display back at 150 %.
        let wanted = client_size(280., 362.67, 1.5);
        assert_eq!(wanted, (420, 544));
        assert!(lost_size(Some((280, 367)), wanted, None));
        assert!(lost_size(Some((420, 367)), wanted, None));
        assert!(!lost_size(Some(wanted), wanted, None));
        // Hidden or minimised: there is nothing to go by.
        assert!(!lost_size(None, wanted, None));
        // Taken away again right after it was given back: later.
        assert!(!lost_size(
            Some((280, 367)),
            wanted,
            Some(Duration::from_millis(16))
        ));
        assert!(lost_size(Some((280, 367)), wanted, Some(REFIT_PAUSE)));
    }

    #[test]
    fn a_resized_monitor_keeps_its_nearer_edge() {
        // On the right half its right edge stays; on the left, its left.
        assert_eq!(kept(1632, 264, 600, WORK), 1296);
        assert_eq!(kept(24, 264, 600, WORK), 24);
        assert_eq!(kept(1296, 600, 264, WORK), 1632);
    }
}
