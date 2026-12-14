//! The monitor's thread keeps its input apart from the taskbar's.
//!
//! Making a child window of another thread's window ties the two threads'
//! input together, as `AttachThreadInput` does: they share one input state
//! (the active window, the focus, the key state). Tied so to the thread of
//! an elevated Argus, the taskbar takes no input that a program without
//! elevation sends it (`SendInput`): User Interface Privilege Isolation
//! drops it, and the taskbar neither opens its menu nor answers a click from
//! such a program, as mouse gesture and button tools resend a right click
//! (#398). The monitor's window gets the pointer on its own thread either
//! way, so its thread unties the two as soon as it has made the window.

use windows::Win32::Foundation::{GetLastError, HWND};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// Unties this thread's input from that of `host`'s thread, which made
/// `host` the parent of a window of this thread; whether it untied them.
/// A host of this thread (a test's stand-in taskbar) ties nothing.
pub(super) fn untie(host: HWND) -> bool {
    let ours = unsafe { GetCurrentThreadId() };
    let theirs = unsafe { GetWindowThreadProcessId(host, None) };
    if theirs == 0 || theirs == ours {
        return false;
    }
    if unsafe { AttachThreadInput(ours, theirs, false) }.as_bool() {
        return true;
    }
    let code = unsafe { GetLastError() };
    argus_core::diagnostics::warn(
        "taskbar monitor input",
        format!("untie failed; code={:#x}", code.0),
    );
    false
}

#[cfg(test)]
mod tests {
    use super::untie;
    use std::sync::mpsc;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW,
        WINDOW_EX_STYLE, WM_QUIT, WS_CHILD, WS_EX_NOPARENTNOTIFY, WS_POPUP,
    };
    use windows::core::w;

    #[test]
    fn a_child_of_another_threads_window_leaves_that_threads_input_alone() {
        // Another thread's hidden window stands in for the taskbar.
        let (sent, got) = mpsc::channel();
        let shell = std::thread::spawn(move || unsafe {
            let host = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Argus test taskbar"),
                WS_POPUP,
                0,
                0,
                100,
                40,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            sent.send((host.0 as isize, GetCurrentThreadId())).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
            let _ = DestroyWindow(host);
        });
        let (host, theirs) = got.recv().unwrap();
        let host = HWND(host as _);
        let child = unsafe {
            CreateWindowExW(
                WS_EX_NOPARENTNOTIFY,
                w!("STATIC"),
                w!("Argus"),
                WS_CHILD,
                0,
                0,
                10,
                10,
                Some(host),
                None,
                None,
                None,
            )
        }
        .unwrap();
        // Making the child tied the two threads; untied, nothing is left
        // to untie.
        assert!(untie(host));
        let ours = unsafe { GetCurrentThreadId() };
        assert!(!unsafe { AttachThreadInput(ours, theirs, false) }.as_bool());
        // A window of this thread ties nothing.
        assert!(!untie(child));
        unsafe {
            DestroyWindow(child).unwrap();
            PostThreadMessageW(theirs, WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
        }
        shell.join().unwrap();
    }
}
