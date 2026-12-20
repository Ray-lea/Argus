//! Argus patch: the foreground executor stops with the message loop. Close
//! native windows on its thread before OLE and the input method shut down.

use super::{PlatformCallbacks, WindowsPlatform, WindowsPlatformInner};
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

impl WindowsPlatformInner {
    /// A window GPUI dropped leaves the registry at once, as upstream has it,
    /// but its `DestroyWindow` waits for a task on the foreground executor,
    /// which stops with the message loop: `App::shutdown` drops every window
    /// after the loop has ended. Shutdown destroys these too.
    pub(crate) fn unregister_dropped_window(&self, hwnd: HWND) {
        self.unregister_window(hwnd);
        remember_closing(&mut self.state.closing_windows.borrow_mut(), hwnd);
    }
}

/// Adds a dropped window to those shutdown destroys, forgetting the ones
/// destroyed since.
fn remember_closing(closing: &mut Vec<HWND>, hwnd: HWND) {
    closing.retain(|&hwnd| on_this_thread(hwnd));
    closing.push(hwnd);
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
        let closing = std::mem::take(&mut *self.inner.state.closing_windows.borrow_mut());
        crate::memory_stats::windows(0);
        let (destroyed, remaining) = close_windows(
            windows.iter().map(|window| window.as_raw()).chain(closing),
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
    // skip windows an earlier close already destroyed.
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
    fn dropped_windows_wait_for_shutdown_until_they_are_destroyed() {
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
        };
        // Message-only windows: never shown.
        let make = || unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::w!("STATIC"),
                None,
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let (first, second, third) = (make(), make(), make());
        let mut closing = Vec::new();
        super::remember_closing(&mut closing, first);
        super::remember_closing(&mut closing, second);
        assert_eq!(closing, [first, second]);
        // A deferred close that ran in time leaves nothing for shutdown.
        unsafe { DestroyWindow(first).unwrap() };
        super::remember_closing(&mut closing, third);
        assert_eq!(closing, [second, third]);
        let counts = close_windows(closing.into_iter(), super::on_this_thread, |hwnd| unsafe {
            DestroyWindow(hwnd).unwrap()
        });
        assert_eq!(counts, (2, 0));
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
