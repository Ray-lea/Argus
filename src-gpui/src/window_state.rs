//! Remember normal placement rather than minimized/maximized screen bounds.
//! A hidden start stays hidden; maximization is applied at its first showing.
//! The placement lives in `preferences.json` (`argus_app::preferences`).

use argus_app::preferences::WindowPlacement;
use std::{
    path::PathBuf,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 0x5753_5441;
const TIMER: usize = 0xA673;
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static MAXIMIZE_ON_SHOW: AtomicBool = AtomicBool::new(false);
static SUPPRESSED: AtomicBool = AtomicBool::new(false);
static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Stops persisting window placement (used when portable cleanup removes app
/// data right before exit).
pub fn suppress() {
    SUPPRESSED.store(true, Ordering::Release);
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
    Some(placement)
}

/// A move across DPIs can synchronously send WM_DPICHANGED. GPUI adopts
/// the new DPI and, for a normal window, applies the suggested scaled
/// rectangle. Our saved frame is already in physical pixels. Apply it once
/// more at the destination DPI, keeping WINDOWPLACEMENT's workspace origin
/// and letting Windows relocate an off-screen window on both passes.
fn restore(
    saved: &WINDOWPLACEMENT,
    dpi: impl Fn() -> u32,
    mut apply: impl FnMut(&WINDOWPLACEMENT) -> bool,
) -> bool {
    let before = dpi();
    if !apply(saved) {
        return false;
    }
    let after = dpi();
    if before != 0 && after != 0 && before != after {
        // Even if the correction fails, the original show state was applied.
        apply(saved);
    }
    true
}

/// Restores the saved placement and saves it again as the window moves.
/// `file` is the preferences file.
pub fn install(hwnd: HWND, file: PathBuf) {
    if let Some(saved) = argus_app::preferences::window(&file) {
        let [left, top, right, bottom] = saved.rect;
        let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
        let restored = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            // A window already shown takes the placement now; a hidden one
            // stays hidden and maximizes when it is first shown.
            showCmd: match (visible, saved.maximized) {
                (false, _) => SW_HIDE.0 as u32,
                (true, true) => SW_SHOWMAXIMIZED.0 as u32,
                (true, false) => SW_SHOWNORMAL.0 as u32,
            },
            rcNormalPosition: RECT {
                left,
                top,
                right,
                bottom,
            },
            ..Default::default()
        };
        if restore(
            &restored,
            || unsafe { GetDpiForWindow(hwnd) },
            |p| unsafe { SetWindowPlacement(hwnd, p) }.is_ok(),
        ) {
            MAXIMIZE_ON_SHOW.store(saved.maximized && !visible, Ordering::Relaxed);
        }
    }
    let _ = FILE.set(file);
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(window_proc), SUBCLASS, 0);
    }
}

/// Before the window is shown: a maximized placement saved while it was
/// hidden applies now.
pub fn prepare_show(hwnd: HWND) {
    if !MAXIMIZE_ON_SHOW.swap(false, Ordering::Relaxed) {
        return;
    }
    if let Some(mut saved) = placement(hwnd) {
        // Restore a maximized placement without activating the user's desktop.
        saved.flags = WPF_RESTORETOMAXIMIZED;
        saved.showCmd = SW_SHOWMINNOACTIVE.0 as u32;
        unsafe {
            let _ = SetWindowPlacement(hwnd, &saved);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Saves the current placement (also before the process exits).
pub fn flush() {
    if SUPPRESSED.load(Ordering::Acquire) {
        return;
    }
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut _);
    if hwnd.0.is_null() || crate::window_motion::changing_visibility() {
        return;
    }
    let Some(file) = FILE.get() else {
        return;
    };
    if let Some(p) = placement(hwnd) {
        let r = p.rcNormalPosition;
        let maximized = MAXIMIZE_ON_SHOW.load(Ordering::Relaxed)
            || unsafe { IsZoomed(hwnd).as_bool() }
            || (unsafe { IsIconic(hwnd).as_bool() } && p.flags.contains(WPF_RESTORETOMAXIMIZED));
        let saved = WindowPlacement {
            rect: [r.left, r.top, r.right, r.bottom],
            maximized,
        };
        if let Err(error) = argus_app::preferences::save_window(file, saved) {
            argus_core::diagnostics::warn(
                "save window placement",
                argus_core::diagnostics::io(&error),
            );
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if matches!(msg, WM_CLOSE | WM_QUERYENDSESSION | WM_EXITSIZEMOVE) {
        flush();
    }
    let result = unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
    if msg == WM_WINDOWPOSCHANGED && !crate::window_motion::changing_visibility() {
        if unsafe { IsWindowVisible(hwnd).as_bool() } {
            prepare_show(hwnd);
        }
        unsafe {
            SetTimer(Some(hwnd), TIMER, 500, Some(settled));
        }
    }
    result
}

unsafe extern "system" fn settled(hwnd: HWND, _: u32, id: usize, _: u32) {
    unsafe {
        let _ = KillTimer(Some(hwnd), id);
    }
    flush();
}

#[cfg(test)]
mod tests {
    use super::{RECT, SW_HIDE, SW_SHOWNORMAL, WINDOWPLACEMENT, restore};
    use std::cell::Cell;

    #[test]
    fn repeated_restores_keep_the_saved_physical_frame() {
        for (from, to, left, width, height, scaled) in [
            (168, 96, 2700, 1421, 1003, (812, 573)),
            (144, 96, 3900, 1445, 1036, (963, 691)),
            (144, 96, 2700, 907, 804, (605, 536)),
            (96, 144, -1800, 1001, 701, (1502, 1052)),
            (144, 144, 300, 1445, 1036, (1445, 1036)),
        ] {
            let original = RECT {
                left,
                top: 16,
                right: left + width,
                bottom: 16 + height,
            };
            let mut frame = original;
            for show in [SW_SHOWNORMAL, SW_HIDE] {
                let saved = WINDOWPLACEMENT {
                    rcNormalPosition: frame,
                    showCmd: show.0 as u32,
                    ..Default::default()
                };
                let dpi = Cell::new(from);
                let mut passes = Vec::new();
                assert!(restore(
                    &saved,
                    || dpi.get(),
                    |p| {
                        assert_eq!(p.showCmd, saved.showCmd);
                        // Model GPUI accepting the system's suggested frame on a
                        // DPI change. The next launch reads back the final frame.
                        let old = dpi.replace(to) as i32;
                        let scale = |px: i32| (px * to as i32 + old / 2) / old;
                        frame = p.rcNormalPosition;
                        frame.right = frame.left + scale(frame.right - frame.left);
                        frame.bottom = frame.top + scale(frame.bottom - frame.top);
                        passes.push((frame.right - frame.left, frame.bottom - frame.top));
                        true
                    }
                ));
                assert_eq!(passes[0], scaled);
                assert_eq!(passes.len(), if from == to { 1 } else { 2 });
                assert_eq!(frame, original);
            }
        }
    }
}
