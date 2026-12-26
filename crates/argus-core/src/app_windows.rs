//! Which processes own an app window (the test Task Manager uses to list a
//! process under "Apps" rather than "Background processes"), the window state
//! and actions offered on a foreground process's context menu, and Z-order
//! window hit-testing for the crosshair window picker.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::identity::ProcessBirthMs;

/// A window the taskbar shows a button for, as an app row lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskbarWindow {
    /// The process the window belongs to; a packaged app's frame counts as
    /// the app's (`app_window_owner`).
    pub pid: u32,
    /// The window handle (`HWND`) as an integer: what a window action names.
    pub handle: isize,
    /// The window's caption, empty when it has none.
    pub title: Arc<str>,
    /// When the window stopped responding (ms since the Unix epoch), as far
    /// as the samples tell: Windows calls a window hung once its thread has
    /// not taken messages for 5 s (`IsHungAppWindow`), so the first sample
    /// that finds it hung puts the start 5 s before, and later ones keep that
    /// (`HungWindows`). None while it responds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hung_since: Option<i64>,
}

/// Result of one top-level window enumeration pass: taskbar windows for
/// "Apps" classification and window rows, PIDs owning a top-level window that
/// detaches Stage 5 ancestry from a different-named parent, and visible
/// `PseudoConsoleWindow` process PIDs mapped to their owning terminal host PID.
#[derive(Debug, Default)]
pub struct WindowScan {
    pub taskbar: Vec<TaskbarWindow>,
    pub detaching_pids: std::collections::HashSet<u32>,
    pub console_hosts: std::collections::HashMap<u32, u32>,
}

/// How long Windows waits for a window's thread before it calls the window
/// hung (`IsHungAppWindow`).
pub const HUNG_AFTER_MS: i64 = 5_000;

/// Keeps the start of each window's hang from sample to sample, so a window
/// that stays unresponsive reports when it first stopped. Holds only the
/// windows hung in the last sample.
#[derive(Debug, Default)]
pub struct HungWindows {
    since: std::collections::HashMap<(u32, isize), i64>,
}

impl HungWindows {
    /// Gives each hung window in `windows` the earliest start seen while it
    /// has stayed hung, and forgets the windows that respond again or closed.
    pub fn carry(&mut self, windows: &mut [TaskbarWindow]) {
        let mut next = std::collections::HashMap::new();
        for window in windows.iter_mut() {
            let Some(seen) = window.hung_since else {
                continue;
            };
            let key = (window.pid, window.handle);
            let since = self.since.get(&key).map_or(seen, |&kept| kept.min(seen));
            window.hung_since = Some(since);
            next.insert(key, since);
        }
        self.since = next;
    }
}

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

/// A process's front-most taskbar window as a "Window" submenu shows it: the
/// handle that names the window to the action chosen from the menu, and its
/// placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessWindow {
    /// The window handle (`HWND`) as an integer.
    pub handle: isize,
    pub state: WindowState,
}

/// A visible window hit at a screen point, resolved to its owning process
/// instance and visible frame bounds `[left, top, right, bottom]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedWindow {
    pub pid: u32,
    pub create_time: Option<ProcessBirthMs>,
    pub bounds: [i32; 4],
}

#[cfg(any(windows, test))]
fn decode_title(wide: &[u16]) -> Arc<str> {
    let decoded = String::from_utf16_lossy(wide);
    Arc::from(decoded.trim())
}

#[cfg(windows)]
mod native {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};

    use windows::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE, FILETIME, GetLastError, HWND, LPARAM,
        NTSTATUS, RECT, SetLastError, WIN32_ERROR, WPARAM,
    };
    use windows::Win32::Graphics::Dwm::{
        DWM_CLOAKED_SHELL, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion, RGN_ERROR,
    };
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, FindWindowExW, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GetAncestor, GetClassNameW,
        GetPropW, GetWindow, GetWindowLongPtrW, GetWindowPlacement, GetWindowRect,
        GetWindowThreadProcessId, InternalGetWindowText, IsHungAppWindow, IsIconic, IsWindow,
        IsWindowVisible, PostMessageW, SHOW_WINDOW_CMD, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
        SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SW_SHOWMINNOACTIVE, SetForegroundWindow,
        ShowWindowAsync, WINDOWPLACEMENT, WM_CLOSE, WS_EX_APPWINDOW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    use windows::core::{BOOL, PCWSTR, s, w};

    use super::{
        HUNG_AFTER_MS, PickedWindow, ProcessWindow, TaskbarWindow, WindowAction, WindowScan,
        WindowState, decode_title,
    };
    use crate::actions::{self, ActionError};
    use crate::identity::{BirthTime, NtBirthTicks, ProcessBirthMs};
    use crate::util::{OwnedHandle, filetime_ticks};

    fn eq_ascii(wide: &[u16], ascii: &[u8]) -> bool {
        wide.len() == ascii.len() && wide.iter().zip(ascii).all(|(&w, &b)| w == u16::from(b))
    }

    /// Shell surfaces that are visible top-level windows but not apps.
    fn is_shell_class(class: &[u16]) -> bool {
        eq_ascii(class, b"Progman")
            || eq_ascii(class, b"WorkerW")
            || eq_ascii(class, b"Shell_TrayWnd")
            || eq_ascii(class, b"Shell_SecondaryTrayWnd")
    }

    fn is_application_frame(class: &[u16]) -> bool {
        eq_ascii(class, b"ApplicationFrameWindow")
    }

    fn is_core_window(class: &[u16]) -> bool {
        eq_ascii(class, b"Windows.UI.Core.CoreWindow")
    }

    fn is_pseudo_console(class: &[u16]) -> bool {
        eq_ascii(class, b"PseudoConsoleWindow")
    }

    /// Hidden top-level windows every GUI thread may own for input methods.
    fn is_input_method(class: &[u16]) -> bool {
        eq_ascii(class, b"IME")
            || eq_ascii(class, b"Default IME")
            || eq_ascii(class, b"MSCTFIME UI")
    }

    /// Window classes a hidden top-level window must not have to detach its
    /// process: shell surfaces, console placeholders, packaged-app frames, hung
    /// window ghosts, core windows, and input-method helpers.
    pub(super) fn is_excluded_hidden_detaching_class(class: &[u16]) -> bool {
        is_shell_class(class)
            || is_pseudo_console(class)
            || is_application_frame(class)
            || is_ghost(class)
            || is_core_window(class)
            || is_input_method(class)
    }

    /// Single-pass enumeration returning taskbar windows (Z-order, front to
    /// back) together with PIDs owning a visible or hidden app window (for
    /// detaching standalone tray/auxiliary GUI apps from their launchers without
    /// promoting them into "Apps").
    pub fn scan() -> WindowScan {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let mut listing = Listing {
            hung_since: now - HUNG_AFTER_MS,
            found: Vec::new(),
            detaching_pids: HashSet::new(),
            console_hosts: HashMap::new(),
        };
        unsafe {
            let _ = EnumWindows(Some(visit), LPARAM(&raw mut listing as isize));
        }
        // A ghost and the window behind it, should both show: the front one.
        let mut listed = HashSet::new();
        listing.found.retain(|window| listed.insert(window.handle));
        WindowScan {
            taskbar: listing.found,
            detaching_pids: listing.detaching_pids,
            console_hosts: listing.console_hosts,
        }
    }

    /// Windows shown on the taskbar in Z-order (front to back), each paired
    /// with the process it belongs to (`app_window_owner`) and its caption.
    ///
    /// For a packaged app the handle is its `ApplicationFrameWindow` (whose
    /// caption is the app's title and which `control` accepts), while `pid` is
    /// the app process behind the inner core window.
    ///
    /// Each window says whether it stopped responding (`hung_since`), by
    /// `IsHungAppWindow`, which reads the state Windows keeps and sends the
    /// window nothing. Once a window has hung for a while, Windows may show
    /// a ghost window of its own in its place; the ghost is listed as the
    /// window it stands for (once, should both show), so the app keeps its
    /// window and the ghost's process gains none.
    pub fn windows() -> Vec<TaskbarWindow> {
        scan().taskbar
    }

    /// What `scan` gathers while it enumerates.
    struct Listing {
        /// When a window found hung now stopped responding, at the latest.
        hung_since: i64,
        found: Vec<TaskbarWindow>,
        detaching_pids: HashSet<u32>,
        console_hosts: HashMap<u32, u32>,
    }

    /// `pid`'s front-most taskbar window and its placement, or `None` when the
    /// process has no controllable taskbar window (background processes, services,
    /// or processes whose window has closed).
    pub fn window(pid: u32) -> Option<ProcessWindow> {
        if pid == 0 || pid == 4 {
            return None;
        }
        let hwnd = find_window(pid)?;
        Some(ProcessWindow {
            handle: hwnd.0 as isize,
            state: placement_state(hwnd)?,
        })
    }

    /// Placement state of `pid`'s front-most taskbar window (see `window`).
    pub fn state(pid: u32) -> Option<WindowState> {
        window(pid).map(|found| found.state)
    }

    /// Placement state of the window `handle` (`TaskbarWindow::handle`),
    /// or `None` once it has closed.
    pub fn window_state(handle: isize) -> Option<WindowState> {
        let hwnd = HWND(handle as _);
        if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            return None;
        }
        placement_state(hwnd)
    }

    /// Performs `action` on a taskbar window of the process instance identified
    /// by `pid` + `create_time`: the window `window` names (the one a menu
    /// showed), or without one the process's front-most taskbar window.
    /// Verifying the instance first prevents acting on a reused PID.
    pub fn control(
        pid: u32,
        create_time: ProcessBirthMs,
        window: Option<isize>,
        action: WindowAction,
    ) -> Result<(), ActionError> {
        if pid == 0 || pid == 4 {
            return Err(ActionError::Refused);
        }
        let BirthTime::Verified(birth) = create_time.birth() else {
            return Err(ActionError::NotFound);
        };
        // Keep the verified handle open across window lookup so the PID cannot be
        // recycled in between. A process this account may not open is checked
        // against a snapshot taken after the lookup instead (`instance_confirmed`);
        // UIPI then decides whether its window takes the operation.
        let verified = match actions::open_verified(pid, birth, PROCESS_ACCESS_RIGHTS(0)) {
            Ok(handle) => Some(handle),
            Err(ActionError::AccessDenied) => None,
            Err(error) => return Err(error),
        };
        let hwnd = target_window(
            pid,
            window.map(|raw| HWND(raw as _)),
            // Taskbar windows are top-level ones, the only kind `EnumWindows`
            // lists: one the app has since put inside another window is no
            // longer the window the menu showed.
            |named| unsafe {
                IsWindow(Some(named)).as_bool() && GetAncestor(named, GA_ROOT) == named
            },
            app_window_owner,
            || find_window(pid),
        )?;
        instance_confirmed(verified.is_some(), || {
            crate::process::suspension(pid, birth).map(|found| found.is_some())
        })?;
        drop(verified);

        match action {
            WindowAction::BringToFront => {
                if placement_state(hwnd) == Some(WindowState::Minimized) {
                    show_async(hwnd, SW_RESTORE)?;
                }
                let accepted = unsafe { SetForegroundWindow(hwnd) }.as_bool();
                foreground_outcome(accepted, || unsafe { IsWindow(Some(hwnd)) }.as_bool())
            }
            WindowAction::Restore => show_async(hwnd, SW_RESTORE),
            WindowAction::Minimize => show_async(hwnd, SW_MINIMIZE),
            WindowAction::Maximize => show_async(hwnd, SW_MAXIMIZE),
            WindowAction::Close => post_close(hwnd),
        }
    }

    /// The window an action goes to. A window the caller names (the one a
    /// menu showed when it opened) is used only while it still exists as a
    /// top-level window and is still a taskbar window of `pid` by the rule that
    /// found it, a packaged app's frame counting as the app's. Otherwise the
    /// action fails rather than going to another of the process's windows,
    /// which nobody chose. Without a named window, the process's front-most
    /// taskbar window is used.
    pub(super) fn target_window<W: Copy>(
        pid: u32,
        named: Option<W>,
        exists: impl FnOnce(W) -> bool,
        owner: impl FnOnce(W) -> Option<u32>,
        front: impl FnOnce() -> Option<W>,
    ) -> Result<W, ActionError> {
        let Some(window) = named else {
            return front().ok_or(ActionError::NotFound);
        };
        if exists(window) && owner(window) == Some(pid) {
            Ok(window)
        } else {
            Err(ActionError::NotFound)
        }
    }

    /// Whether the window found for a PID belongs to the instance the action
    /// names. An open, verified handle proves it: the PID cannot be reused
    /// while the handle is held. A process this account cannot open (another
    /// account's, a protected one) needs a snapshot taken after the lookup
    /// (`listed`): an instance born before the lookup and still running after
    /// it owned the PID throughout. Without that proof nothing is sent, since
    /// the window may belong to whichever process has the PID now.
    pub(super) fn instance_confirmed(
        opened: bool,
        listed: impl FnOnce() -> Result<bool, NTSTATUS>,
    ) -> Result<(), ActionError> {
        if opened {
            return Ok(());
        }
        match listed() {
            Ok(true) => Ok(()),
            Ok(false) => Err(ActionError::NotFound),
            Err(_) => Err(ActionError::AccessDenied),
        }
    }

    /// What came of asking Windows to bring a window to the front. While
    /// another application holds the foreground (the user moved to it before
    /// the action ran), Windows refuses and gives no error code; a window that
    /// closed since it was found is reported as gone.
    pub(super) fn foreground_outcome(
        accepted: bool,
        exists: impl FnOnce() -> bool,
    ) -> Result<(), ActionError> {
        if accepted {
            Ok(())
        } else if exists() {
            Err(ActionError::WindowRejected)
        } else {
            Err(ActionError::NotFound)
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
        // SAFETY: `windows` passes its listing and outlives the enumeration.
        let listing = unsafe { &mut *(lparam.0 as *mut Listing) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            if let Some(pid) = detaching_hidden_window_owner(hwnd) {
                listing.detaching_pids.insert(pid);
            }
            return true.into();
        }
        let mut class_buf = [0u16; 64];
        let class = class_name_wide(hwnd, &mut class_buf);
        let listed = if is_ghost(class) {
            hung_window_from_ghost(hwnd)
                .and_then(|hung| ghosted_owner(hung).map(|pid| (pid, hung, true)))
        } else {
            visible_app_window(hwnd, class).map(|(pid, answering)| {
                (pid, hwnd, unsafe { IsHungAppWindow(answering) }.as_bool())
            })
        };
        if let Some((pid, window, hung)) = listed {
            listing.found.push(TaskbarWindow {
                pid,
                handle: window.0 as isize,
                // Read without messages: a hung window would not answer.
                title: window_title(window),
                hung_since: hung.then_some(listing.hung_since),
            });
        } else if is_pseudo_console(class) {
            if let Some((pid, host_pid)) = pseudo_console_host(hwnd) {
                listing.console_hosts.entry(pid).or_insert(host_pid);
            }
        } else if let Some(pid) = detaching_visible_window_owner(hwnd, class) {
            listing.detaching_pids.insert(pid);
        }
        true.into()
    }

    /// The window Windows draws in place of one that stopped responding
    /// long enough.
    fn is_ghost(class: &[u16]) -> bool {
        eq_ascii(class, b"Ghost")
    }

    /// The process of a hung window a ghost stands in for, when the window
    /// is one the taskbar shows. The window may be hidden while the ghost
    /// shows, so only its styles are checked; a packaged app's frame is not
    /// hosted by the app and does not hang with it.
    fn ghosted_owner(hung: HWND) -> Option<u32> {
        if !taskbar_styled(hung) {
            return None;
        }
        let mut class_buf = [0u16; 64];
        if is_shell_class(class_name_wide(hung, &mut class_buf)) {
            return None;
        }
        let pid = process_id(hung);
        (pid != 0).then_some(pid)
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
        } else if error == ERROR_INVALID_WINDOW_HANDLE || !unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            ActionError::NotFound
        } else if error.0 == 0 {
            ActionError::WindowRejected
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

    fn class_name_wide(hwnd: HWND, buf: &mut [u16; 64]) -> &[u16] {
        let len = (unsafe { GetClassNameW(hwnd, buf) } as usize).min(buf.len());
        &buf[..len]
    }

    /// Reads the window caption without sending window messages.
    ///
    /// Uses `InternalGetWindowText` rather than `GetWindowTextW` or
    /// `GetWindowTextLengthW`: for windows of Argus's own process they send
    /// `WM_GETTEXT` from the sampling thread to the UI thread (deadlock risk),
    /// and for some windows they send messages that wait on hung processes.
    /// Captions longer than 512 UTF-16 code units are truncated.
    fn window_title(hwnd: HWND) -> Arc<str> {
        let mut buf = [0u16; 512];
        let len = unsafe { InternalGetWindowText(hwnd, &mut buf) };
        if len <= 0 {
            return Arc::from("");
        }
        decode_title(&buf[..(len as usize).min(buf.len())])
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
        app_window(hwnd).map(|(pid, _)| pid)
    }

    /// Same rule as Task Manager (`ShouldIncludeDesktopWindow` /
    /// `IsWindowUserInteractive`): not a tool or no-activate window and not
    /// owned by a visible window, unless the window asks for a taskbar button;
    /// and with an area.
    fn taskbar_styled(hwnd: HWND) -> bool {
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let owned_by_visible = GetWindow(hwnd, GW_OWNER)
                .is_ok_and(|owner| !owner.is_invalid() && IsWindowVisible(owner).as_bool());
            if ex & WS_EX_APPWINDOW.0 == 0
                && (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 || owned_by_visible)
            {
                return false;
            }
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect).is_ok()
                && rect.right > rect.left
                && rect.bottom > rect.top
        }
    }

    /// The process a taskbar window belongs to, and the window whose thread
    /// answers for it: the window itself, or for a packaged app's frame the
    /// app's core window inside it. None for every other window.
    pub(crate) fn app_window(hwnd: HWND) -> Option<(u32, HWND)> {
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return None;
        }
        let mut class_buf = [0u16; 64];
        visible_app_window(hwnd, class_name_wide(hwnd, &mut class_buf))
    }

    /// Resolves the app process and core window hosted by an
    /// `ApplicationFrameWindow`: first by direct child lookup, then via the
    /// shell's `0xA91B` window property (matching Task Manager's
    /// `QueryFrameWindowProperties`).
    fn frame_core_window(frame: HWND) -> Option<(u32, HWND)> {
        let frame_pid = process_id(frame);
        let core =
            unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }
                .ok()
                .or_else(|| unsafe {
                    let raw = GetPropW(frame, PCWSTR(0xA91B as *const u16));
                    let hwnd = HWND(raw.0);
                    (!hwnd.is_invalid() && !hwnd.0.is_null() && IsWindow(Some(hwnd)).as_bool())
                        .then_some(hwnd)
                })?;
        let pid = process_id(core);
        (pid != 0 && pid != frame_pid).then_some((pid, core))
    }

    /// Queries `user32.dll!GetWindowCompositionAttribute` with
    /// `WCA_VISIBLE_FOR_SWITCHING (21)` (matching Task Manager's
    /// `DetermineProcessSubgroupForImmersiveApps`): `Some(true)` for frames
    /// still shown in Alt-Tab / Task View / taskbar switching (such as a
    /// minimized suspended UWP app or one on another virtual desktop), and
    /// `Some(false)` for prelaunched or closed suspended UWP frames cached in
    /// memory.
    fn visible_for_switching(hwnd: HWND) -> Option<bool> {
        #[repr(C)]
        struct WindowCompositionAttribData {
            attrib: u32,
            data: *mut core::ffi::c_void,
            size: usize,
        }
        type GetWindowCompositionAttributeFn =
            unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;
        const WCA_VISIBLE_FOR_SWITCHING: u32 = 21;

        static FN: OnceLock<Option<GetWindowCompositionAttributeFn>> = OnceLock::new();
        let query = *FN.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc = GetProcAddress(user32, s!("GetWindowCompositionAttribute"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                GetWindowCompositionAttributeFn,
            >(proc))
        });
        let mut visible: i32 = 0;
        let mut data = WindowCompositionAttribData {
            attrib: WCA_VISIBLE_FOR_SWITCHING,
            data: (&raw mut visible).cast(),
            size: size_of::<i32>(),
        };
        let ok = unsafe { query?(hwnd, &raw mut data) };
        ok.as_bool().then_some(visible != 0)
    }

    /// Resolves `(console_pid, host_pid)` for a visible `PseudoConsoleWindow`
    /// whose `GW_OWNER` belongs to another process (such as Windows Terminal
    /// hosting a CLI process launched via Windows 11 Default Terminal).
    fn pseudo_console_host(hwnd: HWND) -> Option<(u32, u32)> {
        let pid = process_id(hwnd);
        if pid == 0 {
            return None;
        }
        let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.ok()?;
        if owner.is_invalid() {
            return None;
        }
        let mut owner_class = [0u16; 64];
        let host_pid = if is_application_frame(class_name_wide(owner, &mut owner_class)) {
            frame_core_window(owner)
                .map(|(core_pid, _)| core_pid)
                .unwrap_or_else(|| process_id(owner))
        } else {
            process_id(owner)
        };
        (host_pid != 0 && host_pid != pid).then_some((pid, host_pid))
    }

    /// A hidden top-level window that would count as an app window if shown:
    /// not an excluded class, non-zero area, not a tool or no-activate window,
    /// not owned by a visible window, and not cloaked. Hidden helper windows
    /// with those styles, zero area, or an excluded class therefore do not
    /// split their host app.
    ///
    /// Runs inside the existing `EnumWindows` pass. The class check comes
    /// first, so hidden helper classes cost only a class-name read; remaining
    /// candidates then check style, owner, rectangle and DWM state. No extra
    /// pass or thread is added.
    fn detaching_hidden_window_owner(hwnd: HWND) -> Option<u32> {
        let mut class_buf = [0u16; 64];
        let class = class_name_wide(hwnd, &mut class_buf);
        if is_excluded_hidden_detaching_class(class) || !taskbar_styled(hwnd) || cloaked(hwnd) != 0
        {
            return None;
        }
        let pid = process_id(hwnd);
        (pid != 0).then_some(pid)
    }

    /// A visible, uncloaked, non-zero-area top-level window that is not a
    /// taskbar window, shell surface, `PseudoConsoleWindow` (ConPTY 0×0
    /// placeholder), or popup owned by another process's visible window.
    fn detaching_visible_window_owner(hwnd: HWND, class: &[u16]) -> Option<u32> {
        if is_shell_class(class)
            || is_pseudo_console(class)
            || is_application_frame(class)
            || is_ghost(class)
        {
            return None;
        }
        if cloaked(hwnd) != 0 {
            return None;
        }
        let pid = process_id(hwnd);
        if pid == 0 {
            return None;
        }
        unsafe {
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err()
                || rect.right <= rect.left
                || rect.bottom <= rect.top
            {
                return None;
            }
            if let Ok(owner) = GetWindow(hwnd, GW_OWNER)
                && !owner.is_invalid()
                && IsWindowVisible(owner).as_bool()
                && process_id(owner) != pid
            {
                return None;
            }
        }
        Some(pid)
    }

    /// `app_window` for a visible window of `class`.
    fn visible_app_window(hwnd: HWND, class: &[u16]) -> Option<(u32, HWND)> {
        if !taskbar_styled(hwnd) || is_shell_class(class) {
            return None;
        }
        let cloak = cloaked(hwnd);
        if is_application_frame(class) {
            // A packaged app's frame belongs to ApplicationFrameHost; the app is
            // the process behind the core window inside it. Shell-cloaked frames
            // still count when visible for switching (minimized suspended UWP
            // apps or UWP apps on another virtual desktop), whereas prelaunched
            // or closed cached UWP frames report `visible_for_switching == false`.
            if cloak != 0
                && !(cloak == DWM_CLOAKED_SHELL && visible_for_switching(hwnd) == Some(true))
            {
                return None;
            }
            return frame_core_window(hwnd);
        }
        // DWM hides shell surfaces and background windows by cloaking them; the
        // shell also cloaks windows on other virtual desktops, which still count.
        // A packaged app's core window shows inside a frame, so one at the top
        // level that the shell cloaks is not on screen (a suspended Settings, the
        // input experience host).
        if cloak != 0 && (cloak != DWM_CLOAKED_SHELL || is_core_window(class)) {
            return None;
        }
        let pid = process_id(hwnd);
        (pid != 0).then_some((pid, hwnd))
    }

    struct PointSearch {
        x: i32,
        y: i32,
        exclude_pid: Option<u32>,
        found: Option<PickedWindow>,
    }

    /// Finds the front-most visible, non-cloaked, non-click-through window at
    /// screen coordinates `(x, y)` and resolves its owning process instance.
    ///
    /// If the front-most solid window at `(x, y)` belongs to `exclude_pid`, returns
    /// `None` rather than piercing through it to windows behind it (matching System
    /// Informer's window targeting).
    pub fn pick_at(x: i32, y: i32, exclude_pid: Option<u32>) -> Option<PickedWindow> {
        let mut search = PointSearch {
            x,
            y,
            exclude_pid,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(Some(visit_point), LPARAM(&raw mut search as isize));
        }
        search.found
    }

    unsafe extern "system" fn visit_point(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `pick_at` passes `search` on the stack and outlives the enumeration.
        let search = unsafe { &mut *(lparam.0 as *mut PointSearch) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return true.into();
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if ex & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
                == (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
            {
                return true.into();
            }
        }
        if cloaked(hwnd) != 0 {
            return true.into();
        }
        let Some(rect) = visible_bounds(hwnd) else {
            return true.into();
        };
        if search.x < rect.left
            || search.x >= rect.right
            || search.y < rect.top
            || search.y >= rect.bottom
            || !point_in_window_region(hwnd, search.x, search.y)
        {
            return true.into();
        }
        if search.exclude_pid == Some(process_id(hwnd)) {
            return false.into();
        }
        if let Some(pid) = resolve_picked_owner(hwnd)
            && search.exclude_pid != Some(pid)
        {
            search.found = Some(PickedWindow {
                pid,
                create_time: process_create_time(pid),
                bounds: [rect.left, rect.top, rect.right, rect.bottom],
            });
        }
        false.into()
    }

    fn visible_bounds(hwnd: HWND) -> Option<RECT> {
        let mut extended = RECT::default();
        let dwm_ok = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut extended).cast(),
                size_of::<RECT>() as u32,
            )
        }
        .is_ok()
            && extended.right > extended.left
            && extended.bottom > extended.top;
        if dwm_ok {
            return Some(extended);
        }
        let mut rect = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
        (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
    }

    fn point_in_window_region(hwnd: HWND, x: i32, y: i32) -> bool {
        let rgn = unsafe { CreateRectRgn(0, 0, 0, 0) };
        if rgn.is_invalid() {
            return true;
        }
        let kind = unsafe { GetWindowRgn(hwnd, rgn) };
        let inside = if kind == RGN_ERROR {
            true
        } else {
            let mut win_rect = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err()
                || unsafe { PtInRegion(rgn, x - win_rect.left, y - win_rect.top) }.as_bool()
        };
        let _ = unsafe { DeleteObject(rgn.into()) };
        inside
    }

    fn hung_window_from_ghost(hwnd: HWND) -> Option<HWND> {
        type HungWindowFromGhostWindowFn = unsafe extern "system" fn(HWND) -> HWND;
        static FN: OnceLock<Option<HungWindowFromGhostWindowFn>> = OnceLock::new();
        let resolve = *FN.get_or_init(|| unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            let proc = GetProcAddress(user32, s!("HungWindowFromGhostWindow"))?;
            Some(std::mem::transmute::<
                unsafe extern "system" fn() -> isize,
                HungWindowFromGhostWindowFn,
            >(proc))
        });
        let real = unsafe { resolve?(hwnd) };
        (!real.is_invalid() && !real.0.is_null() && unsafe { IsWindow(Some(real)) }.as_bool())
            .then_some(real)
    }

    fn resolve_picked_owner(hwnd: HWND) -> Option<u32> {
        let target = hung_window_from_ghost(hwnd).unwrap_or(hwnd);
        let mut class_buf = [0u16; 64];
        if is_application_frame(class_name_wide(target, &mut class_buf))
            && let Some((core_pid, _)) = frame_core_window(target)
        {
            return Some(core_pid);
        }
        let pid = process_id(target);
        (pid != 0).then_some(pid)
    }

    fn process_create_time(pid: u32) -> Option<ProcessBirthMs> {
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let handle = OwnedHandle(raw);
        let (mut created, mut exited, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
            .ok()?;
        Some(NtBirthTicks(filetime_ticks(created)).to_birth_ms())
    }
}

#[cfg(windows)]
pub use native::*;

#[cfg(test)]
mod title_tests {
    use super::decode_title;

    #[test]
    fn decode_title_trims_whitespace_and_handles_invalid_utf16() {
        let normal: Vec<u16> = "  \tTask Scheduler\r\n ".encode_utf16().collect();
        assert_eq!(&*decode_title(&normal), "Task Scheduler");

        let empty: Vec<u16> = "   \t  ".encode_utf16().collect();
        assert_eq!(&*decode_title(&empty), "");
        assert_eq!(&*decode_title(&[]), "");

        // Unpaired high surrogate is replaced lossily rather than panicking.
        let lossy = [b' ' as u16, b'A' as u16, 0xD800, b'B' as u16, b' ' as u16];
        assert_eq!(&*decode_title(&lossy), "A\u{FFFD}B");
    }
}

#[cfg(test)]
mod hung_tests {
    use super::{HungWindows, TaskbarWindow};

    fn window(pid: u32, handle: isize, hung_since: Option<i64>) -> TaskbarWindow {
        TaskbarWindow {
            pid,
            handle,
            title: "".into(),
            hung_since,
        }
    }

    #[test]
    fn a_window_that_stays_hung_keeps_when_it_stopped_and_one_that_recovers_starts_over() {
        let mut hung = HungWindows::default();
        let mut first = vec![window(7, 70, Some(1_000)), window(8, 80, None)];
        hung.carry(&mut first);
        assert_eq!(first[0].hung_since, Some(1_000));
        assert_eq!(first[1].hung_since, None);

        // Still hung a sample later: the start stays where it was first seen.
        let mut second = vec![window(7, 70, Some(3_000)), window(8, 80, Some(3_000))];
        hung.carry(&mut second);
        assert_eq!(second[0].hung_since, Some(1_000));
        assert_eq!(second[1].hung_since, Some(3_000));

        // Answering again forgets the hang; a new one starts afresh.
        let mut third = vec![window(7, 70, None), window(8, 80, Some(5_000))];
        hung.carry(&mut third);
        let mut fourth = vec![window(7, 70, Some(9_000)), window(8, 80, Some(7_000))];
        hung.carry(&mut fourth);
        assert_eq!(fourth[0].hung_since, Some(9_000));
        assert_eq!(fourth[1].hung_since, Some(3_000));
    }

    #[test]
    fn a_handle_another_process_reuses_is_a_new_window() {
        let mut hung = HungWindows::default();
        hung.carry(&mut [window(7, 70, Some(1_000))]);
        let mut reused = [window(9, 70, Some(4_000))];
        hung.carry(&mut reused);
        assert_eq!(reused[0].hung_since, Some(4_000));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{
        PickedWindow, ProcessWindow, TaskbarWindow, WindowAction, WindowState, control, pick_at,
        state, window, window_state, windows as taskbar_windows,
    };
    use crate::actions::ActionError;
    use crate::identity::{NtBirthTicks, ProcessBirthMs};
    use crate::util::filetime_ticks;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, CreateDesktopW, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS,
        DESKTOP_WRITEOBJECTS, HDESK, SetThreadDesktop,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThreadId, GetProcessTimes,
    };
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
        GetMessageW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_TOPMOST, IsWindow, MSG, PM_REMOVE,
        PeekMessageW, PostThreadMessageW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, TranslateMessage, WINDOW_EX_STYLE,
        WINDOW_STYLE, WM_QUIT, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_POPUP,
        WS_VISIBLE,
    };
    use windows::core::{PCWSTR, w};

    /// Creates a desktop for one test, so windows that a failed test leaves open cannot turn up
    /// in the window lookups of the tests after it. Each desktop gets a new name: one still in
    /// use when closed lives on, and creating a desktop under its name would open it again.
    fn create_isolated_desktop() -> HDESK {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name: Vec<u16> = format!(
            "ArgusAppWindows-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )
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
        }
        .expect("create isolated desktop")
    }

    /// Binds the calling thread to the test desktop and makes it per-monitor DPI aware, like
    /// every thread of the app (its manifest declares PerMonitorV2). The test executable has no
    /// manifest; left DPI unaware, its windows would be scaled by the system and placed in
    /// logical units, while `pick_at` reports DWM bounds in physical pixels, so the expected
    /// bounds would only match at 100 % scaling.
    fn enter_isolated_desktop(desktop: usize) {
        unsafe {
            SetThreadDesktop(HDESK(desktop as _)).expect("bind thread to isolated desktop");
            assert!(
                !SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                    .0
                    .is_null(),
                "make thread per-monitor DPI aware"
            );
        }
    }

    fn on_isolated_desktop(body: impl FnOnce(usize) + Send + 'static) {
        static SERIAL: Mutex<()> = Mutex::new(());
        let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let desktop = create_isolated_desktop();
        let raw = desktop.0 as usize;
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
            enter_isolated_desktop(raw);
            body(raw);
        })
        .join();
        let _ = done_tx.send(());
        monitor.join().unwrap();
        // Fails while the window threads of a failed test still use the desktop; it then stays
        // until the test process exits, out of the other tests' way.
        let _ = unsafe { CloseDesktop(desktop) };
        result.unwrap();
    }

    fn own_create_time() -> ProcessBirthMs {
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
        NtBirthTicks(filetime_ticks(created)).to_birth_ms()
    }

    unsafe extern "system" fn test_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Registers the class of the test windows. Every test that creates one calls this, directly
    /// or through `spawn_window_thread`: the tests run in any order, or alone.
    fn register_test_class() {
        static CLASS: OnceLock<()> = OnceLock::new();
        CLASS.get_or_init(|| unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_wndproc),
                hInstance: GetModuleHandleW(None).unwrap().into(),
                lpszClassName: w!("ArgusTestAppWindow"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0, "register the test window class");
        });
    }

    fn spawn_window_thread(
        desktop: usize,
        ex_style: WINDOW_EX_STYLE,
        style: WINDOW_STYLE,
    ) -> (isize, u32, std::thread::JoinHandle<()>) {
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || unsafe {
            enter_isolated_desktop(desktop);
            register_test_class();
            let hinstance = GetModuleHandleW(None).unwrap();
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
            // A program started hidden, as a script starts the tests, has
            // that applied to the first window it creates.
            if style.contains(WS_VISIBLE) {
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
                .expect("show test window");
            }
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
    fn a_window_windows_will_not_bring_to_the_front_is_reported() {
        use super::native::foreground_outcome;
        // The foreground lock: the user moved to another application before
        // the action ran, and Windows kept it in front.
        assert!(matches!(
            foreground_outcome(false, || true),
            Err(ActionError::WindowRejected)
        ));
        assert!(matches!(
            foreground_outcome(false, || false),
            Err(ActionError::NotFound)
        ));
        assert!(foreground_outcome(true, || panic!("an accepted request is not checked")).is_ok());
    }

    #[test]
    fn an_instance_that_cannot_be_opened_is_acted_on_only_once_a_snapshot_lists_it() {
        use super::native::instance_confirmed;
        use windows::Win32::Foundation::{NTSTATUS, STATUS_INSUFFICIENT_RESOURCES};
        let no_snapshot =
            || -> Result<bool, NTSTATUS> { panic!("an open handle needs no snapshot") };
        assert!(instance_confirmed(true, no_snapshot).is_ok());
        assert!(instance_confirmed(false, || Ok(true)).is_ok());
        // Not listed after the window lookup: the instance has exited, and the
        // window found may be its PID's next owner's.
        assert!(matches!(
            instance_confirmed(false, || Ok(false)),
            Err(ActionError::NotFound)
        ));
        // Nothing proves whose window it is.
        assert!(matches!(
            instance_confirmed(false, || Err(STATUS_INSUFFICIENT_RESOURCES)),
            Err(ActionError::AccessDenied)
        ));
    }

    #[test]
    fn background_and_tool_windows_report_no_controllable_window() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            assert_eq!(state(0), None);
            assert_eq!(state(4), None);
            assert!(matches!(
                control(0, ProcessBirthMs::KERNEL_BOOT, None, WindowAction::Minimize),
                Err(ActionError::Refused)
            ));
            assert_eq!(state(me), None);
            assert!(matches!(
                control(me, own_create_time(), None, WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));

            // Invisible window: stays a background process, and naming it
            // does not make it a window the menu acts on.
            let (hidden, tid, join) =
                spawn_window_thread(desktop, WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW);
            assert_eq!(state(me), None);
            assert!(!taskbar_windows().iter().any(|w| w.pid == me));
            assert!(matches!(
                control(me, own_create_time(), Some(hidden), WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));
            stop_window_thread(tid, join);

            // Visible tool window: excluded from taskbar windows and the menu.
            let (tool, tid, join) =
                spawn_window_thread(desktop, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
            assert_eq!(state(me), None);
            assert!(!taskbar_windows().iter().any(|w| w.pid == me));
            assert!(matches!(
                control(me, own_create_time(), Some(tool), WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));
            stop_window_thread(tid, join);

            // Visible non-activating overlay (e.g. HUD/widget): excluded unless
            // it explicitly opts in with WS_EX_APPWINDOW.
            let (no_activate, tid, join) =
                spawn_window_thread(desktop, WS_EX_NOACTIVATE, WS_POPUP | WS_VISIBLE);
            assert_eq!(state(me), None);
            assert!(!taskbar_windows().iter().any(|w| w.handle == no_activate));
            stop_window_thread(tid, join);

            let (opted_in, tid, join) = spawn_window_thread(
                desktop,
                WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
                WS_POPUP | WS_VISIBLE,
            );
            assert!(taskbar_windows().iter().any(|w| w.handle == opted_in));
            stop_window_thread(tid, join);
        });
    }

    #[test]
    fn owned_windows_count_when_their_owner_is_hidden_and_skip_when_owner_is_visible() {
        on_isolated_desktop(|desktop| {
            let spawn_owned_pair = |owner_visible: bool, child_ex: WINDOW_EX_STYLE| {
                let (ready_tx, ready_rx) = mpsc::channel();
                let join = std::thread::spawn(move || unsafe {
                    enter_isolated_desktop(desktop);
                    static CLASS: OnceLock<()> = OnceLock::new();
                    let hinstance = GetModuleHandleW(None).unwrap();
                    CLASS.get_or_init(|| {
                        let wc = WNDCLASSW {
                            lpfnWndProc: Some(test_wndproc),
                            hInstance: hinstance.into(),
                            lpszClassName: w!("ArgusTestOwnedPair"),
                            ..Default::default()
                        };
                        let _ = RegisterClassW(&wc);
                    });
                    let owner_style = if owner_visible {
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE
                    } else {
                        WS_OVERLAPPEDWINDOW
                    };
                    let owner = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        w!("ArgusTestOwnedPair"),
                        w!("Owner"),
                        owner_style,
                        40,
                        40,
                        320,
                        240,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create owner window");
                    let child = CreateWindowExW(
                        child_ex,
                        w!("ArgusTestOwnedPair"),
                        w!("Owned"),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        100,
                        100,
                        320,
                        240,
                        Some(owner),
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create owned window");
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let tid = GetCurrentThreadId();
                    ready_tx
                        .send((owner.0 as isize, child.0 as isize, tid))
                        .unwrap();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if IsWindow(Some(child)).as_bool() {
                        let _ = DestroyWindow(child);
                    }
                    if IsWindow(Some(owner)).as_bool() {
                        let _ = DestroyWindow(owner);
                    }
                });
                let (owner, child, tid) = ready_rx.recv().unwrap();
                (owner, child, tid, join)
            };

            // Hidden dummy owner (common in Delphi/Qt/MFC/older Win32 apps):
            // the visible owned main window still counts as a taskbar app window.
            let (hidden_owner, main_win, tid, join) =
                spawn_owned_pair(false, WINDOW_EX_STYLE::default());
            let listed = taskbar_windows();
            assert!(!listed.iter().any(|w| w.handle == hidden_owner));
            assert!(listed.iter().any(|w| w.handle == main_win));
            stop_window_thread(tid, join);

            // Visible owner (e.g. a modal/floating dialog): only the owner counts
            // unless the owned window explicitly sets WS_EX_APPWINDOW.
            let (vis_owner, dialog, tid, join) = spawn_owned_pair(true, WINDOW_EX_STYLE::default());
            let listed = taskbar_windows();
            assert!(listed.iter().any(|w| w.handle == vis_owner));
            assert!(!listed.iter().any(|w| w.handle == dialog));
            stop_window_thread(tid, join);

            let (vis_owner, app_child, tid, join) = spawn_owned_pair(true, WS_EX_APPWINDOW);
            let listed = taskbar_windows();
            assert!(listed.iter().any(|w| w.handle == vis_owner));
            assert!(listed.iter().any(|w| w.handle == app_child));
            stop_window_thread(tid, join);
        });
    }

    #[test]
    fn a_window_the_menu_showed_is_acted_on_only_while_it_is_still_the_processs() {
        use super::native::target_window;
        // The menu showed window 1 of process 7, which has closed since: the
        // action fails, and window 2, now the process's front-most, is not
        // taken in its place.
        assert!(matches!(
            target_window(7, Some(1), |_| false, |_| Some(7), || Some(2)),
            Err(ActionError::NotFound)
        ));
        // Still a window, but no longer a taskbar window of the process: it
        // was hidden, or its handle now names another process's window.
        for owner in [None, Some(8)] {
            assert!(matches!(
                target_window(7, Some(1), |_| true, |_| owner, || Some(2)),
                Err(ActionError::NotFound)
            ));
        }
        // Still the process's: the action goes to it, with no new lookup.
        let no_lookup = || -> Option<u32> { panic!("a named window is not looked up again") };
        assert_eq!(
            target_window(7, Some(1), |_| true, |_| Some(7), no_lookup).ok(),
            Some(1)
        );
        // No window named (a test control): the process's front-most one.
        assert_eq!(
            target_window(7, None, |_| panic!(), |_| panic!(), || Some(2)).ok(),
            Some(2)
        );
        assert!(matches!(
            target_window::<u32>(7, None, |_| true, |_| Some(7), || None),
            Err(ActionError::NotFound)
        ));
    }

    #[test]
    fn an_action_for_a_window_that_closed_leaves_the_processs_other_windows_alone() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let created = own_create_time();
            let (first, first_tid, first_join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );
            let (second, second_tid, second_join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );

            // The menu opens on the front-most of the two windows.
            let shown = window(me).expect("a taskbar window");
            assert!([first, second].contains(&shown.handle), "{shown:?}");
            let other = if shown.handle == first { second } else { first };

            // That window closes while the menu is open.
            control(me, created, Some(shown.handle), WindowAction::Close).expect("close");
            assert!(wait_until(|| {
                !unsafe { IsWindow(Some(HWND(shown.handle as _))) }.as_bool()
            }));

            // The item chosen afterwards fails instead of reaching the other
            // window, which keeps its placement.
            assert!(matches!(
                control(me, created, Some(shown.handle), WindowAction::Minimize),
                Err(ActionError::NotFound)
            ));
            assert_eq!(
                window(me),
                Some(ProcessWindow {
                    handle: other,
                    state: WindowState::Normal,
                })
            );

            // Without a named window, the front-most one takes the action.
            control(me, created, None, WindowAction::Minimize).expect("minimize");
            assert!(wait_until(|| state(me) == Some(WindowState::Minimized)));

            stop_window_thread(first_tid, first_join);
            stop_window_thread(second_tid, second_join);
        });
    }

    #[test]
    fn a_window_docked_into_another_since_the_menu_showed_it_is_left_alone() {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, IsIconic, IsWindowVisible, SetParent, SetWindowLongPtrW,
            WS_CHILD,
        };
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let created = own_create_time();
            let (floating, floating_tid, floating_join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );
            let (main, main_tid, main_join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );

            // While the menu is open, the app docks the floating window it
            // showed into its main window, where it stays visible: still this
            // process's, unowned and with no style that hides taskbar windows.
            let docked = HWND(floating as _);
            unsafe {
                let style = GetWindowLongPtrW(docked, GWL_STYLE) as u32;
                SetWindowLongPtrW(
                    docked,
                    GWL_STYLE,
                    ((style & !WS_POPUP.0) | WS_CHILD.0) as isize,
                );
                SetParent(docked, Some(HWND(main as _))).expect("dock the window");
                assert!(IsWindowVisible(docked).as_bool());
            }

            // No longer a taskbar window, it does not take the action.
            let result = control(me, created, Some(floating), WindowAction::Minimize);
            assert!(matches!(result, Err(ActionError::NotFound)), "{result:?}");
            assert!(!unsafe { IsIconic(docked) }.as_bool());
            assert_eq!(
                window(me),
                Some(ProcessWindow {
                    handle: main,
                    state: WindowState::Normal,
                })
            );

            stop_window_thread(floating_tid, floating_join);
            stop_window_thread(main_tid, main_join);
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

            assert!(taskbar_windows().contains(&TaskbarWindow {
                pid: me,
                handle: raw_hwnd,
                title: "Test Window".into(),
                hung_since: None,
            }));
            assert_eq!(state(me), Some(WindowState::Normal));

            // Mismatched creation time (reused PID) is rejected without
            // touching the window, whether or not the window is named.
            for named in [None, Some(raw_hwnd)] {
                assert!(matches!(
                    control(
                        me,
                        ProcessBirthMs::from_raw(created.raw() + 1_000),
                        named,
                        WindowAction::Minimize
                    ),
                    Err(ActionError::NotFound)
                ));
            }
            assert_eq!(state(me), Some(WindowState::Normal));

            // The window named as the menu names it. Maximize -> BringToFront
            // keeps it maximized -> Restore returns to normal.
            let shown = Some(raw_hwnd);
            control(me, created, shown, WindowAction::Maximize).expect("maximize");
            assert!(wait_until(|| state(me) == Some(WindowState::Maximized)));
            // A window row reads the placement of the window it names.
            assert_eq!(window_state(raw_hwnd), Some(WindowState::Maximized));

            // A desktop without input may not take a foreground window; that
            // is reported, and the placement is left alone either way.
            let front = control(me, created, shown, WindowAction::BringToFront);
            assert!(
                matches!(front, Ok(()) | Err(ActionError::WindowRejected)),
                "{front:?}"
            );
            assert_eq!(state(me), Some(WindowState::Maximized));

            control(me, created, shown, WindowAction::Restore).expect("restore from maximized");
            assert!(wait_until(|| state(me) == Some(WindowState::Normal)));

            // Minimize -> BringToFront restores the minimized window back onto the desktop.
            control(me, created, shown, WindowAction::Minimize).expect("minimize");
            assert!(wait_until(|| state(me) == Some(WindowState::Minimized)));

            let front = control(me, created, shown, WindowAction::BringToFront);
            assert!(
                matches!(front, Ok(()) | Err(ActionError::WindowRejected)),
                "{front:?}"
            );
            assert!(wait_until(|| state(me) == Some(WindowState::Normal)));

            // Close posts WM_CLOSE, destroying the window cleanly.
            control(me, created, shown, WindowAction::Close).expect("close window");
            assert!(wait_until(|| {
                !unsafe { IsWindow(Some(HWND(raw_hwnd as _))) }.as_bool()
            }));
            assert_eq!(state(me), None);
            assert_eq!(window_state(raw_hwnd), None);
            for named in [None, shown] {
                assert!(matches!(
                    control(me, created, named, WindowAction::Restore),
                    Err(ActionError::NotFound)
                ));
            }

            stop_window_thread(tid, join);
        });
    }

    fn spawn_positioned_window(
        desktop: usize,
        ex_style: WINDOW_EX_STYLE,
        style: WINDOW_STYLE,
        bounds: [i32; 4],
    ) -> (isize, u32, std::thread::JoinHandle<()>) {
        let (ready_tx, ready_rx) = mpsc::channel();
        let handle = std::thread::spawn(move || unsafe {
            enter_isolated_desktop(desktop);
            static CLASS: OnceLock<()> = OnceLock::new();
            let hinstance = GetModuleHandleW(None).unwrap();
            CLASS.get_or_init(|| {
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(test_wndproc),
                    hInstance: hinstance.into(),
                    lpszClassName: w!("ArgusTestPickerWindow"),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);
            });
            let hwnd = CreateWindowExW(
                ex_style,
                w!("ArgusTestPickerWindow"),
                w!("Picker Target"),
                style,
                bounds[0],
                bounds[1],
                bounds[2] - bounds[0],
                bounds[3] - bounds[1],
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("create positioned test window");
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

    #[test]
    fn pick_at_follows_z_order_regions_and_skips_click_through_overlays() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let created = own_create_time();

            // Empty desktop returns None.
            assert_eq!(pick_at(200, 200, None), None);

            // Invisible window is ignored.
            let (_, hidden_tid, hidden_join) = spawn_positioned_window(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_POPUP,
                [100, 100, 400, 300],
            );
            assert_eq!(pick_at(200, 200, None), None);
            stop_window_thread(hidden_tid, hidden_join);

            // Back window at [100, 100, 500, 400], front window overlapping [150, 150, 350, 300].
            let (back_raw, back_tid, back_join) = spawn_positioned_window(
                desktop,
                WS_EX_NOACTIVATE,
                WS_POPUP | WS_VISIBLE,
                [100, 100, 500, 400],
            );
            let (front_raw, front_tid, front_join) = spawn_positioned_window(
                desktop,
                WS_EX_NOACTIVATE,
                WS_POPUP | WS_VISIBLE,
                [150, 150, 350, 300],
            );
            unsafe {
                let _ = SetWindowPos(
                    HWND(back_raw as _),
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }

            // Overlap hits the front window; uncovered margin hits the back window.
            assert_eq!(
                pick_at(200, 200, None),
                Some(PickedWindow {
                    pid: me,
                    create_time: Some(created),
                    bounds: [150, 150, 350, 300],
                })
            );
            assert_eq!(
                pick_at(450, 350, None),
                Some(PickedWindow {
                    pid: me,
                    create_time: Some(created),
                    bounds: [100, 100, 500, 400],
                })
            );
            assert_eq!(pick_at(50, 50, None), None);

            // Excluding the front-most window's PID returns None rather than piercing through it.
            assert_eq!(pick_at(200, 200, Some(me)), None);

            // A click-through topmost layered overlay (such as the picker's highlight frame)
            // is skipped, still hitting the target window underneath.
            let (overlay_raw, overlay_tid, overlay_join) = spawn_positioned_window(
                desktop,
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                WS_POPUP | WS_VISIBLE,
                [140, 140, 360, 310],
            );
            unsafe {
                let _ = SetWindowPos(
                    HWND(overlay_raw as _),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            assert_eq!(
                pick_at(200, 200, None).map(|w| w.bounds),
                Some([150, 150, 350, 300])
            );
            stop_window_thread(overlay_tid, overlay_join);

            // A shaped window with a region cutout lets points outside its region hit the window behind.
            unsafe {
                let rgn = CreateRectRgn(0, 0, 80, 80);
                assert_ne!(SetWindowRgn(HWND(front_raw as _), Some(rgn), false), 0);
            }
            assert_eq!(
                pick_at(180, 180, None).map(|w| w.bounds),
                Some([150, 150, 350, 300])
            );
            assert_eq!(
                pick_at(280, 260, None).map(|w| w.bounds),
                Some([100, 100, 500, 400])
            );

            stop_window_thread(front_tid, front_join);
            stop_window_thread(back_tid, back_join);
        });
    }

    #[test]
    fn windows_lists_taskbar_windows_front_to_back_with_trimmed_titles_without_pumping() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();

            let spawn_titled = |title: &'static str, paused: bool| {
                let (ready_tx, ready_rx) = mpsc::channel();
                let (unblock_tx, unblock_rx) = mpsc::channel();
                let join = std::thread::spawn(move || unsafe {
                    enter_isolated_desktop(desktop);
                    static CLASS: OnceLock<()> = OnceLock::new();
                    let hinstance = GetModuleHandleW(None).unwrap();
                    CLASS.get_or_init(|| {
                        let wc = WNDCLASSW {
                            lpfnWndProc: Some(test_wndproc),
                            hInstance: hinstance.into(),
                            lpszClassName: w!("ArgusTestTitledWindow"),
                            ..Default::default()
                        };
                        let _ = RegisterClassW(&wc);
                    });
                    let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
                    let hwnd = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        w!("ArgusTestTitledWindow"),
                        PCWSTR(wide.as_ptr()),
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        40,
                        40,
                        480,
                        320,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create titled test window");
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    let tid = GetCurrentThreadId();
                    ready_tx.send((hwnd.0 as isize, tid)).unwrap();
                    if paused {
                        // Do not pump messages while the caller reads the title:
                        // proves `windows()` does not send `WM_GETTEXT`.
                        let _ = unblock_rx.recv();
                    } else {
                        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                            let _ = TranslateMessage(&msg);
                            DispatchMessageW(&msg);
                        }
                    }
                    if IsWindow(Some(hwnd)).as_bool() {
                        let _ = DestroyWindow(hwnd);
                    }
                });
                let (hwnd, tid) = ready_rx.recv().unwrap();
                (hwnd, tid, unblock_tx, join)
            };

            let (back, back_tid, _, back_join) = spawn_titled("  Back Folder  ", false);
            let (empty, empty_tid, _, empty_join) = spawn_titled("   ", false);
            let (front, _, front_unblock, front_join) = spawn_titled("\tFront Paused\n", true);
            unsafe {
                let _ = SetWindowPos(
                    HWND(back as _),
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }

            let found: Vec<TaskbarWindow> = taskbar_windows()
                .into_iter()
                .filter(|w| w.pid == me)
                .collect();
            let pos = |handle: isize| found.iter().position(|w| w.handle == handle);
            assert!(
                pos(front).unwrap() < pos(back).unwrap(),
                "expected front before back: {found:?}"
            );
            assert!(found.contains(&TaskbarWindow {
                pid: me,
                handle: front,
                title: "Front Paused".into(),
                hung_since: None,
            }));
            assert!(found.contains(&TaskbarWindow {
                pid: me,
                handle: empty,
                title: "".into(),
                hung_since: None,
            }));
            assert!(found.contains(&TaskbarWindow {
                pid: me,
                handle: back,
                title: "Back Folder".into(),
                hung_since: None,
            }));

            let _ = front_unblock.send(());
            front_join.join().unwrap();
            stop_window_thread(empty_tid, empty_join);
            stop_window_thread(back_tid, back_join);
        });
    }

    #[test]
    fn a_window_whose_thread_stops_taking_messages_is_reported_hung_after_five_seconds() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let (answering, answering_tid, answering_join) = spawn_window_thread(
                desktop,
                WINDOW_EX_STYLE::default(),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            );
            let (ready_tx, ready_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel::<()>();
            let stuck_join = std::thread::spawn(move || unsafe {
                enter_isolated_desktop(desktop);
                let hinstance = GetModuleHandleW(None).unwrap();
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("ArgusTestAppWindow"),
                    w!("Stuck Window"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    80,
                    80,
                    480,
                    320,
                    None,
                    None,
                    Some(hinstance.into()),
                    None,
                )
                .expect("create stuck test window");
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                ready_tx.send(hwnd.0 as isize).unwrap();
                // Takes no messages until released, as a hung app.
                let _ = release_rx.recv_timeout(Duration::from_secs(15));
                let _ = DestroyWindow(hwnd);
            });
            let stuck = ready_rx.recv().unwrap();
            let listed = |handle: isize| {
                taskbar_windows()
                    .into_iter()
                    .find(|w| w.handle == handle && w.pid == me)
            };

            let early = listed(stuck).expect("the stuck window is listed");
            assert_eq!(early.hung_since, None, "not hung before 5 s");
            let started = Instant::now();
            let mut hung = None;
            while started.elapsed() < Duration::from_secs(9) && hung.is_none() {
                std::thread::sleep(Duration::from_millis(100));
                hung = listed(stuck).and_then(|w| w.hung_since);
            }
            assert!(hung.is_some(), "the stuck window was not reported hung");
            assert_eq!(
                listed(answering)
                    .expect("the answering window is listed")
                    .hung_since,
                None
            );

            let _ = release_tx.send(());
            stuck_join.join().unwrap();
            stop_window_thread(answering_tid, answering_join);
        });
    }

    #[test]
    fn scan_detaches_app_windows_and_skips_hidden_helpers() {
        on_isolated_desktop(|desktop| {
            let me = std::process::id();
            let make_window = |ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, w: i32, h: i32| {
                let (ready_tx, ready_rx) = mpsc::channel();
                let (done_tx, done_rx) = mpsc::channel::<()>();
                let join = std::thread::spawn(move || unsafe {
                    enter_isolated_desktop(desktop);
                    register_test_class();
                    let hinstance = GetModuleHandleW(None).unwrap();
                    let hwnd = CreateWindowExW(
                        ex,
                        w!("ArgusTestAppWindow"),
                        w!(""),
                        style,
                        60,
                        60,
                        w,
                        h,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create scan test window");
                    ready_tx.send(hwnd.0 as isize).unwrap();
                    let _ = done_rx.recv_timeout(Duration::from_secs(5));
                    let _ = DestroyWindow(hwnd);
                });
                let _ = ready_rx.recv().unwrap();
                (done_tx, join)
            };
            let make_owned_window = |owner_visible: bool| {
                let (ready_tx, ready_rx) = mpsc::channel();
                let (done_tx, done_rx) = mpsc::channel::<()>();
                let join = std::thread::spawn(move || unsafe {
                    enter_isolated_desktop(desktop);
                    register_test_class();
                    let hinstance = GetModuleHandleW(None).unwrap();
                    let (owner_ex, owner_style) = if owner_visible {
                        (WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW | WS_VISIBLE)
                    } else {
                        (WS_EX_TOOLWINDOW, WS_POPUP)
                    };
                    let owner = CreateWindowExW(
                        owner_ex,
                        w!("ArgusTestAppWindow"),
                        w!(""),
                        owner_style,
                        60,
                        60,
                        80,
                        60,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create owner test window");
                    let owned = CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        w!("ArgusTestAppWindow"),
                        w!(""),
                        WS_OVERLAPPEDWINDOW,
                        60,
                        60,
                        40,
                        40,
                        Some(owner),
                        None,
                        Some(hinstance.into()),
                        None,
                    )
                    .expect("create owned test window");
                    ready_tx.send(()).unwrap();
                    let _ = done_rx.recv_timeout(Duration::from_secs(5));
                    let _ = DestroyWindow(owned);
                    let _ = DestroyWindow(owner);
                });
                ready_rx.recv().unwrap();
                (done_tx, join)
            };

            // 0x0 visible popup (like ConPTY's PseudoConsoleWindow): neither taskbar nor detaching.
            let (z_done, z_join) = make_window(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                WS_POPUP | WS_VISIBLE,
                0,
                0,
            );
            let zero_scan = super::scan();
            assert!(!zero_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(!zero_scan.detaching_pids.contains(&me));
            assert!(!zero_scan.console_hosts.contains_key(&me));
            let _ = z_done.send(());
            z_join.join().unwrap();

            // Hidden non-zero tool window: neither taskbar nor detaching.
            let (h_done, h_join) = make_window(WS_EX_TOOLWINDOW, WS_POPUP, 40, 40);
            let hidden_tool_scan = super::scan();
            assert!(!hidden_tool_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(!hidden_tool_scan.detaching_pids.contains(&me));
            let _ = h_done.send(());
            h_join.join().unwrap();

            // Hidden non-zero no-activate popup: neither taskbar nor detaching.
            let (n_done, n_join) = make_window(WS_EX_NOACTIVATE, WS_POPUP, 40, 40);
            let hidden_noactivate_scan = super::scan();
            assert!(!hidden_noactivate_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(!hidden_noactivate_scan.detaching_pids.contains(&me));
            let _ = n_done.send(());
            n_join.join().unwrap();

            // Hidden 0x0 app window: no area, so neither taskbar nor detaching.
            let (hz_done, hz_join) = make_window(WINDOW_EX_STYLE::default(), WS_POPUP, 0, 0);
            let hidden_zero_scan = super::scan();
            assert!(!hidden_zero_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(!hidden_zero_scan.detaching_pids.contains(&me));
            let _ = hz_done.send(());
            hz_join.join().unwrap();

            // Hidden non-zero app window (like a program started in the tray):
            // not a taskbar app window, but detaches from a different-named parent.
            let (ha_done, ha_join) =
                make_window(WINDOW_EX_STYLE::default(), WS_OVERLAPPEDWINDOW, 40, 40);
            let hidden_app_scan = super::scan();
            assert!(!hidden_app_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(hidden_app_scan.detaching_pids.contains(&me));
            let _ = ha_done.send(());
            ha_join.join().unwrap();

            // Hidden window explicitly asking for a taskbar button: detaches.
            let (happ_done, happ_join) =
                make_window(WS_EX_TOOLWINDOW | WS_EX_APPWINDOW, WS_POPUP, 40, 40);
            let hidden_appwindow_scan = super::scan();
            assert!(!hidden_appwindow_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(hidden_appwindow_scan.detaching_pids.contains(&me));
            let _ = happ_done.send(());
            happ_join.join().unwrap();

            // Hidden app window owned by a visible taskbar window: no detach.
            let (ov_done, ov_join) = make_owned_window(true);
            let owned_visible_scan = super::scan();
            assert!(owned_visible_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(!owned_visible_scan.detaching_pids.contains(&me));
            let _ = ov_done.send(());
            ov_join.join().unwrap();

            // Hidden app window owned by a hidden tool window: the hidden owner
            // does not hide it, so the window still detaches.
            let (oh_done, oh_join) = make_owned_window(false);
            let owned_hidden_scan = super::scan();
            assert!(!owned_hidden_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(owned_hidden_scan.detaching_pids.contains(&me));
            let _ = oh_done.send(());
            oh_join.join().unwrap();

            // Visible non-zero tool/no-activate window (like a tray app's helper
            // window): not a taskbar app window, but detaches from parent.
            let (v_done, v_join) = make_window(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                WS_POPUP | WS_VISIBLE,
                18,
                18,
            );
            let vis_scan = super::scan();
            assert!(!vis_scan.taskbar.iter().any(|w| w.pid == me));
            assert!(vis_scan.detaching_pids.contains(&me));
            let _ = v_done.send(());
            v_join.join().unwrap();
        });
    }

    #[test]
    fn hidden_detaching_class_rule_skips_shell_and_helper_windows() {
        use super::native::is_excluded_hidden_detaching_class;
        let wide = |name: &str| name.encode_utf16().collect::<Vec<_>>();
        for name in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "PseudoConsoleWindow",
            "ApplicationFrameWindow",
            "Ghost",
            "Windows.UI.Core.CoreWindow",
            "IME",
            "Default IME",
            "MSCTFIME UI",
        ] {
            assert!(
                is_excluded_hidden_detaching_class(&wide(name)),
                "{name} must not detach a hidden window"
            );
        }
        for name in [
            "ArgusTestAppWindow",
            "Chrome_WidgetWin_1",
            "Qt5QWindowIcon",
            "IMEHelper",
        ] {
            assert!(
                !is_excluded_hidden_detaching_class(&wide(name)),
                "{name} is an app window class"
            );
        }
    }
}
