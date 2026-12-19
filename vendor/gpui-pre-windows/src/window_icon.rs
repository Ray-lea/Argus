use anyhow::{Context as _, Result};
use windows::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct WindowIcons {
    large: HICON,
    small: HICON,
}

impl WindowIcons {
    pub(crate) fn load() -> Result<Self> {
        let module =
            unsafe { GetModuleHandleW(None) }.context("unable to get module handle for icons")?;
        let large_width = unsafe { GetSystemMetrics(SM_CXICON) }.max(16);
        let large_height = unsafe { GetSystemMetrics(SM_CYICON) }.max(16);
        let small_width = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let small_height = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);

        let large = load_icon(module, large_width, large_height)?;
        let small = load_icon(module, small_width, small_height).unwrap_or(large);
        Ok(Self { large, small })
    }

    pub(crate) fn large(self) -> HICON {
        self.large
    }

    /// Sets the per-window icons that Windows 11 26H2 uses for taskbar buttons.
    pub(crate) fn apply(self, hwnd: HWND) {
        for (kind, icon) in [(ICON_SMALL, self.small), (ICON_BIG, self.large)] {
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
}

fn load_icon(module: HMODULE, width: i32, height: i32) -> Result<HICON> {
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
    .context("unable to load window icon")?;
    Ok(HICON(handle.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    fn window_icon(hwnd: HWND, kind: u32) -> HICON {
        unsafe {
            HICON(
                SendMessageW(
                    hwnd,
                    WM_GETICON,
                    Some(WPARAM(kind as usize)),
                    Some(LPARAM(0)),
                )
                .0 as _,
            )
        }
    }

    #[test]
    fn sets_small_and_large_window_icons() {
        let large = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap();
        let small = unsafe { LoadIconW(None, IDI_INFORMATION) }.unwrap();
        assert_ne!(large.0, small.0);

        let hwnd = unsafe {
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
        .unwrap();

        WindowIcons { large, small }.apply(hwnd);
        assert_eq!(window_icon(hwnd, ICON_BIG).0, large.0);
        assert_eq!(window_icon(hwnd, ICON_SMALL).0, small.0);
        unsafe { DestroyWindow(hwnd) }.unwrap();
    }
}
