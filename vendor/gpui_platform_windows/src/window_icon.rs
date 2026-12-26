//! Give each window its own large and small icons.
//!
//! Windows 11 26H2 takes a taskbar button's icon from the window's
//! `WM_SETICON` icons and no longer falls back to the window class, so a
//! window with only `WNDCLASSW::hIcon` showed the default blank icon.
use windows::{
    Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*},
    core::PCWSTR,
};

/// Sets `large`, the class icon loaded at the system large icon size, and the
/// executable's icon at the system small icon size (or `large` when that
/// fails to load) as `hwnd`'s own icons.
pub(super) fn apply(hwnd: HWND, large: HICON) {
    set(hwnd, large, small_icon().unwrap_or(large));
}

fn small_icon() -> Option<HICON> {
    let module = unsafe { GetModuleHandleW(None) }.ok()?;
    let width = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
    let height = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);
    // Shared like the class icon: Windows caches it, so it is never destroyed
    // and later windows get the same handle.
    let handle = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            width,
            height,
            LR_SHARED,
        )
    }
    .ok()?;
    Some(HICON(handle.0))
}

fn set(hwnd: HWND, large: HICON, small: HICON) {
    for (kind, icon) in [(ICON_SMALL, small), (ICON_BIG, large)] {
        if icon.is_invalid() {
            continue;
        }
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    fn window_icon(hwnd: HWND, kind: u32) -> HICON {
        let result = unsafe {
            SendMessageW(
                hwnd,
                WM_GETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(0)),
            )
        };
        HICON(result.0 as _)
    }

    fn hidden_window() -> HWND {
        unsafe {
            CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap()
    }

    #[test]
    fn sets_small_and_large_window_icons() {
        let large = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        let small = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap();
        assert_ne!(large.0, small.0);
        let hwnd = hidden_window();
        set(hwnd, large, small);
        assert_eq!(window_icon(hwnd, ICON_BIG).0, large.0);
        assert_eq!(window_icon(hwnd, ICON_SMALL).0, small.0);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }

    #[test]
    fn falls_back_to_the_large_icon_without_an_executable_icon() {
        // The test executable has no icon resource 1.
        let large = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        let hwnd = hidden_window();
        apply(hwnd, large);
        assert_eq!(window_icon(hwnd, ICON_BIG).0, large.0);
        assert_eq!(window_icon(hwnd, ICON_SMALL).0, large.0);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }
}
