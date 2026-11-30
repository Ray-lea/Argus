//! Which processes own an app window (the test Task Manager uses to list a
//! process under "Apps" rather than "Background processes"), and the window
//! state and actions offered on a foreground process's context menu.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE, GetLastError, HWND, LPARAM, RECT,
    SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetWindow, GetWindowLongPtrW,
    GetWindowPlacement, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    PostMessageW, SHOW_WINDOW_CMD, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOWMAXIMIZED,
    SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE, SetForegroundWindow, ShowWindowAsync, WINDOWPLACEMENT,
    WM_CLOSE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, w};

use crate::actions::{self, ActionError};

/// Current placement state of a process's main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowState {
    Normal,
    Minimized,
    Maximized,
}

/// Window management operation for a foreground process, following System
/// Informer's `Window` submenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowAction {
    BringToFront,
    Restore,
    Minimize,
    Maximize,
    Close,
}

/// Shell surfaces that are visible top-level windows but not apps.
const SHELL_CLASSES: [&str; 4] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
];

/// IDs of the processes that own at least one window shown on the taskbar.
pub fn owners() -> HashSet<u32> {
    let mut pids = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&raw mut pids as isize));
    }
    pids
}

/// Placement state of `pid`'s front-most taskbar window, or `None` when the
/// process has no controllable taskbar window (background processes, services,
/// or processes whose window has closed).
pub fn state(pid: u32) -> Option<WindowState> {
    if pid == 0 || pid == 4 {
        return None;
    }
    let hwnd = find_window(pid)?;
    placement_state(hwnd)
}

/// Performs `action` on the front-most taskbar window of the process instance
/// identified by `pid` + `create_time` (Unix ms; `0` skips the creation-time
/// check). Verifying the instance first prevents acting on a reused PID.
pub fn control(pid: u32, create_time: i64, action: WindowAction) -> Result<(), ActionError> {
    if pid == 0 || pid == 4 {
        return Err(ActionError::Refused);
    }
    if create_time < 0 {
        return Err(ActionError::NotFound);
    }
    // Keep the verified handle open across window lookup so the PID cannot be
    // recycled in between; if OpenProcess itself is denied on a protected GUI
    // process, still try the window operation and let UIPI decide.
    let verified = match actions::open_instance(pid, create_time, PROCESS_ACCESS_RIGHTS(0)) {
        Ok(handle) => Some(handle),
        Err(ActionError::AccessDenied) => None,
        Err(error) => return Err(error),
    };
    let hwnd = find_window(pid).ok_or(ActionError::NotFound)?;
    drop(verified);

    match action {
        WindowAction::BringToFront => {
            if placement_state(hwnd) == Some(WindowState::Minimized) {
                show_async(hwnd, SW_RESTORE)?;
            }
            if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                return Err(ActionError::NotFound);
            }
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            Ok(())
        }
        WindowAction::Restore => show_async(hwnd, SW_RESTORE),
        WindowAction::Minimize => show_async(hwnd, SW_MINIMIZE),
        WindowAction::Maximize => show_async(hwnd, SW_MAXIMIZE),
        WindowAction::Close => post_close(hwnd),
    }
}

struct WindowSearch {
    pid: u32,
    found: Option<HWND>,
}

/// Finds the first taskbar window of `pid` in Z-order (front to back).
fn find_window(pid: u32) -> Option<HWND> {
    let mut search = WindowSearch { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(visit_first), LPARAM(&raw mut search as isize));
    }
    search.found
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `owners` passes its set and outlives the enumeration.
    let pids = unsafe { &mut *(lparam.0 as *mut HashSet<u32>) };
    if let Some(pid) = app_window_owner(hwnd) {
        pids.insert(pid);
    }
    true.into()
}

unsafe extern "system" fn visit_first(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `find_window` passes `search` on the stack and outlives the enumeration.
    let search = unsafe { &mut *(lparam.0 as *mut WindowSearch) };
    if app_window_owner(hwnd) == Some(search.pid) {
        search.found = Some(hwnd);
        return false.into();
    }
    true.into()
}

fn placement_state(hwnd: HWND) -> Option<WindowState> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(hwnd, &mut placement) }.ok()?;
    Some(match placement.showCmd {
        cmd if cmd == SW_SHOWMINIMIZED.0 as u32
            || cmd == SW_MINIMIZE.0 as u32
            || cmd == SW_SHOWMINNOACTIVE.0 as u32 =>
        {
            WindowState::Minimized
        }
        cmd if cmd == SW_SHOWMAXIMIZED.0 as u32 => WindowState::Maximized,
        _ => WindowState::Normal,
    })
}

fn window_error(hwnd: HWND, error: WIN32_ERROR) -> ActionError {
    if error == ERROR_ACCESS_DENIED {
        ActionError::AccessDenied
    } else if error == ERROR_INVALID_WINDOW_HANDLE || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        ActionError::NotFound
    } else if error.0 == 0 {
        ActionError::Os("window operation rejected".into())
    } else {
        windows::core::Error::from_hresult(error.to_hresult()).into()
    }
}

fn show_async(hwnd: HWND, cmd: SHOW_WINDOW_CMD) -> Result<(), ActionError> {
    unsafe { SetLastError(WIN32_ERROR(0)) };
    if unsafe { ShowWindowAsync(hwnd, cmd) }.as_bool() {
        return Ok(());
    }
    let error = unsafe { GetLastError() };
    Err(window_error(hwnd, error))
}

fn post_close(hwnd: HWND) -> Result<(), ActionError> {
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|error| {
        if error.code() == ERROR_INVALID_WINDOW_HANDLE.to_hresult()
            || !unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            ActionError::NotFound
        } else {
            ActionError::from(error)
        }
    })
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn cloaked(hwnd: HWND) -> u32 {
    let mut value = 0u32;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut value).cast(),
            size_of::<u32>() as u32,
        )
    };
    if ok.is_ok() { value } else { 0 }
}

/// The process a taskbar window belongs to; None for every other window.
fn app_window_owner(hwnd: HWND) -> Option<u32> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        // Same rule as the taskbar: unowned and not a tool window, unless the
        // window asks for a taskbar button.
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        if ex & WS_EX_APPWINDOW.0 == 0 && (ex & WS_EX_TOOLWINDOW.0 != 0 || owned) {
            return None;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err()
            || rect.right <= rect.left
            || rect.bottom <= rect.top
        {
            return None;
        }
    }
    let class = class_name(hwnd);
    if SHELL_CLASSES.contains(&class.as_str()) {
        return None;
    }
    let cloak = cloaked(hwnd);
    if class == "ApplicationFrameWindow" {
        // A packaged app's frame belongs to ApplicationFrameHost; the app is
        // the process behind the core window inside it. A cloaked frame is a
        // suspended app that is no longer on screen.
        if cloak != 0 {
            return None;
        }
        let core =
            unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) }
                .ok()?;
        let pid = process_id(core);
        return (pid != 0 && pid != process_id(hwnd)).then_some(pid);
    }
    // DWM hides shell surfaces and background windows by cloaking them; the
    // shell also cloaks windows on other virtual desktops, which still count.
    // A packaged app's core window shows inside a frame, so one at the top
    // level that the shell cloaks is not on screen (a suspended Settings, the
    // input experience host).
    if cloak != 0 && (cloak != DWM_CLOAKED_SHELL || class == "Windows.UI.Core.CoreWindow") {
        return None;
    }
    let pid = process_id(hwnd);
    (pid != 0).then_some(pid)
}

#[cfg(test)]
mod tests {
    use super::{WindowAction, WindowState, control, owners, state};
    use crate::actions::ActionError;
    use crate::util::{filetime_ticks, ticks_to_unix_ms};
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::StationsAndDesktops::{
        CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
        DESKTOP_WRITEOBJECTS, HDESK, SetThreadDesktop,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThreadId, GetProcessTimes,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
        GetMessageW, GetWindowThreadProcessId, IsWindow, MSG, PM_REMOVE, PeekMessageW,
        PostThreadMessageW, RegisterClassW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_QUIT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    fn isolated_desktop() -> usize {
        static DESKTOP: OnceLock<usize> = OnceLock::new();
        *DESKTOP.get_or_init(|| {
            let name: Vec<u16> = format!("ArgusAppWindows-{}-{}", std::process::id(), unsafe {
                GetCurrentThreadId()
            })
            .encode_utf16()
            .chain(Some(0))
            .collect();
            unsafe {
                CreateDesktopW(
                    PCWSTR(name.as_ptr()),
                    PCWSTR::null(),
                    None,
                    Default::default(),
                    DESKTOP_CREATEWINDOW.0
                        | DESKTOP_ENUMERATE.0
                        | DESKTOP_READOBJECTS.0
                        | DESKTOP_WRITEOBJECTS.0,
                    None,
                )
                .expect("create isolated desktop")
                .0 as usize
            }
        })
    }

    fn on_isolated_desktop(body: impl FnOnce(usize) + Send + 'static) {
        static SERIAL: Mutex<()> = Mutex::new(());
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let raw = isolated_desktop();
        let (done_tx, done_rx) = mpsc::channel();
        let monitor = std::thread::spawn(move || {
            while done_rx.recv_timeout(Duration::from_millis(25)).is_err() {
                let mut fg_pid = 0;
                unsafe {
                    GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut fg_pid));
                }
                assert_ne!(
                    fg_pid,
                    std::process::id(),
                    "isolated window test touched the interactive foreground"
                );
            }
        });
        let result = std::thread::spawn(move || {
            unsafe {
                SetThreadDesktop(HDESK(raw as _)).expect("bind caller thread to desktop");
            }
            body(raw);
        })
        .join();
        let _ = done_tx.send(());
        monitor.join().unwrap();
        result.unwrap();
    }

    fn own_create_time() -> i64 {
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
            .expect("own process times");
        }
        ticks_to_unix_ms(filetime_ticks(created))
    }

    unsafe extern "system" fn test_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn spawn_window_thread(
        desktop: usize,
        ex_style: WINDOW_EX_STYLE,
        style: WINDOW_STYLE,
    ) -> (isize, u32, std::thread::JoinHandle<()>) {
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || unsafe {
            SetThreadDesktop(HDESK(desktop as _)).expect("bind window thread to desktop");
            static CLASS: OnceLock<()> = OnceLock::new();
            let hinstance = GetModuleHandleW(None).unwrap();
            CLASS.get_or_init(|| {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(test_wndproc),
                    hInstance: hinstance.into(),
                    lpszClassName: w!("ArgusTestAppWindow"),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(
                ex_style,
                w!("ArgusTestAppWindow"),
                w!("Test Window"),
                style,
                40,
                40,
                480,
                320,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("create test window");
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let tid = GetCurrentThreadId();
            ready_tx.send((hwnd.0 as isize, tid)).unwrap();

            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
            }
        });
        let (hwnd, tid) = ready_rx.recv().unwrap();
        (hwnd, tid, handle)
    }

    fn stop_window_thread(tid: u32, join: std::thread::JoinHandle<()>) {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        join.join().unwrap();
    }

    fn wait_until(mut check: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        check()
    }

    #[test]
    fn background_and_tool_windows_report_no_controllable_window() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            assert_eq!(state(0), None);
            assert_eq!(state(4), None);
            assert!(matches!(
                control(0, 0, WindowAction::Minimize),
                Err(ActionError::Refused)
            ));
            assert_eq!(state(me), None);
            assert!(matches!(
                control(me, own_create_time(), WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));

            // Invisible window: stays a background process.
            let (_, tid, join) =
                spawn_window_thread(desktop, WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW);
            assert_eq!(state(me), None);
            assert!(!owners().contains(&me));
            stop_window_thread(tid, join);

            // Visible tool window: excluded from taskbar windows and the menu.
            let (_, tid, join) =
                spawn_window_thread(desktop, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
            assert_eq!(state(me), None);
            assert!(!owners().contains(&me));
            stop_window_thread(tid, join);
        });
    }

    #[test]
    fn window_actions_follow_placement_and_guard_against_pid_reuse() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let created = own_create_time();
            let (raw_hwnd, tid, join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );

            assert!(owners().contains(&me));
            assert_eq!(state(me), Some(WindowState::Normal));

            // Mismatched creation time (reused PID) is rejected without touching the window.
            assert!(matches!(
                control(me, created + 1_000, WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));
            assert_eq!(state(me), Some(WindowState::Normal));

            // Maximize -> BringToFront keeps it maximized -> Restore returns to normal.
            control(me, created, WindowAction::Maximize).expect("maximize");
            assert!(wait_until(|| state(me) == Some(WindowState::Maximized)));

            control(me, created, WindowAction::BringToFront).expect("bring maximized to front");
            assert_eq!(state(me), Some(WindowState::Maximized));

            control(me, created, WindowAction::Restore).expect("restore from maximized");
            assert!(wait_until(|| state(me) == Some(WindowState::Normal)));

            // Minimize -> BringToFront restores the minimized window back onto the desktop.
            control(me, created, WindowAction::Minimize).expect("minimize");
            assert!(wait_until(|| state(me) == Some(WindowState::Minimized)));

            control(me, created, WindowAction::BringToFront).expect("bring minimized to front");
            assert!(wait_until(|| state(me) == Some(WindowState::Normal)));

            // Close posts WM_CLOSE, destroying the window cleanly.
            control(me, created, WindowAction::Close).expect("close window");
            assert!(wait_until(|| {
                !unsafe { IsWindow(Some(HWND(raw_hwnd as _))) }.as_bool()
            }));
            assert_eq!(state(me), None);
            assert!(matches!(
                control(me, created, WindowAction::Restore),
                Err(ActionError::NotFound)
            ));

            stop_window_thread(tid, join);
        });
    }
}
