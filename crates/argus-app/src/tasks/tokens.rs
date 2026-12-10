//! Shared Win32 handle/token/process-attribute primitives and privileged token
//! helpers (`SYSTEM`, `TrustedInstaller`, `Enable all privileges`).

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SERVICE_ALREADY_RUNNING, HANDLE, HLOCAL, LocalFree,
};
#[cfg(windows)]
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
#[cfg(windows)]
use windows::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, GetTokenInformation, ImpersonateLoggedOnUser,
    LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSID, RevertToSelf, SE_PRIVILEGE_ENABLED,
    SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_PRIVILEGES, TOKEN_ALL_ACCESS,
    TOKEN_DUPLICATE, TOKEN_GROUPS, TOKEN_INFORMATION_CLASS, TOKEN_PRIVILEGES, TOKEN_QUERY,
    TOKEN_USER, TokenGroups, TokenImpersonation, TokenPrimary, TokenPrivileges, TokenSessionId,
    TokenUser,
};
#[cfg(windows)]
use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
#[cfg(windows)]
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_START, SERVICE_STATUS_PROCESS, StartServiceW,
};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, CreateProcessWithTokenW,
    DeleteProcThreadAttributeList, GetCurrentProcess, GetCurrentProcessId,
    InitializeProcThreadAttributeList, LOGON_WITH_PROFILE, LPPROC_THREAD_ATTRIBUTE_LIST,
    OpenProcess, OpenProcessToken, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, PROCESS_INFORMATION,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESHOWWINDOW,
    STARTUPINFOW, UpdateProcThreadAttribute,
};
#[cfg(windows)]
use windows::core::{PCWSTR, PWSTR, w};

#[cfg(windows)]
use super::command_line::{
    build_process_command_line, expand_for_token, fs_existing, system_directory,
};
#[cfg(windows)]
use super::{ErrorKind, TaskError};

#[cfg(windows)]
const SYSTEM_SID: &str = "S-1-5-18";
#[cfg(windows)]
const TRUSTED_INSTALLER_SID: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

/// Windows quoting for the private helper's arguments, not a shell command.
pub fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in value.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        result.push_str(&"\\".repeat(if ch == '"' { slashes * 2 + 1 } else { slashes }));
        slashes = 0;
        result.push(ch);
    }
    result.push_str(&"\\".repeat(slashes * 2));
    result.push('"');
    result
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    pub(super) fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
}

#[cfg(windows)]
pub struct Handle(pub HANDLE);

#[cfg(windows)]
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(windows)]
pub struct Environment(pub *mut c_void);

#[cfg(windows)]
impl Drop for Environment {
    fn drop(&mut self) {
        let _ = unsafe { DestroyEnvironmentBlock(self.0) };
    }
}

/// An attribute list that makes `parent` the new process's parent: the child
/// takes that process's token, logon session and job instead of the creator's.
#[cfg(windows)]
pub(crate) struct ParentAttribute {
    list: Vec<usize>,
    parent: Box<HANDLE>,
}

#[cfg(windows)]
impl ParentAttribute {
    pub(crate) fn new(parent: HANDLE) -> windows::core::Result<Self> {
        let mut bytes = 0;
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut bytes) };
        let mut list = vec![0; bytes.div_ceil(size_of::<usize>())];
        let pointer = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(Some(pointer), 1, None, &mut bytes) }?;
        let mut value = Self {
            list,
            parent: Box::new(parent),
        };
        unsafe {
            UpdateProcThreadAttribute(
                value.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
                Some((&raw const *value.parent).cast()),
                size_of::<HANDLE>(),
                None,
                None,
            )
        }?;
        Ok(value)
    }

    pub(crate) fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.list.as_mut_ptr().cast())
    }
}

#[cfg(windows)]
impl Drop for ParentAttribute {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.pointer()) };
    }
}

#[cfg(windows)]
pub fn token_buffer(
    token: HANDLE,
    class: TOKEN_INFORMATION_CLASS,
) -> Result<Vec<usize>, TaskError> {
    let mut needed = 0;
    let _ = unsafe { GetTokenInformation(token, class, None, 0, &mut needed) };
    if needed == 0 || needed > 65536 {
        return Err(TaskError::code("token information size", 87));
    }
    let mut buffer = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    unsafe {
        GetTokenInformation(
            token,
            class,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| TaskError::win("GetTokenInformation", e))?;
    Ok(buffer)
}

#[cfg(windows)]
pub(super) struct ImpersonationScope {
    active: bool,
}

#[cfg(windows)]
impl ImpersonationScope {
    fn entered() -> Self {
        Self { active: true }
    }

    pub(super) fn revert_now(&mut self) {
        if self.active {
            self.active = false;
            let _ = unsafe { RevertToSelf() };
        }
    }
}

#[cfg(windows)]
impl Drop for ImpersonationScope {
    fn drop(&mut self) {
        self.revert_now();
    }
}

#[cfg(windows)]
struct ServiceHandle(SC_HANDLE);

#[cfg(windows)]
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

#[cfg(windows)]
pub(super) fn current_session_id() -> Result<u32, TaskError> {
    let mut session = 0u32;
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
        return Err(TaskError::code("current session", 50));
    }
    Ok(session)
}

/// Enables every privilege currently present in `token`.
#[cfg(windows)]
pub(super) fn enable_all_token_privileges(token: HANDLE) -> Result<usize, TaskError> {
    let raw = token_buffer(token, TokenPrivileges)?;
    let header = unsafe { &*raw.as_ptr().cast::<TOKEN_PRIVILEGES>() };
    let count = header.PrivilegeCount as usize;
    if count == 0 {
        return Ok(0);
    }
    let entries_ptr = (&raw const header.Privileges).cast::<LUID_AND_ATTRIBUTES>();
    let entries = unsafe { std::slice::from_raw_parts(entries_ptr, count) };

    let total_bytes = size_of::<u32>() + count.saturating_mul(size_of::<LUID_AND_ATTRIBUTES>());
    let words = total_bytes.div_ceil(size_of::<usize>());
    let mut updated = vec![0usize; words];
    unsafe {
        *updated.as_mut_ptr().cast::<u32>() = count as u32;
        let dst = updated
            .as_mut_ptr()
            .cast::<u8>()
            .add(size_of::<u32>())
            .cast::<LUID_AND_ATTRIBUTES>();
        for (idx, item) in entries.iter().enumerate() {
            *dst.add(idx) = LUID_AND_ATTRIBUTES {
                Luid: item.Luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            };
        }
        AdjustTokenPrivileges(
            token,
            false,
            Some(updated.as_ptr().cast::<TOKEN_PRIVILEGES>()),
            total_bytes as u32,
            None,
            None,
        )
    }
    .map_err(|e| TaskError::win("AdjustTokenPrivileges", e))?;
    Ok(count)
}

#[cfg(windows)]
fn enable_named_privileges(token: HANDLE, names: &[PCWSTR]) {
    for &name in names {
        let mut luid = Default::default();
        if unsafe { LookupPrivilegeValueW(PCWSTR::null(), name, &mut luid) }.is_ok() {
            let tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            let _ = unsafe {
                AdjustTokenPrivileges(
                    token,
                    false,
                    Some(&tp),
                    size_of::<TOKEN_PRIVILEGES>() as u32,
                    None,
                    None,
                )
            };
        }
    }
}

#[cfg(windows)]
fn enable_caller_host_privileges() {
    let _ = argus_core::privilege::enable_debug_privilege();
    let mut token = HANDLE::default();
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
    }
    .is_ok()
    {
        let token = Handle(token);
        enable_named_privileges(
            token.0,
            &[
                w!("SeDebugPrivilege"),
                w!("SeImpersonatePrivilege"),
                w!("SeAssignPrimaryTokenPrivilege"),
                w!("SeIncreaseQuotaPrivilege"),
                w!("SeTcbPrivilege"),
            ],
        );
    }
}

#[cfg(windows)]
fn sid_to_string(sid: PSID) -> Option<String> {
    if sid.is_invalid() {
        return None;
    }
    let mut str_ptr = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut str_ptr) }.ok()?;
    struct LocalGuard(PWSTR);
    impl Drop for LocalGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0.cast()))) };
            }
        }
    }
    let _guard = LocalGuard(str_ptr);
    unsafe { str_ptr.to_string() }.ok()
}

#[cfg(windows)]
pub(super) fn token_user_sid_string(token: HANDLE) -> Option<String> {
    let data = token_buffer(token, TokenUser).ok()?;
    let user = unsafe { &*data.as_ptr().cast::<TOKEN_USER>() };
    sid_to_string(user.User.Sid)
}

#[cfg(windows)]
fn token_has_sid(token: HANDLE, expected_sid: &str) -> bool {
    if token_user_sid_string(token).is_some_and(|sid| sid.eq_ignore_ascii_case(expected_sid)) {
        return true;
    }
    let Ok(data) = token_buffer(token, TokenGroups) else {
        return false;
    };
    let groups = unsafe { &*data.as_ptr().cast::<TOKEN_GROUPS>() };
    let count = groups.GroupCount as usize;
    let slice = unsafe {
        std::slice::from_raw_parts(
            (&raw const groups.Groups).cast::<windows::Win32::Security::SID_AND_ATTRIBUTES>(),
            count,
        )
    };
    slice.iter().any(|entry| {
        sid_to_string(entry.Sid).is_some_and(|sid| sid.eq_ignore_ascii_case(expected_sid))
    })
}

/// Opens a running `NT AUTHORITY\SYSTEM` process token, preferring `winlogon.exe`
/// in `preferred_session` and falling back to `winlogon.exe`, `services.exe`, or
/// `lsass.exe` in any session.
#[cfg(windows)]
fn open_system_process_token(preferred_session: u32) -> Result<Handle, TaskError> {
    enable_caller_host_privileges();
    let winlogons = argus_core::process::find_by(|name| name.eq_ignore_ascii_case("winlogon.exe"));
    let fallbacks = argus_core::process::find_by(|name| {
        name.eq_ignore_ascii_case("services.exe") || name.eq_ignore_ascii_case("lsass.exe")
    });

    let mut ordered = Vec::with_capacity(winlogons.len() + fallbacks.len());
    for proc_entry in &winlogons {
        let mut proc_session = u32::MAX;
        let _ = unsafe { ProcessIdToSessionId(proc_entry.pid, &mut proc_session) };
        if proc_session == preferred_session {
            ordered.push(proc_entry.pid);
        }
    }
    for proc_entry in &winlogons {
        if !ordered.contains(&proc_entry.pid) {
            ordered.push(proc_entry.pid);
        }
    }
    for proc_entry in &fallbacks {
        ordered.push(proc_entry.pid);
    }

    let mut last_error = None;
    for pid in ordered {
        let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .or_else(|_| unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, pid) });
        let process = match opened {
            Ok(h) => Handle(h),
            Err(e) => {
                last_error = Some(TaskError::win("open SYSTEM process", e));
                continue;
            }
        };
        let mut tok = HANDLE::default();
        if let Err(e) =
            unsafe { OpenProcessToken(process.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut tok) }
        {
            last_error = Some(TaskError::win("open SYSTEM token", e));
            continue;
        }
        let tok = Handle(tok);
        if token_user_sid_string(tok.0).is_some_and(|sid| sid.eq_ignore_ascii_case(SYSTEM_SID)) {
            return Ok(tok);
        }
    }
    Err(last_error.unwrap_or(TaskError {
        kind: ErrorKind::IdentityUnavailable,
        code: 1168,
        stage: "locate SYSTEM token",
    }))
}

/// Impersonates `SYSTEM` on the current worker thread so privileged operations
/// (`SetTokenInformation(TokenSessionId)`, opening `TrustedInstaller.exe`,
/// querying `TokenLinkedToken`, `CreateProcessAsUserW`) hold `SeTcbPrivilege`
/// and `SeAssignPrimaryTokenPrivilege`.
#[cfg(windows)]
pub(super) fn impersonate_system(
    session_id: u32,
) -> Result<(Handle, ImpersonationScope), TaskError> {
    let sys_tok = open_system_process_token(session_id)?;
    let mut imp = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            sys_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenImpersonation,
            &mut imp,
        )
    }
    .map_err(|e| TaskError::win("duplicate SYSTEM impersonation token", e))?;
    let imp = Handle(imp);
    enable_named_privileges(
        imp.0,
        &[
            w!("SeDebugPrivilege"),
            w!("SeImpersonatePrivilege"),
            w!("SeAssignPrimaryTokenPrivilege"),
            w!("SeIncreaseQuotaPrivilege"),
            w!("SeTcbPrivilege"),
        ],
    );
    unsafe { ImpersonateLoggedOnUser(imp.0) }
        .map_err(|e| TaskError::win("ImpersonateLoggedOnUser", e))?;
    Ok((sys_tok, ImpersonationScope::entered()))
}

#[cfg(windows)]
fn ensure_trusted_installer_pid() -> Result<u32, TaskError> {
    let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
        .map(ServiceHandle)
        .map_err(|e| TaskError::win("OpenSCManagerW", e))?;
    let svc = unsafe {
        OpenServiceW(
            scm.0,
            w!("TrustedInstaller"),
            SERVICE_QUERY_STATUS | SERVICE_START,
        )
    }
    .map(ServiceHandle)
    .map_err(|e| TaskError::win("OpenServiceW(TrustedInstaller)", e))?;

    let query_status = || -> Result<SERVICE_STATUS_PROCESS, TaskError> {
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(
                (&raw mut status).cast::<u8>(),
                size_of::<SERVICE_STATUS_PROCESS>(),
            )
        };
        unsafe { QueryServiceStatusEx(svc.0, SC_STATUS_PROCESS_INFO, Some(bytes), &mut needed) }
            .map_err(|e| TaskError::win("QueryServiceStatusEx(TrustedInstaller)", e))?;
        Ok(status)
    };

    let initial = query_status()?;
    if initial.dwCurrentState == SERVICE_RUNNING && initial.dwProcessId != 0 {
        return Ok(initial.dwProcessId);
    }

    if let Err(e) = unsafe { StartServiceW(svc.0, None) } {
        let win = TaskError::win("StartServiceW(TrustedInstaller)", e);
        if win.code != ERROR_SERVICE_ALREADY_RUNNING.0 {
            return Err(TaskError {
                kind: if win.code == 5 {
                    ErrorKind::AccessDenied
                } else {
                    ErrorKind::IdentityUnavailable
                },
                code: win.code,
                stage: win.stage,
            });
        }
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let status = query_status()?;
        if status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0 {
            return Ok(status.dwProcessId);
        }
        if Instant::now() >= deadline {
            return Err(TaskError {
                kind: ErrorKind::IdentityUnavailable,
                code: 1053,
                stage: "wait TrustedInstaller",
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
pub(super) fn spawn_with_primary_token(
    primary: HANDLE,
    session_id: u32,
    raw_command: &str,
    prefer_secondary_logon: bool,
    impersonation: Option<&mut ImpersonationScope>,
) -> Result<(), TaskError> {
    let sys_dir = system_directory()?;
    let sys_dir_w = wide(&sys_dir.to_string_lossy());
    let mut desktop = wide(r"WinSta0\Default");

    let mut env_ptr = ptr::null_mut();
    unsafe { CreateEnvironmentBlock(&mut env_ptr, Some(primary), false) }
        .map_err(|e| TaskError::win("CreateEnvironmentBlock", e))?;
    let env = Environment(env_ptr);

    let expanded = expand_for_token(raw_command, Some(env.0))?;
    let line = build_process_command_line(&expanded, &sys_dir, &sys_dir, fs_existing)?;
    let mut line_w = wide(&line.text);
    let opening = line.environment(unsafe { super::environment_block(env.0.cast()) });
    let env_ptr = opening
        .as_ref()
        .map_or(env.0.cast_const(), |block| block.as_ptr().cast());

    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: line.show(),
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();

    let close_pi = |pi: PROCESS_INFORMATION| {
        if !pi.hProcess.is_invalid() {
            drop(Handle(pi.hProcess));
        }
        if !pi.hThread.is_invalid() {
            drop(Handle(pi.hThread));
        }
    };

    if !prefer_secondary_logon {
        let _ = unsafe {
            SetTokenInformation(
                primary,
                TokenSessionId,
                (&raw const session_id).cast(),
                size_of::<u32>() as u32,
            )
        };
        let as_user = unsafe {
            CreateProcessAsUserW(
                Some(primary),
                PCWSTR::null(),
                Some(PWSTR(line_w.as_mut_ptr())),
                None,
                None,
                false,
                CREATE_UNICODE_ENVIRONMENT,
                Some(env_ptr),
                PCWSTR(sys_dir_w.as_ptr()),
                &startup,
                &mut pi,
            )
        };
        match as_user {
            Ok(()) => {
                let finished = line.finished(pi.hProcess);
                close_pi(pi);
                return finished;
            }
            Err(err) => {
                let mapped = TaskError::win("CreateProcessAsUserW", err);
                // Fall back to Secondary Logon only when primary token assignment
                // privileges were not held; preserve target NotFound / Invalid errors.
                if mapped.code != 1314 {
                    return Err(mapped);
                }
            }
        }
    }

    // `CreateProcessWithTokenW` talks to Secondary Logon (`seclogon`) as the
    // caller's process identity, so revert thread impersonation first.
    if let Some(scope) = impersonation {
        scope.revert_now();
    }
    // No desktop named: Secondary Logon then grants the token's account access
    // to the window station and desktop inherited from this process (another
    // account's program fails to start without it, 0xC0000142). It grants
    // none for a named one, even `WinSta0\Default`.
    let startup = STARTUPINFOW {
        lpDesktop: PWSTR::null(),
        ..startup
    };
    let mut line_w = wide(&line.text);
    unsafe {
        CreateProcessWithTokenW(
            primary,
            LOGON_WITH_PROFILE,
            PCWSTR::null(),
            Some(PWSTR(line_w.as_mut_ptr())),
            CREATE_UNICODE_ENVIRONMENT,
            Some(env_ptr),
            PCWSTR(sys_dir_w.as_ptr()),
            &startup,
            &mut pi,
        )
    }
    .map_err(|e| TaskError::win("CreateProcessWithTokenW", e))?;
    let finished = line.finished(pi.hProcess);
    close_pi(pi);
    finished
}

#[cfg(windows)]
pub(super) fn launch_administrator_all_privileges(
    session_id: u32,
    command: &str,
) -> Result<(), TaskError> {
    enable_caller_host_privileges();
    let mut proc_tok = HANDLE::default();
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY,
            &mut proc_tok,
        )
    }
    .map_err(|e| TaskError::win("OpenProcessToken", e))?;
    let proc_tok = Handle(proc_tok);
    let mut primary = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            proc_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(|e| TaskError::win("DuplicateTokenEx", e))?;
    let primary = Handle(primary);
    enable_all_token_privileges(primary.0)?;
    // Use `CreateProcessWithTokenW` unless `SeAssignPrimaryTokenPrivilege` is held.
    let mut sys_impersonation = impersonate_system(session_id).ok().map(|(_, scope)| scope);
    let prefer_secondary_logon = sys_impersonation.is_none();
    spawn_with_primary_token(
        primary.0,
        session_id,
        command,
        prefer_secondary_logon,
        sys_impersonation.as_mut(),
    )
}

#[cfg(windows)]
pub(super) fn launch_as_system(
    session_id: u32,
    command: &str,
    all_privileges: bool,
) -> Result<(), TaskError> {
    let (sys_tok, mut revert) = impersonate_system(session_id)?;
    let mut primary = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            sys_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(|e| TaskError::win("duplicate SYSTEM primary token", e))?;
    let primary = Handle(primary);
    if all_privileges {
        enable_all_token_privileges(primary.0)?;
    }
    spawn_with_primary_token(primary.0, session_id, command, false, Some(&mut revert))
}

#[cfg(windows)]
pub(super) fn launch_as_trusted_installer(
    session_id: u32,
    command: &str,
    all_privileges: bool,
) -> Result<(), TaskError> {
    let (_sys_tok, mut revert) = impersonate_system(session_id)?;
    let ti_pid = ensure_trusted_installer_pid()?;
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, false, ti_pid) }
        .or_else(|_| unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, ti_pid) })
        .map(Handle)
        .map_err(|e| TaskError::win("open TrustedInstaller process", e))?;
    let mut ti_tok = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_DUPLICATE | TOKEN_QUERY, &mut ti_tok) }
        .map_err(|e| TaskError::win("open TrustedInstaller token", e))?;
    let ti_tok = Handle(ti_tok);
    if !token_has_sid(ti_tok.0, TRUSTED_INSTALLER_SID) {
        return Err(TaskError {
            kind: ErrorKind::IdentityUnavailable,
            code: 5,
            stage: "verify TrustedInstaller SID",
        });
    }
    let mut primary = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            ti_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(|e| TaskError::win("duplicate TrustedInstaller primary token", e))?;
    let primary = Handle(primary);
    if all_privileges {
        enable_all_token_privileges(primary.0)?;
    }
    spawn_with_primary_token(primary.0, session_id, command, false, Some(&mut revert))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn enable_all_token_privileges_enables_every_privilege_on_duplicated_token() {
        let mut proc_tok = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY,
                &mut proc_tok,
            )
        }
        .expect("open current process token");
        let proc_tok = Handle(proc_tok);
        let mut dup = HANDLE::default();
        unsafe {
            DuplicateTokenEx(
                proc_tok.0,
                TOKEN_ALL_ACCESS,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut dup,
            )
        }
        .expect("duplicate own token");
        let dup = Handle(dup);

        // Disable all privileges first so we prove `enable_all_token_privileges`
        // flips disabled privileges back to `SE_PRIVILEGE_ENABLED`.
        let _ = unsafe { AdjustTokenPrivileges(dup.0, true, None, 0, None, None) };

        let count = enable_all_token_privileges(dup.0).expect("enable all privileges");
        let raw = token_buffer(dup.0, TokenPrivileges).expect("read token privileges");
        let header = unsafe { &*raw.as_ptr().cast::<TOKEN_PRIVILEGES>() };
        assert_eq!(header.PrivilegeCount as usize, count);
        let entries = unsafe {
            std::slice::from_raw_parts(
                (&raw const header.Privileges).cast::<LUID_AND_ATTRIBUTES>(),
                count,
            )
        };
        for entry in entries {
            assert_ne!(
                entry.Attributes.0 & SE_PRIVILEGE_ENABLED.0,
                0,
                "privilege {:?} was not enabled",
                entry.Luid
            );
        }
    }

    #[test]
    fn impersonation_scope_reverts_once_on_explicit_revert_or_drop() {
        let mut scope = ImpersonationScope::entered();
        assert!(scope.active);
        scope.revert_now();
        assert!(!scope.active);
        scope.revert_now();
        assert!(!scope.active);
        drop(scope);

        let guard = ImpersonationScope::entered();
        assert!(guard.active);
        drop(guard);
    }
}
