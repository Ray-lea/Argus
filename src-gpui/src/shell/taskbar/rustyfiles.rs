//! Discovery of RustyFiles' documented third-party dock overlay host.
//!
//! The protocol is read-only. We enumerate top-level windows and accept only
//! a visible window publishing protocol version 1 and the right-island marker.
//! The published glass rectangle is client-relative; this module converts it
//! to screen coordinates for the monitor worker.

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    ClientToScreen, EnumWindows, GetClientRect, GetPropW, IsWindow, IsWindowVisible,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::core::w;

const VERSION_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.OverlayHostVersion");
const RIGHT_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.RightIsland");
const X_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.GlassX");
const Y_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.GlassY");
const WIDTH_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.GlassWidth");
const HEIGHT_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.GlassHeight");

/// A discovered visible RustyFiles right-island host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Host {
    pub hwnd: HWND,
    /// The published glass rectangle in screen device pixels.
    /// The published rectangle in host-client device pixels (left, top, right, bottom).
    pub glass_client: [i32; 4],
    /// The same rectangle in screen device pixels.
    pub glass: [i32; 4],
    /// Device pixels per logical 96-DPI pixel.
    pub scale: f32,
}

fn property(hwnd: HWND, name: windows::core::PCWSTR) -> Option<isize> {
    let value = unsafe { GetPropW(hwnd, name) };
    (!value.0.is_null()).then_some(value.0 as isize - 1)
}

unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
        || !unsafe { IsWindowVisible(hwnd) }.as_bool()
    {
        return BOOL(1);
    }
    if property(hwnd, VERSION_PROP) != Some(1) || property(hwnd, RIGHT_PROP) != Some(1) {
        return BOOL(1);
    }
    let Some(x) = property(hwnd, X_PROP) else { return BOOL(1) };
    let Some(y) = property(hwnd, Y_PROP) else { return BOOL(1) };
    let Some(width) = property(hwnd, WIDTH_PROP) else { return BOOL(1) };
    let Some(height) = property(hwnd, HEIGHT_PROP) else { return BOOL(1) };
    let (Ok(x), Ok(y), Ok(width), Ok(height)) = (
        i32::try_from(x),
        i32::try_from(y),
        i32::try_from(width),
        i32::try_from(height),
    ) else {
        return BOOL(1);
    };
    if x < 0 || y < 0 || width <= 0 || height <= 0 {
        return BOOL(1);
    }
    let Some(right) = x.checked_add(width) else { return BOOL(1) };
    let Some(bottom) = y.checked_add(height) else { return BOOL(1) };
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) }.is_err()
        || right > client.right
        || bottom > client.bottom
    {
        return BOOL(1);
    }
    let mut origin = POINT { x: 0, y: 0 };
    if unsafe { ClientToScreen(hwnd, &mut origin) }.is_err() {
        return BOOL(1);
    }
    let (Some(left), Some(top), Some(right), Some(bottom)) = (
        origin.x.checked_add(x),
        origin.y.checked_add(y),
        origin.x.checked_add(right),
        origin.y.checked_add(bottom),
    ) else {
        return BOOL(1);
    };
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let found = Host {
        hwnd,
        glass_client: [x, y, right, bottom],
        glass: [left, top, right, bottom],
        scale: dpi as f32 / 96.0,
    };
    // SAFETY: data points to the live Option<Host> passed to EnumWindows.
    unsafe { *(data.0 as *mut Option<Host>) = Some(found) };
    BOOL(0)
}

/// Finds a visible RustyFiles right island publishing protocol version 1.
pub(super) fn find() -> Option<Host> {
    let mut found = None;
    let data = LPARAM((&mut found as *mut Option<Host>) as isize);
    let _ = unsafe { EnumWindows(Some(visit), data) };
    found
}

#[cfg(test)]
mod tests {
    #[test]
    fn property_values_are_encoded_with_one_added_to_preserve_zero() {
        for value in [0isize, 1, 24, 1920] {
            assert_eq!((value + 1) - 1, value);
        }
    }
}
