//! Argus patch: the foreground executor stops with the message loop. Close
//! native windows on its thread before OLE and the input method shut down.

use super::{PlatformCallbacks, WindowsPlatform};
use gpui_util::ResultExt;
use std::sync::atomic::Ordering;
use windows::Win32::{
    Foundation::{DRAGDROP_E_NOTREGISTERED, HWND},
    System::{
        Ole::RevokeDragDrop,
        Power::{UnregisterPowerSettingNotification, UnregisterSuspendResumeNotification},
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::{DestroyWindow, GetWindowThreadProcessId, SW_HIDE, ShowWindow},
};

impl PlatformCallbacks {
    pub(super) fn quit_application(&self) {
        // WM_ENDSESSION may arrive during an update. Retry after the loop
        // only if the application was still borrowed on the first attempt.
        if let Some(mut quit) = self.quit.take()
            && !quit()
        {
            self.quit.set(Some(quit));
        }
    }
}

impl WindowsPlatform {
    pub(super) fn shutdown_windows(&self) {
        if self.windows_closed.replace(true) {
            return;
        }
        if let Some(stop) = self.vsync_stop.borrow_mut().take() {
            stop.store(true, Ordering::Release);
            self.inner.state.frame_wake.wake();
        }
        // DestroyWindow re-enters window procedures. Release the registry
        // lock first, and include windows whose deferred close is pending.
        let windows = std::mem::take(&mut *self.raw_window_handles.write());
        crate::memory_stats::windows(0);
        let (destroyed, remaining) = close_windows(
            windows.iter().map(|window| window.as_raw()),
            on_this_thread,
            |hwnd| {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                destroy_window(hwnd);
            },
        );
        unsafe {
            if let Some(notification) = self.suspend_resume_notification.borrow_mut().take() {
                // SAFETY: notification was returned by RegisterSuspendResumeNotification.
                UnregisterSuspendResumeNotification(notification).log_err();
            }
            if let Some(notification) = self.power_saving_notification.borrow_mut().take() {
                UnregisterPowerSettingNotification(notification).log_err();
            }
            DestroyWindow(self.handle).log_err();
        }
        log::info!(
            target: "argus::windows",
            "GPUI shutdown: destroyed={destroyed}; remaining={remaining}; platform_alive={}",
            on_this_thread(self.handle)
        );
    }
}

fn on_this_thread(hwnd: HWND) -> bool {
    unsafe { GetWindowThreadProcessId(hwnd, None) == GetCurrentThreadId() }
}

fn close_windows(
    windows: impl DoubleEndedIterator<Item = HWND>,
    live: impl Fn(HWND) -> bool,
    mut close: impl FnMut(HWND),
) -> (usize, usize) {
    let mut destroyed = 0;
    let mut remaining = 0;
    // Owners are created first. Close their popups before the owners, and
    // skip stale entries whose WM_GPUI_CLOSE_ONE_WINDOW is still queued.
    for hwnd in windows.rev().filter(|&hwnd| live(hwnd)) {
        close(hwnd);
        if live(hwnd) {
            remaining += 1;
        } else {
            destroyed += 1;
        }
    }
    (destroyed, remaining)
}

pub(crate) fn destroy_window(hwnd: HWND) {
    unsafe {
        // Elevated Argus may already have switched to WM_DROPFILES.
        if let Err(error) = RevokeDragDrop(hwnd)
            && error.code() != DRAGDROP_E_NOTREGISTERED
        {
            log::warn!(target: "argus::windows", "RevokeDragDrop failed; code={:#010x}", error.code().0 as u32);
        }
        DestroyWindow(hwnd).log_err();
    }
}

#[cfg(test)]
mod tests {
    use super::{HWND, PlatformCallbacks, close_windows};
    use std::{cell::Cell, rc::Rc};

    #[test]
    fn shutdown_closes_live_windows_synchronously_without_dispatching_tasks() {
        let main = HWND(1 as _);
        let stale = HWND(2 as _);
        let popup = HWND(3 as _);
        let popup_alive = Cell::new(true);
        let mut calls = Vec::new();
        let counts = close_windows(
            [main, stale, popup].into_iter(),
            |hwnd| hwnd == main || (hwnd == popup && popup_alive.get()),
            |hwnd| {
                calls.push(hwnd);
                if hwnd == popup {
                    popup_alive.set(false);
                }
            },
        );
        assert_eq!(calls, [popup, main]);
        assert_eq!(counts, (1, 1));
    }

    #[test]
    fn closing_a_window_can_also_destroy_another_pending_window() {
        let main = HWND(1 as _);
        let popup = HWND(2 as _);
        let live = Cell::new(true);
        let counts = close_windows(
            [main, popup].into_iter(),
            |_| live.get(),
            |hwnd| {
                assert_eq!(hwnd, popup);
                live.set(false);
            },
        );
        assert_eq!(counts, (1, 0));
    }

    #[test]
    fn session_end_retries_a_borrowed_app_but_never_repeats_a_completed_quit() {
        let callbacks = PlatformCallbacks::default();
        let calls = Rc::new(Cell::new(0));
        let attempts = calls.clone();
        callbacks.quit.set(Some(Box::new(move || {
            attempts.set(attempts.get() + 1);
            attempts.get() == 2
        })));
        callbacks.quit_application();
        callbacks.quit_application();
        callbacks.quit_application();
        assert_eq!(calls.get(), 2);
    }
}
