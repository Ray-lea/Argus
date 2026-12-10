//! Native window behaviour for the tray's flyouts: rounded corners,
//! alpha fades, passive activation handling, topmost placement and visibility.

use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, LWA_ALPHA,
    MA_NOACTIVATE, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPos, WM_MOUSEACTIVATE, WM_NCDESTROY, WS_EX_LAYERED,
};

/// The flyout shows without taking activation: a click in it leaves the
/// active window active (`flyout_procedure`).
static PASSIVE: AtomicBool = AtomicBool::new(false);

/// The flyout window's own handling before GPUI's: GPUI activates a window
/// on any click, which would close the hidden icons flyout a passive panel
/// was opened from.
unsafe extern "system" fn flyout_procedure(
    hwnd: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if super::ignores_pointer(message) {
        return super::ignored_pointer(message);
    }
    if message == WM_MOUSEACTIVATE && PASSIVE.load(Ordering::Relaxed) {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if message == WM_NCDESTROY {
        super::foreground::dismiss_if_matching(hwnd.0 as isize);
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(flyout_procedure), 0x464C59);
            let result = DefSubclassProc(hwnd, message, w, l);
            crate::memory_pressure::decommit_unused_heaps();
            return result;
        }
    }
    unsafe { DefSubclassProc(hwnd, message, w, l) }
}

/// Applies rounded corners, initial transparent layered state, and the passive
/// subclass hook to `window`.
pub(crate) fn install(window: &gpui_kit::gpui::Window) -> super::WindowHandle {
    let hwnd = super::hwnd_of(window);
    super::round_corners(hwnd);
    set_alpha_raw(hwnd, Some(0));
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(flyout_procedure), 0x464C59, 0);
    }
    super::WindowHandle(hwnd)
}

/// Sets whether clicks inside the flyout should avoid activating it.
pub(crate) fn set_passive(passive: bool) {
    PASSIVE.store(passive, Ordering::Relaxed);
}

fn set_alpha_raw(hwnd: HWND, alpha: Option<u8>) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let layered = style & WS_EX_LAYERED.0 as isize != 0;
        match alpha {
            Some(alpha) => {
                if !layered {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
                }
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
            }
            None if layered => {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize));
            }
            None => {}
        }
    }
}

/// Makes the window translucent to `alpha` (0–255), or opaque without the
/// layered style.
pub(crate) fn set_alpha(window: super::WindowHandle, alpha: Option<u8>) {
    set_alpha_raw(window.0, alpha);
}

/// Places the flyout client area at `(x, y)` with physical pixel dimensions `width` × `height`.
pub(crate) fn place(window: super::WindowHandle, x: i32, y: i32, width: i32, height: i32) {
    let hwnd = window.0;
    // The window keeps an invisible frame around its client area: the
    // client area is what shows, so the frame goes around the place.
    let (mut frame, mut client, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    unsafe {
        let _ = GetWindowRect(hwnd, &mut frame);
        let _ = GetClientRect(hwnd, &mut client);
        let _ = ClientToScreen(hwnd, &mut origin);
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            x - (origin.x - frame.left),
            y - (origin.y - frame.top),
            width + (frame.right - frame.left) - client.right,
            height + (frame.bottom - frame.top) - client.bottom,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// Moves the flyout's client area to `(x, y)`, physical pixels, keeping its
/// size and its place in the z-order: a step of a card gliding from one
/// reading to another.
pub(crate) fn move_to(window: super::WindowHandle, x: i32, y: i32) {
    let hwnd = window.0;
    let (mut frame, mut origin) = (RECT::default(), POINT::default());
    unsafe {
        let _ = GetWindowRect(hwnd, &mut frame);
        let _ = ClientToScreen(hwnd, &mut origin);
        if (origin.x, origin.y) == (x, y) {
            return;
        }
        let _ = SetWindowPos(
            hwnd,
            None,
            x - (origin.x - frame.left),
            y - (origin.y - frame.top),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Brings the flyout window to the foreground.
pub(crate) fn activate(window: super::WindowHandle) {
    unsafe {
        let _ = SetForegroundWindow(window.0);
    }
}

/// Registers or clears a passive flyout and its opener for foreground-change dismissal.
pub(crate) fn dismiss_on_foreground(pair: Option<(super::WindowHandle, isize)>) {
    super::dismiss_on_foreground(pair.map(|(handle, opener)| (handle.raw(), opener)));
}

/// Hides the flyout window without activating or moving it.
pub(crate) fn hide(window: super::WindowHandle) {
    unsafe {
        let _ = SetWindowPos(
            window.0,
            None,
            0,
            0,
            0,
            0,
            SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Whether the flyout window is currently visible.
pub(crate) fn visible(window: super::WindowHandle) -> bool {
    super::is_visible(window.0)
}

/// The flyout's client area on screen, physical pixels (left, top, right,
/// bottom): what shows of it, without its invisible frame.
pub(crate) fn rect(window: super::WindowHandle) -> [i32; 4] {
    let (mut client, mut origin) = (RECT::default(), POINT::default());
    unsafe {
        let _ = GetClientRect(window.0, &mut client);
        let _ = ClientToScreen(window.0, &mut origin);
    }
    [
        origin.x,
        origin.y,
        origin.x + client.right,
        origin.y + client.bottom,
    ]
}
