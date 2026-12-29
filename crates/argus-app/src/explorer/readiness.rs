//! Observe Explorer's taskbar creation broadcast for one restart.

use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    HANDLE, HWND, LPARAM, LRESULT, WAIT_EVENT, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DestroyWindow, DispatchMessageW, MSG,
    MSGFLT_ALLOW, MsgWaitForMultipleObjectsEx, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
    PostQuitMessage, QS_SENDMESSAGE, RegisterWindowMessageW, WM_QUIT, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Error, PCWSTR, Result, w};

use super::Identity;
use super::native::{current, taskbar};

type Desktop = (Identity, HWND);

#[derive(Default)]
pub(super) struct Candidate(Option<(Desktop, Instant)>);

impl Candidate {
    // Count responsiveness while waiting for the broadcast. Do not add an
    // extra second after the taskbar finally finishes initializing.
    pub(super) fn confirmed(
        &mut self,
        sample: Option<Desktop>,
        announced: Option<Desktop>,
        now: Instant,
    ) -> bool {
        if let Some((desktop, since)) = self.0
            && sample == Some(desktop)
        {
            return announced == sample && now.duration_since(since) >= Duration::from_secs(1);
        }
        self.0 = sample.map(|desktop| (desktop, now));
        false
    }
}

pub(super) struct TaskbarNotice {
    window: HWND,
    message: u32,
    desktop: Box<Cell<Option<Desktop>>>,
}

impl TaskbarNotice {
    pub(super) fn listen() -> Result<Self> {
        let message = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if message == 0 {
            return Err(Error::from_thread());
        }
        // Broadcasts only reach top-level windows, not message-only windows.
        let window = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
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
        }?;
        let notice = Self {
            window,
            message,
            desktop: Box::default(),
        };
        unsafe {
            if !SetWindowSubclass(
                window,
                Some(receive),
                message as usize,
                (&*notice.desktop as *const Cell<Option<Desktop>>) as usize,
            )
            .as_bool()
            {
                return Err(Error::from_thread());
            }
            // A standard desktop can notify an elevated Argus.
            ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None)?;
        }
        Ok(notice)
    }

    pub(super) fn announced(&self) -> Option<Desktop> {
        // Also dispatch sent notifications. Leave unrelated worker messages alone.
        let mut msg = MSG::default();
        if unsafe {
            PeekMessageW(
                &mut msg,
                Some(self.window),
                self.message,
                self.message,
                PM_REMOVE,
            )
        }
        .as_bool()
        {
            if msg.message == WM_QUIT {
                unsafe { PostQuitMessage(msg.wParam.0 as i32) };
            } else {
                unsafe { DispatchMessageW(&msg) };
            }
        }
        self.desktop.get()
    }
}

impl Drop for TaskbarNotice {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.window, Some(receive), self.message as usize);
            let _ = DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn receive(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg as usize == id {
        // The box stays at a fixed address until the subclass is removed
        // on this same thread. Never interpret data supplied in the message.
        let desktop = unsafe { &*(data as *const Cell<Option<Desktop>>) };
        if let Some(shell) = current()
            && let Some(tray) = taskbar(shell.pid)
        {
            desktop.set(Some((shell, tray)));
        }
        return LRESULT(0);
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

// A thread owning a top-level window must service synchronous broadcasts
// even during a slow exit. Keep the original deadline across wakeups.
pub(super) fn wait_for_exit(process: HANDLE, ms: u32) -> WAIT_EVENT {
    let deadline = Instant::now() + Duration::from_millis(ms.into());
    let mut remaining = ms;
    loop {
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&[process]),
                remaining,
                QS_SENDMESSAGE,
                Default::default(),
            )
        };
        if result.0 != WAIT_OBJECT_0.0 + 1 {
            return result;
        }
        unsafe {
            let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
        }
        remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u32;
        if remaining == 0 {
            return unsafe { WaitForSingleObject(process, 0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::ProcessBirthMs;
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW};

    fn desktop(birth: i64, window: usize) -> Desktop {
        (
            Identity {
                pid: 42,
                create_time: ProcessBirthMs::from_raw(birth),
            },
            HWND(window as *mut _),
        )
    }

    #[test]
    fn a_responsive_desktop_waits_for_its_own_taskbar_even_after_thirty_seconds() {
        let mut candidate = Candidate::default();
        let sample = Some(desktop(2, 1));
        let start = Instant::now();
        let later = start + Duration::from_secs(30);
        assert!(!candidate.confirmed(sample, None, start));
        assert!(!candidate.confirmed(sample, None, later));
        assert!(!candidate.confirmed(sample, Some(desktop(1, 1)), later));
        assert!(!candidate.confirmed(sample, Some(desktop(2, 2)), later));
        assert!(candidate.confirmed(sample, sample, later));
    }

    #[test]
    fn a_notice_does_not_skip_the_continuous_responsiveness_check() {
        let mut candidate = Candidate::default();
        let start = Instant::now();
        let first = Some(desktop(1, 1));
        let second = Some(desktop(1, 2));
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!candidate.confirmed(first, first, start));
        assert!(!candidate.confirmed(first, first, at(999)));
        assert!(!candidate.confirmed(second, second, at(1000)));
        assert!(!candidate.confirmed(None, second, at(1900)));
        assert!(!candidate.confirmed(second, second, at(2000)));
        assert!(candidate.confirmed(second, second, at(3000)));
    }

    #[test]
    fn sent_and_posted_notices_are_scoped_to_one_listener() {
        let Some(shell) = current() else { return };
        let Some(tray) = taskbar(shell.pid) else {
            return;
        };
        let expected = Some((shell, tray));
        for posted in [false, true] {
            let notice = TaskbarNotice::listen().unwrap();
            assert_eq!(notice.announced(), None);
            unsafe {
                if posted {
                    PostMessageW(Some(notice.window), notice.message, WPARAM(0), LPARAM(0))
                        .unwrap();
                } else {
                    SendMessageW(
                        notice.window,
                        notice.message,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    );
                }
            }
            assert_eq!(notice.announced(), expected);
        }
    }
}
