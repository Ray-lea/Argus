//! Restart only the current desktop shell, retaining its account and desktop.

#[cfg(windows)]
mod process;
#[cfg(windows)]
mod readiness;

use argus_core::ProcessBirthMs;
use serde::Serialize;

#[derive(Debug, Default, Clone, Copy)]
enum Stage {
    #[default]
    Validate = 0,
    #[cfg(windows)]
    Token = 1,
    #[cfg(windows)]
    Environment = 2,
    #[cfg(windows)]
    Spawn = 3,
    #[cfg(windows)]
    Shutdown = 8,
    #[cfg(windows)]
    Restart = 9,
    #[cfg(windows)]
    DesktopReady = 11,
    #[cfg(windows)]
    ForceShutdown = 12,
}

#[derive(Debug, Default, Clone, Copy, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorKind {
    #[default]
    Stale = 1,
    Unsupported,
    Permission,
    Prepare,
    Shutdown,
    Restore,
    Busy,
}

#[derive(Debug, Default, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RestartError {
    pub kind: ErrorKind,
    pub code: u32,
    pub shell_missing: bool,
    #[serde(skip)]
    stage: Stage,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub pid: u32,
    pub create_time: ProcessBirthMs,
}

#[cfg(not(windows))]
impl RestartError {
    pub fn unsupported() -> Self {
        Self {
            kind: ErrorKind::Unsupported,
            code: 50,
            shell_missing: true,
            stage: Stage::Validate,
        }
    }
}

#[cfg(not(windows))]
pub fn system_explorer() -> Result<String, RestartError> {
    Err(RestartError::unsupported())
}

#[cfg(not(windows))]
pub fn current() -> Option<Identity> {
    None
}

/// No process is the Windows desktop shell here, so none is held back by
/// this check; ending one is refused where it would be carried out
/// (`commands::terminate`).
#[cfg(not(windows))]
pub fn check_termination(_pid: u32) -> Result<(), argus_core::actions::ActionError> {
    Ok(())
}

#[cfg(not(windows))]
pub fn restart(_pid: u32, _create_time: ProcessBirthMs) -> Result<(), RestartError> {
    Err(RestartError::unsupported())
}

#[cfg(not(windows))]
pub fn run_mode() -> Option<i32> {
    None
}

#[cfg(windows)]
mod native {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::process;
    use super::readiness::{self, TaskbarNotice};
    use super::{ErrorKind, Identity, RestartError, Stage};
    use argus_core::{NtBirthTicks, ProcessBirthMs};
    use windows::Win32::Foundation::{
        HANDLE, HWND, LPARAM, WAIT_EVENT, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    };
    use windows::Win32::Security::{
        EqualSid, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
        TokenElevation, TokenIntegrityLevel, TokenSessionId, TokenUser,
    };
    use windows::Win32::System::SystemInformation::GetWindowsDirectoryW;
    use windows::Win32::System::Threading::{
        GetProcessId, GetProcessTimes, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        QueryFullProcessImageNameW, TerminateProcess,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, GetShellWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_NULL,
    };
    use windows::core::{PCWSTR, PWSTR, w};

    use crate::tasks::{Handle, token_buffer};

    const HELPER: &str = "--argus-restart-explorer";
    const EXIT_EXPLORER: u32 = 0x5B4;
    const FORCE_SHUTDOWN_TIMEOUT_MS: u32 = 30_000;
    // Shell logon tasks can hold back the taskbar for 30 seconds after
    // Explorer has already started answering window messages.
    const DESKTOP_READY_TIMEOUT: Duration = Duration::from_secs(40);
    static RESTARTING: AtomicBool = AtomicBool::new(false);

    impl RestartError {
        pub(super) fn new(kind: ErrorKind, code: u32) -> Self {
            Self {
                kind,
                code,
                shell_missing: shell_pid() == 0,
                stage: Stage::Validate,
            }
        }
        pub(super) fn at(mut self, stage: Stage) -> Self {
            self.stage = stage;
            self
        }
        pub(super) fn win(kind: ErrorKind, error: windows::core::Error) -> Self {
            let code = error.code().0 as u32;
            Self::new(
                kind,
                if code & 0xffff0000 == 0x80070000 {
                    code & 0xffff
                } else {
                    code
                },
            )
        }
        // Private helper exit codes keep the stage and native Win32 failure together.
        pub(super) fn exit_code(&self) -> u32 {
            if self.code > 0xffff {
                return self.code;
            }
            0x60000000 | ((self.kind as u32) << 20) | ((self.stage as u32) << 16) | self.code
        }
    }

    pub(super) struct Shell {
        pub(super) identity: Identity,
        pub(super) process: Handle,
        pub(super) path: String,
    }
    struct Restarting;
    impl Drop for Restarting {
        fn drop(&mut self) {
            RESTARTING.store(false, Ordering::Release);
        }
    }

    pub(super) fn shell_pid() -> u32 {
        let window = unsafe { GetShellWindow() };
        let mut pid = 0;
        if !window.0.is_null() {
            unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        }
        pid
    }

    pub fn system_explorer() -> Result<String, RestartError> {
        let mut buffer = [0u16; 32768];
        let len = unsafe { GetWindowsDirectoryW(Some(&mut buffer)) } as usize;
        if len == 0 || len >= buffer.len() {
            return Err(RestartError::new(ErrorKind::Prepare, 3));
        }
        Ok(format!(
            "{}\\explorer.exe",
            String::from_utf16_lossy(&buffer[..len])
        ))
    }

    fn inspect(for_restart: bool) -> Result<Shell, RestartError> {
        let pid = shell_pid();
        if pid == 0 {
            return Err(RestartError::new(ErrorKind::Stale, 1168));
        }
        let process = Handle(
            unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION
                        | PROCESS_SYNCHRONIZE
                        | if for_restart {
                            PROCESS_TERMINATE
                        } else {
                            Default::default()
                        },
                    false,
                    pid,
                )
            }
            .map_err(|e| RestartError::win(ErrorKind::Permission, e))?,
        );
        let (mut started, mut ended, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(process.0, &mut started, &mut ended, &mut kernel, &mut user) }
            .map_err(|e| RestartError::win(ErrorKind::Prepare, e))?;
        let mut buffer = [0u16; 32768];
        let mut len = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        }
        .map_err(|e| RestartError::win(ErrorKind::Prepare, e))?;
        let path = system_explorer()?;
        if !String::from_utf16_lossy(&buffer[..len as usize]).eq_ignore_ascii_case(&path) {
            return Err(RestartError::new(ErrorKind::Unsupported, 50));
        }
        let ticks = ((started.dwHighDateTime as u64) << 32) | started.dwLowDateTime as u64;
        let identity = Identity {
            pid,
            create_time: NtBirthTicks(ticks as i64).to_birth_ms(),
        };
        if shell_pid() != pid {
            return Err(RestartError::new(ErrorKind::Stale, 1168));
        }
        Ok(Shell {
            identity,
            process,
            path,
        })
    }

    pub fn current() -> Option<Identity> {
        inspect(false).ok().map(|s| s.identity)
    }

    /// All UI termination routes share this check before reaching a privileged backend.
    pub fn check_termination(pid: u32) -> Result<(), argus_core::actions::ActionError> {
        if pid != 0 && pid == shell_pid() {
            return Err(argus_core::actions::ActionError::DesktopShell);
        }
        Ok(())
    }

    pub(super) fn token(process: HANDLE, duplicate: bool) -> Result<Handle, RestartError> {
        let mut handle = HANDLE::default();
        unsafe {
            OpenProcessToken(
                process,
                TOKEN_QUERY
                    | if duplicate {
                        TOKEN_DUPLICATE
                    } else {
                        TOKEN_QUERY
                    },
                &mut handle,
            )
        }
        .map_err(|e| RestartError::win(ErrorKind::Permission, e))?;
        Ok(Handle(handle))
    }

    pub(super) fn token_data(
        handle: HANDLE,
        class: windows::Win32::Security::TOKEN_INFORMATION_CLASS,
    ) -> Result<Vec<usize>, RestartError> {
        token_buffer(handle, class).map_err(|e| RestartError::new(ErrorKind::Permission, e.code))
    }

    pub(super) fn verify_tokens(
        shell: HANDLE,
        own: HANDLE,
        same_user: bool,
    ) -> Result<(), RestartError> {
        let session = token_data(shell, TokenSessionId)?;
        let own_session = token_data(own, TokenSessionId)?;
        if session[0] != own_session[0] {
            return Err(RestartError::new(ErrorKind::Unsupported, 50));
        }
        if same_user {
            let user = token_data(shell, TokenUser)?;
            let own_user = token_data(own, TokenUser)?;
            let equal = unsafe {
                EqualSid(
                    (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                    (*own_user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                )
            }
            .is_ok();
            if !equal {
                return Err(RestartError::new(ErrorKind::Permission, 5));
            }
        }
        Ok(())
    }

    pub(super) fn token_elevated(token: HANDLE) -> Result<bool, RestartError> {
        let data = token_data(token, TokenElevation)?;
        Ok(unsafe { (*data.as_ptr().cast::<TOKEN_ELEVATION>()).TokenIsElevated } != 0)
    }

    pub(super) fn verify_shell_token(shell: HANDLE, own: HANDLE) -> Result<(), RestartError> {
        let own_elevated = token_elevated(own)?;
        verify_tokens(shell, own, !own_elevated)?;
        if token_elevated(shell)? && !own_elevated {
            return Err(RestartError::new(ErrorKind::Permission, 5));
        }
        Ok(())
    }

    pub(super) fn verify_replacement_token(
        child: HANDLE,
        shell: HANDLE,
    ) -> Result<(), RestartError> {
        verify_tokens(child, shell, true)?;
        let child_level = token_data(child, TokenIntegrityLevel)?;
        let shell_level = token_data(shell, TokenIntegrityLevel)?;
        let same_level = unsafe {
            EqualSid(
                (*child_level.as_ptr().cast::<TOKEN_MANDATORY_LABEL>())
                    .Label
                    .Sid,
                (*shell_level.as_ptr().cast::<TOKEN_MANDATORY_LABEL>())
                    .Label
                    .Sid,
            )
        }
        .is_ok();
        if !same_level || token_elevated(child)? != token_elevated(shell)? {
            return Err(RestartError::new(ErrorKind::Permission, 5));
        }
        Ok(())
    }

    enum Taskbar {
        Owned(HWND),
        Foreign,
        Missing,
    }

    fn find_taskbar(pid: u32, require_visible: bool) -> Taskbar {
        let Ok(taskbar) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }) else {
            return Taskbar::Missing;
        };
        if taskbar.0.is_null() {
            return Taskbar::Missing;
        }
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(taskbar, Some(&mut owner)) };
        if owner != 0 && owner != pid {
            return Taskbar::Foreign;
        }
        if owner == pid && (!require_visible || unsafe { IsWindowVisible(taskbar) }.as_bool()) {
            Taskbar::Owned(taskbar)
        } else {
            Taskbar::Missing
        }
    }

    pub(super) fn taskbar(pid: u32) -> Option<HWND> {
        match find_taskbar(pid, true) {
            Taskbar::Owned(hwnd) => Some(hwnd),
            Taskbar::Foreign | Taskbar::Missing => None,
        }
    }

    pub(super) fn responsive(window: HWND) -> bool {
        !window.0.is_null()
            && unsafe {
                SendMessageTimeoutW(
                    window,
                    WM_NULL,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    1000,
                    None,
                )
            }
            .0 != 0
    }

    fn ready(old: Identity) -> Option<(Identity, HWND)> {
        let shell = current()?;
        let tray = taskbar(shell.pid)?;
        (shell != old
            && responsive(unsafe { GetShellWindow() })
            && responsive(tray)
            && current() == Some(shell)
            && taskbar(shell.pid) == Some(tray))
        .then_some((shell, tray))
    }

    fn wait_ready(old: Identity, notice: &TaskbarNotice, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        let mut candidate = readiness::Candidate::default();
        loop {
            let announced = notice.announced();
            let sample = ready(old);
            if candidate.confirmed(sample, announced, Instant::now()) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// An exit request may destroy the shell windows, then hang in DLL teardown or
    /// error reporting. Once exit was requested, returning early cannot cancel it:
    /// finish shutdown using the exact handle acquired before touching the shell.
    pub(super) fn finish_shutdown(process: HANDLE, graceful_ms: u32) -> Result<bool, RestartError> {
        finish_shutdown_with(
            unsafe { GetProcessId(process) },
            graceful_ms,
            |ms| readiness::wait_for_exit(process, ms),
            || unsafe { TerminateProcess(process, 1460) },
        )
    }

    pub(super) fn finish_shutdown_with(
        pid: u32,
        graceful_ms: u32,
        mut wait: impl FnMut(u32) -> WAIT_EVENT,
        terminate: impl FnOnce() -> windows::core::Result<()>,
    ) -> Result<bool, RestartError> {
        let started = Instant::now();
        match wait(graceful_ms) {
            WAIT_OBJECT_0 => return Ok(false),
            WAIT_FAILED => {
                return Err(RestartError::win(
                    ErrorKind::Shutdown,
                    windows::core::Error::from_thread(),
                )
                .at(Stage::Shutdown));
            }
            WAIT_TIMEOUT => {}
            _ => return Err(RestartError::new(ErrorKind::Shutdown, 1460).at(Stage::Shutdown)),
        }
        let forcing = Instant::now();
        let terminated = terminate();
        // Access denied can mean teardown is already in progress. Keep the
        // suspended replacement until the original process signals or we time out.
        log::info!(
            "Explorer restart: stage=ForceShutdown; old_pid={pid}; graceful_ms={}; terminate_hresult=0x{:08X}; timeout_ms={FORCE_SHUTDOWN_TIMEOUT_MS}",
            forcing.duration_since(started).as_millis(),
            terminated.as_ref().err().map_or(0, |e| e.code().0 as u32)
        );
        let result = match (wait(FORCE_SHUTDOWN_TIMEOUT_MS), terminated) {
            (WAIT_OBJECT_0, _) => Ok(true),
            (_, Err(error)) => {
                Err(RestartError::win(ErrorKind::Shutdown, error).at(Stage::ForceShutdown))
            }
            (WAIT_FAILED, _) => Err(RestartError::win(
                ErrorKind::Shutdown,
                windows::core::Error::from_thread(),
            )
            .at(Stage::ForceShutdown)),
            _ => Err(RestartError::new(ErrorKind::Shutdown, 1460).at(Stage::ForceShutdown)),
        };
        log::info!(
            "Explorer restart: stage=ForceShutdown; old_pid={pid}; exited={}; elapsed_ms={}",
            result.is_ok(),
            forcing.elapsed().as_millis()
        );
        result
    }

    fn restart_shell(shell: Shell) -> Result<(), RestartError> {
        let old = shell.identity;
        // Reject third-party taskbar replacements before touching the shell,
        // while still allowing recovery when Explorer's own taskbar is hidden,
        // hung, or already destroyed.
        let tray = match find_taskbar(old.pid, false) {
            Taskbar::Foreign => return Err(RestartError::new(ErrorKind::Unsupported, 50)),
            Taskbar::Owned(hwnd) => Some(hwnd),
            Taskbar::Missing => None,
        };
        let graceful =
            tray.is_some_and(|tray| responsive(unsafe { GetShellWindow() }) && responsive(tray));
        // Subscribe before requesting exit: Windows may replace the shell
        // itself before the old process handle signals.
        let notice = TaskbarNotice::listen()
            .map_err(|e| RestartError::win(ErrorKind::Prepare, e).at(Stage::DesktopReady))?;
        // Prepare the replacement shell using kernel handles before ending the
        // old shell; this works even when Explorer's message loop is already hung.
        let prepared = process::Prepared::new(&shell)?;
        if current() != Some(old) {
            return Err(RestartError::new(ErrorKind::Stale, 1168));
        }
        // Re-check taskbar ownership after preparing the replacement so a
        // third-party shell that appeared in between is rejected before ending
        // the existing Explorer.
        let live_tray = find_taskbar(old.pid, false);
        if matches!(live_tray, Taskbar::Foreign) {
            return Err(RestartError::new(ErrorKind::Unsupported, 50));
        }
        log::info!(
            "Explorer restart: replacement prepared; old_pid={}; graceful={graceful}",
            old.pid
        );
        let graceful_sent = if let (true, Some(tray)) = (graceful, tray) {
            let still_owned = matches!(live_tray, Taskbar::Owned(cur) if cur == tray);
            if !still_owned {
                log::warn!(
                    "Explorer restart: taskbar changed before exit; forcing shutdown; old_pid={}",
                    old.pid
                );
                false
            } else if let Err(e) =
                // Explorer's own Exit Explorer request (also used by ExplorerPatcher's
                // ExitExplorer) avoids Restart Manager's session-ending notifications.
                unsafe {
                    PostMessageW(Some(tray), EXIT_EXPLORER, WPARAM(0), LPARAM(0))
                }
            {
                log::warn!(
                    "Explorer restart: exit post failed (0x{:08X}); forcing shutdown; old_pid={}",
                    e.code().0 as u32,
                    old.pid
                );
                false
            } else {
                true
            }
        } else {
            log::warn!(
                "Explorer restart: shell unresponsive or taskbar missing; forcing shutdown; old_pid={}",
                old.pid
            );
            false
        };
        let forced = finish_shutdown(shell.process.0, if graceful_sent { 5000 } else { 0 })?;
        drop(shell);
        // Any non-graceful or forced exit may trigger Windows' own AutoRestartShell
        // recovery. Give that shell a chance to settle; do not launch a second Explorer.
        if (forced || !graceful_sent) && wait_ready(old, &notice, Duration::from_secs(2)) {
            log::info!(
                "Explorer restart: system recovered desktop; new_pid={}",
                shell_pid()
            );
            return Ok(());
        }
        if shell_pid() != 0 {
            if wait_ready(old, &notice, DESKTOP_READY_TIMEOUT) {
                log::info!(
                    "Explorer restart: existing replacement responsive; new_pid={}",
                    shell_pid()
                );
                return Ok(());
            }
            return Err(RestartError::new(ErrorKind::Restore, 1460).at(Stage::DesktopReady));
        }
        prepared.start()?;
        if !wait_ready(old, &notice, DESKTOP_READY_TIMEOUT) {
            return Err(RestartError::new(ErrorKind::Restore, 1460).at(Stage::DesktopReady));
        }
        log::info!(
            "Explorer restart: desktop and taskbar responsive; new_pid={}",
            shell_pid()
        );
        Ok(())
    }

    pub fn restart(pid: u32, create_time: ProcessBirthMs) -> Result<(), RestartError> {
        if RESTARTING.swap(true, Ordering::Acquire) {
            return Err(RestartError::new(ErrorKind::Busy, 170));
        }
        let _guard = Restarting;
        let result = (|| {
            // Acquire termination access before changing the desktop, so denied
            // permissions cannot strand it halfway through a failed shutdown.
            let shell = inspect(true)?;
            if shell.identity != (Identity { pid, create_time }) {
                return Err(RestartError::new(ErrorKind::Stale, 1168));
            }
            restart_shell(shell)
        })();
        if let Err(error) = &result {
            log::warn!(
                "Explorer restart failed: kind={:?}; stage={:?}; code=0x{:08X}; shell_missing={}",
                error.kind,
                error.stage,
                error.code,
                error.shell_missing
            );
        }
        result
    }

    pub fn run_mode() -> Option<i32> {
        let args: Vec<_> = std::env::args().collect();
        if args.get(1).is_none_or(|s| s != HELPER) {
            return None;
        }
        let result = if args.len() != 4 {
            Err(RestartError::new(ErrorKind::Permission, 5))
        } else {
            match (args[2].parse(), args[3].parse::<i64>()) {
                (Ok(pid), Ok(created)) => restart(pid, ProcessBirthMs::from_raw(created)),
                _ => Err(RestartError::new(ErrorKind::Stale, 87)),
            }
        };
        Some(result.err().map_or(0, |e| e.exit_code() as i32))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::native::*;
    use super::*;
    use crate::tasks::Handle;
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::time::Duration;
    use windows::Win32::Foundation::{
        E_ACCESSDENIED, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
    };
    use windows::Win32::Security::{TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenIntegrityLevel};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, TerminateProcess,
        WaitForSingleObject,
    };
    use windows::core::{PCWSTR, w};

    fn elevated_token() -> Option<Handle> {
        use windows::Win32::Security::{TOKEN_LINKED_TOKEN, TokenLinkedToken};
        use windows::Win32::System::Threading::GetCurrentProcess;

        let own = token(unsafe { GetCurrentProcess() }, false).unwrap();
        let elevated = if token_elevated(own.0).unwrap() {
            own
        } else {
            let Ok(linked) = token_data(own.0, TokenLinkedToken) else {
                eprintln!("No elevated token is available for this account");
                return None;
            };
            Handle(unsafe { (*linked.as_ptr().cast::<TOKEN_LINKED_TOKEN>()).LinkedToken })
        };
        assert!(token_elevated(elevated.0).unwrap());
        Some(elevated)
    }

    #[test]
    fn matching_elevated_tokens_preserve_a_high_integrity_shell() {
        let Some(elevated) = elevated_token() else {
            return;
        };
        verify_shell_token(elevated.0, elevated.0).unwrap();
        verify_replacement_token(elevated.0, elevated.0).unwrap();
    }

    #[test]
    fn a_standard_caller_cannot_restart_an_elevated_shell() {
        use windows::Win32::System::Threading::GetCurrentProcess;

        let own = token(unsafe { GetCurrentProcess() }, false).unwrap();
        if token_elevated(own.0).unwrap() {
            return;
        }
        let Some(elevated) = elevated_token() else {
            return;
        };
        let error = verify_shell_token(elevated.0, own.0).unwrap_err();
        assert!(matches!(error.kind, ErrorKind::Permission));
        assert_eq!(error.code, 5);
        // An elevated Argus may restart an ordinary desktop, retaining its token.
        verify_shell_token(own.0, elevated.0).unwrap();
        assert!(verify_replacement_token(elevated.0, own.0).is_err());
        assert!(verify_replacement_token(own.0, elevated.0).is_err());
    }

    #[test]
    fn replacement_rejects_an_integrity_change_with_the_same_account_and_elevation() {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
        use windows::Win32::Security::{
            DuplicateTokenEx, GetLengthSid, PSID, SID_AND_ATTRIBUTES, SecurityImpersonation,
            SetTokenInformation, TOKEN_ADJUST_DEFAULT, TokenPrimary,
        };
        use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
        use windows::Win32::System::Threading::GetCurrentProcess;

        let own = token(unsafe { GetCurrentProcess() }, true).unwrap();
        let mut low = HANDLE::default();
        unsafe {
            DuplicateTokenEx(
                own.0,
                TOKEN_QUERY | TOKEN_ADJUST_DEFAULT,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut low,
            )
        }
        .unwrap();
        let low = Handle(low);
        let mut sid = PSID::default();
        unsafe { ConvertStringSidToSidW(w!("S-1-16-4096"), &mut sid) }.unwrap();
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        let set = unsafe {
            SetTokenInformation(
                low.0,
                TokenIntegrityLevel,
                (&raw const label).cast(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid),
            )
        };
        let _ = unsafe { LocalFree(Some(HLOCAL(sid.0))) };
        set.unwrap();
        verify_tokens(low.0, own.0, true).unwrap();
        assert_eq!(
            token_elevated(low.0).unwrap(),
            token_elevated(own.0).unwrap()
        );
        verify_replacement_token(low.0, low.0).unwrap();
        for (child, shell) in [(low.0, own.0), (own.0, low.0)] {
            let error = verify_replacement_token(child, shell).unwrap_err();
            assert!(matches!(error.kind, ErrorKind::Permission));
            assert_eq!(error.code, 5);
        }
    }

    struct Child(std::process::Child);
    impl Child {
        fn new(sleep: bool) -> Self {
            Self(
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "explorer::tests::shutdown_fixture", "--ignored"])
                    .env(
                        "ARGUS_EXPLORER_SHUTDOWN_FIXTURE",
                        if sleep { "sleep" } else { "exit" },
                    )
                    .creation_flags(0x08000000)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .unwrap(),
            )
        }
        fn handle(&self) -> HANDLE {
            HANDLE(self.0.as_raw_handle())
        }
    }
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    #[ignore = "owned subprocess fixture, invoked by shutdown regression tests"]
    fn shutdown_fixture() {
        if std::env::var("ARGUS_EXPLORER_SHUTDOWN_FIXTURE").as_deref() == Ok("sleep") {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn a_stalled_shutdown_finishes_only_the_original_process_before_recovery() {
        let mut original = Child::new(true);
        let mut unrelated = Child::new(true);
        assert!(finish_shutdown(original.handle(), 30).unwrap());
        assert!(original.0.try_wait().unwrap().is_some());
        assert!(unrelated.0.try_wait().unwrap().is_none());
    }

    #[test]
    fn a_completed_shutdown_needs_no_forced_termination() {
        let mut original = Child::new(false);
        assert!(original.0.wait().unwrap().success());
        assert!(!finish_shutdown(original.handle(), 0).unwrap());
    }

    // Advance a fake process clock without sleeping or touching the live shell.
    fn simulate_shutdown(
        exit_at_ms: Option<u32>,
        denied: bool,
    ) -> (Result<bool, RestartError>, u32) {
        let mut elapsed = 0;
        let result = finish_shutdown_with(
            42,
            5000,
            |ms| {
                elapsed += ms;
                if let Some(exit) = exit_at_ms.filter(|&exit| exit <= elapsed) {
                    elapsed = exit;
                    WAIT_OBJECT_0
                } else {
                    WAIT_TIMEOUT
                }
            },
            || {
                if denied {
                    Err(E_ACCESSDENIED.into())
                } else {
                    Ok(())
                }
            },
        );
        (result, elapsed)
    }

    #[test]
    fn delayed_shutdown_recovers_as_soon_as_the_old_process_exits() {
        for denied in [true, false] {
            let (result, elapsed) = simulate_shutdown(Some(17_000), denied);
            assert!(result.unwrap());
            assert_eq!(elapsed, 17_000);
        }
    }

    #[test]
    fn unfinished_shutdown_stops_at_the_bound_and_preserves_the_termination_error() {
        for (denied, code) in [(true, 5), (false, 1460)] {
            let (result, elapsed) = simulate_shutdown(None, denied);
            assert_eq!(elapsed, 5000 + 30_000);
            let error = result.unwrap_err();
            assert!(matches!(error.stage, Stage::ForceShutdown));
            assert_eq!(error.code, code);
        }
    }

    #[test]
    fn missing_termination_access_reports_the_stage_without_claiming_recovery() {
        let mut original = Child::new(true);
        let read_only = Handle(
            unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    original.0.id(),
                )
            }
            .unwrap(),
        );
        let error = finish_shutdown_with(
            original.0.id(),
            10,
            |ms| unsafe { WaitForSingleObject(read_only.0, ms.min(10)) },
            || unsafe { TerminateProcess(read_only.0, 1460) },
        )
        .unwrap_err();
        assert!(matches!(error.stage, Stage::ForceShutdown));
        assert_eq!(error.code, 5);
        assert!(original.0.try_wait().unwrap().is_none());
    }

    #[test]
    fn termination_policy_protects_the_current_desktop_process() {
        let shell = shell_pid();
        if shell != 0 {
            assert!(matches!(
                check_termination(shell),
                Err(argus_core::actions::ActionError::DesktopShell)
            ));
        }
        assert!(check_termination(u32::MAX).is_ok());
    }

    #[test]
    fn a_window_must_answer_messages_before_it_is_ready() {
        use std::sync::mpsc;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, MSG, PostThreadMessageW,
            WM_QUIT, WS_POPUP,
        };
        let (created_tx, created_rx) = mpsc::channel();
        let (pump_tx, pump_rx) = mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let window = CreateWindowExW(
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
            .unwrap();
            created_tx
                .send((window.0 as usize, GetCurrentThreadId()))
                .unwrap();
            pump_rx.recv().unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
            DestroyWindow(window).unwrap();
        });
        let (window, owner) = created_rx.recv().unwrap();
        let window = HWND(window as *mut _);
        let blocked = responsive(window);
        pump_tx.send(()).unwrap();
        let pumping = responsive(window);
        unsafe { PostThreadMessageW(owner, WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
        thread.join().unwrap();
        assert!(!blocked);
        assert!(pumping);
        assert!(!responsive(HWND::default()));
    }

    #[test]
    fn helper_errors_preserve_stage_and_native_code() {
        for kind in [
            ErrorKind::Stale,
            ErrorKind::Unsupported,
            ErrorKind::Permission,
            ErrorKind::Prepare,
            ErrorKind::Shutdown,
            ErrorKind::Restore,
            ErrorKind::Busy,
        ] {
            let original = RestartError::new(kind, 1223).at(Stage::Shutdown);
            assert_eq!((original.exit_code() >> 20) & 0xf, kind as u32);
            assert_eq!((original.exit_code() >> 16) & 0xf, Stage::Shutdown as u32);
            assert_eq!(original.exit_code() & 0xffff, 1223);
        }
        assert_eq!(
            RestartError::new(ErrorKind::Prepare, 0xc0000142).exit_code(),
            0xc0000142
        );
    }
}

#[cfg(windows)]
use native::{Shell, token, token_data, verify_replacement_token, verify_shell_token};
#[cfg(windows)]
pub use native::{check_termination, current, restart, run_mode, system_explorer};
