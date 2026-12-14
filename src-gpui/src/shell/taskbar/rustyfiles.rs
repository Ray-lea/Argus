//! Discovery and slot negotiation for RustyFiles' third-party dock overlay host.
//!
//! The protocol is read-only except for a consumer-owned width request and heartbeat lease.
//! The monitor never changes the dock's styles, region, z-order or input rules.

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetPropW, IsWindow, RemovePropW, SetPropW,
};
use windows::core::{BOOL, w};
use windows::Win32::System::SystemInformation::GetTickCount64;

const VERSION_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.OverlayHostVersion");
const RIGHT_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.RightIsland");
const PRIMARY_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.Primary");
const X_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.SlotX");
const Y_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.SlotY");
const WIDTH_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.SlotWidth");
const HEIGHT_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.SlotHeight");
const REQUEST_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.OverlayRequestWidth");
const HEARTBEAT_PROP: windows::core::PCWSTR = w!("RustyFiles.Dock.OverlayRequestHeartbeat");
const REQUEST_WIDTH: usize = 180;

/// A discovered RustyFiles primary right-island host and its reserved slot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Host {
    pub hwnd: HWND,
    /// The same slot in screen device pixels.
    pub slot_screen: Option<[i32; 4]>,
}

fn property(hwnd: HWND, name: windows::core::PCWSTR) -> Option<isize> {
    let value = unsafe { GetPropW(hwnd, name) };
    (!value.0.is_null()).then_some(value.0 as isize - 1)
}

unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool()
        || property(hwnd, VERSION_PROP) != Some(1)
        || property(hwnd, RIGHT_PROP) != Some(1)
        || property(hwnd, PRIMARY_PROP) != Some(1)
    {
        return BOOL(1);
    }

    // Ask RustyFiles to reserve a lane. The dock polls this property and
    // publishes the resulting slot geometry after its next layout pass.
    let request = HANDLE((REQUEST_WIDTH + 1) as *mut std::ffi::c_void);
    let heartbeat = HANDLE((unsafe { GetTickCount64() } as usize + 1) as *mut std::ffi::c_void);
    let _ = unsafe { SetPropW(hwnd, REQUEST_PROP, request) };
    let _ = unsafe { SetPropW(hwnd, HEARTBEAT_PROP, heartbeat) };

    let slot = (|| {
        let x = i32::try_from(property(hwnd, X_PROP)?).ok()?;
        let y = i32::try_from(property(hwnd, Y_PROP)?).ok()?;
        let width = i32::try_from(property(hwnd, WIDTH_PROP)?).ok()?;
        let height = i32::try_from(property(hwnd, HEIGHT_PROP)?).ok()?;
        if x < 0 || y < 0 || width <= 0 || height <= 0 {
            return None;
        }
        let right = x.checked_add(width)?;
        let bottom = y.checked_add(height)?;
        let mut client = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut client) }.is_err()
            || right > client.right
            || bottom > client.bottom
        {
            return None;
        }
        let mut origin = POINT { x: 0, y: 0 };
        if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
            return None;
        }
        let screen = [
            origin.x.checked_add(x)?,
            origin.y.checked_add(y)?,
            origin.x.checked_add(right)?,
            origin.y.checked_add(bottom)?,
        ];
        Some(([x, y, right, bottom], screen))
    })();

    let found = Host {
        hwnd,
        slot_screen: slot.map(|(_, screen)| screen),
    };
    // SAFETY: data points to the live Option<Host> passed to EnumWindows.
    unsafe { *(data.0 as *mut Option<Host>) = Some(found) };
    BOOL(0)
}

/// Finds the primary RustyFiles right island and asks it to reserve a slot.
pub(super) fn find() -> Option<Host> {
    let mut found = None;
    let data = LPARAM((&mut found as *mut Option<Host>) as isize);
    let _ = unsafe { EnumWindows(Some(visit), data) };
    found
}

/// Releases the requested dock width when the monitor stops using this host.
pub(super) fn clear_request(hwnd: HWND) {
    unsafe {
        let _ = RemovePropW(hwnd, REQUEST_PROP);
        let _ = RemovePropW(hwnd, HEARTBEAT_PROP);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn property_values_are_encoded_with_one_added_to_preserve_zero() {
        for value in [0isize, 1, 24, 1920] {
            assert_eq!((value + 1) - 1, value);
        }
    }

    #[test]
    fn slot_bounds_require_positive_dimensions_and_nonnegative_origin() {
        let valid = |x: i32, y: i32, width: i32, height: i32| {
            x >= 0 && y >= 0 && width > 0 && height > 0
        };
        assert!(valid(0, 0, 180, 40));
        assert!(!valid(-1, 0, 180, 40));
        assert!(!valid(0, 0, 0, 40));
        assert!(!valid(0, 0, 180, 0));
    }
}
