//! Argus patch: the Windows 11 compositor clock, shared by the platform's
//! frame clock and the renderer's chart-layer policy, and whether there is a
//! compositor to present to.
use std::sync::LazyLock;

use windows::Win32::{
    Foundation::{HANDLE, HWND},
    Graphics::Dwm::DwmIsCompositionEnabled,
    System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
    UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, WS_EX_NOREDIRECTIONBITMAP},
};
use windows::core::{s, w};

pub type CompositorClock = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

pub fn compositor_clock() -> Option<CompositorClock> {
    static CLOCK: LazyLock<Option<CompositorClock>> = LazyLock::new(|| unsafe {
        // The renderer already links dcomp.dll. Resolve the Windows 11 export
        // dynamically so the executable still loads on Windows 10.
        let module = GetModuleHandleW(w!("dcomp.dll")).ok()?;
        let entry = GetProcAddress(module, s!("DCompositionWaitForCompositorClock"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            CompositorClock,
        >(entry))
    });
    *CLOCK
}

pub fn compositor_clock_available() -> bool {
    compositor_clock().is_some()
}

/// Whether `dwm.exe` is composing the desktop. It is always on in a healthy
/// session, but it can crash or be ended, and until Windows starts it again
/// there is none. The compositor clock keeps reporting ticks meanwhile and
/// presenting keeps succeeding, so neither tells.
///
/// That `DwmIsCompositionEnabled` turns FALSE then is observed, not promised:
/// its documentation says that it is always TRUE from Windows 8 on. It was
/// seen on Windows builds 26100 and 26300 after `dwm.exe` was ended, and in
/// session 0, which has no compositor. Should a build answer TRUE regardless,
/// or the call fail, windows go on drawing; the live test `compositor_loss`
/// in Argus notices.
pub fn compositor_running() -> bool {
    unsafe { DwmIsCompositionEnabled() }.map_or(true, |enabled| enabled.as_bool())
}

/// Whether frames of the window have somewhere to go, given whether the
/// compositor is running. A window without a redirection bitmap reaches the
/// screen only through DirectComposition. Presenting its swap chain without a
/// compositor returns `S_OK`, shows nothing and leaves a composition object
/// and a shared sync object open in this process for every frame (Windows
/// build 26100 and later); they stay until the device is destroyed. Swap
/// chains of ordinary windows leave nothing behind.
pub fn frames_reach_compositor(hwnd: HWND, compositor: bool) -> bool {
    compositor
        || unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOREDIRECTIONBITMAP.0 == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP,
    };

    #[test]
    fn only_windows_without_a_redirection_bitmap_need_the_compositor() {
        let reach = |style: WINDOW_EX_STYLE, compositor| unsafe {
            let hwnd = CreateWindowExW(
                style,
                w!("Static"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let reach = frames_reach_compositor(hwnd, compositor);
            DestroyWindow(hwnd).unwrap();
            reach
        };
        assert!(reach(WS_EX_NOREDIRECTIONBITMAP, true));
        assert!(!reach(WS_EX_NOREDIRECTIONBITMAP, false));
        assert!(reach(WINDOW_EX_STYLE(0), true));
        assert!(reach(WINDOW_EX_STYLE(0), false));
    }
}
