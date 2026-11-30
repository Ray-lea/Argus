//! Multi-identity task launching (`Current user`, `Administrator`, `Other user`,
//! `SYSTEM`, `TrustedInstaller`), `Enable all privileges`, and the one-shot UAC
//! helper used when Argus itself runs with standard user rights.
//!
//! Security boundary: the background `ArgusPrivileged` service is intentionally
//! never used to launch arbitrary programs (`docs/architecture/privileged-service.md`).
//! Elevated identities run directly when Argus is already elevated, or through
//! a one-shot `ShellExecuteExW("runas")` helper that receives its request over
//! a single-instance local pipe bound to the spawned helper PID.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{Ordering, compiler_fence};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, ERROR_SERVICE_ALREADY_RUNNING,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, HLOCAL, HWND, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, GetTokenInformation, ImpersonateLoggedOnUser,
    LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LUID_AND_ATTRIBUTES, LogonUserW,
    LookupPrivilegeValueW, PSECURITY_DESCRIPTOR, PSID, RevertToSelf, SE_PRIVILEGE_ENABLED,
    SECURITY_ATTRIBUTES, SecurityImpersonation, SetTokenInformation, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_ALL_ACCESS, TOKEN_DUPLICATE, TOKEN_ELEVATION, TOKEN_ELEVATION_TYPE, TOKEN_GROUPS,
    TOKEN_LINKED_TOKEN, TOKEN_PRIVILEGES, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenElevationType, TokenElevationTypeFull, TokenElevationTypeLimited, TokenGroups,
    TokenImpersonation, TokenLinkedToken, TokenPrimary, TokenPrivileges, TokenSessionId, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_ANONYMOUS,
    SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::Environment::{CreateEnvironmentBlock, ExpandEnvironmentStringsW};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_MANAGER_CONNECT,
    SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
    SERVICE_STATUS_PROCESS, StartServiceW,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessAsUserW, CreateProcessWithLogonW,
    CreateProcessWithTokenW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess,
    GetProcessId, LOGON_WITH_PROFILE, OpenProcess, OpenProcessToken, PROCESS_INFORMATION,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTF_USESHOWWINDOW,
    STARTUPINFOW, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{PCWSTR, PWSTR, w};

use super::{
    Environment, ErrorKind, Existing, Handle, ProcessIdToSessionId, TaskError, activate,
    environment_block, environment_entries, quote, run_worker, split_command, standard,
    token_buffer, valid, wide,
};

pub(super) const ELEVATED_HELPER_ARG: &str = "--argus-run-task-elevated";
const PIPE_PREFIX: &str = r"\\.\pipe\Argus.RunTask.";
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_USER_CHARS: usize = 512;
const MAX_PASSWORD_CHARS: usize = 512;
const SYSTEM_SID: &str = "S-1-5-18";
const TRUSTED_INSTALLER_SID: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskIdentity {
    #[default]
    Standard,
    Administrator,
    OtherUser,
    System,
    TrustedInstaller,
}

impl TaskIdentity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Administrator => "administrator",
            Self::OtherUser => "otherUser",
            Self::System => "system",
            Self::TrustedInstaller => "trustedInstaller",
        }
    }
}

/// Zeroizes its heap buffer on drop so credentials do not linger in memory.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretString(String);

impl SecretString {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for SecretString {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        zeroize_bytes(unsafe { self.0.as_bytes_mut() });
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskOptions {
    pub command: String,
    pub identity: TaskIdentity,
    pub all_privileges: bool,
    pub user: String,
    pub password: SecretString,
    pub other_elevated: bool,
    pub elevated: Option<bool>,
}

impl std::fmt::Debug for TaskOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskOptions")
            .field("identity", &self.effective_identity())
            .field("all_privileges", &self.all_privileges)
            .field("other_elevated", &self.other_elevated)
            .field("has_user", &!self.user.trim().is_empty())
            .field("has_password", &!self.password.is_empty())
            .finish()
    }
}

impl TaskOptions {
    pub fn effective_identity(&self) -> TaskIdentity {
        if self.identity == TaskIdentity::Standard
            && (self.elevated == Some(true) || self.all_privileges)
        {
            return TaskIdentity::Administrator;
        }
        self.identity
    }

    pub fn requires_elevation(&self) -> bool {
        match self.effective_identity() {
            TaskIdentity::Standard => false,
            TaskIdentity::Administrator | TaskIdentity::System | TaskIdentity::TrustedInstaller => {
                true
            }
            TaskIdentity::OtherUser => self.other_elevated || self.all_privileges,
        }
    }
}

/// Whether launching `options` requires the high-risk `sudo`-style warning.
pub fn requires_danger_warning(identity: TaskIdentity, all_privileges: bool) -> bool {
    all_privileges
        || matches!(
            identity,
            TaskIdentity::System | TaskIdentity::TrustedInstaller
        )
}

fn zeroize_bytes(buf: &mut [u8]) {
    for byte in buf {
        unsafe { ptr::write_volatile(byte, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn zeroize_wide(buf: &mut [u16]) {
    for unit in buf {
        unsafe { ptr::write_volatile(unit, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

struct WideSecret(Vec<u16>);

impl WideSecret {
    fn new(value: &str) -> Self {
        Self(wide(value))
    }
    fn as_pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

impl Drop for WideSecret {
    fn drop(&mut self) {
        zeroize_wide(&mut self.0);
    }
}

struct ImpersonationScope {
    active: bool,
}

impl ImpersonationScope {
    fn entered() -> Self {
        Self { active: true }
    }

    fn revert_now(&mut self) {
        if self.active {
            self.active = false;
            let _ = unsafe { RevertToSelf() };
        }
    }
}

impl Drop for ImpersonationScope {
    fn drop(&mut self) {
        self.revert_now();
    }
}

struct ServiceHandle(windows::Win32::System::Services::SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HelperRequest {
    owner: usize,
    session_id: u32,
    options: TaskOptions,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HelperReply {
    ok: bool,
    code: u32,
    stage: String,
    kind: Option<ErrorKind>,
}

/// Validates and splits `user` into `(domain, username)` for `LogonUserW` /
/// `CreateProcessWithLogonW`. UPNs (`user@domain`) take a `None` domain; bare
/// account names default to the local machine (`Some(".")`).
fn parse_user_account(user: &str) -> Result<(Option<&str>, &str), TaskError> {
    let trimmed = user.trim();
    if trimmed.is_empty()
        || trimmed.contains(['\0', '\r', '\n'])
        || trimmed.encode_utf16().count() > MAX_USER_CHARS
    {
        return Err(TaskError::code("validate user", 87));
    }
    if let Some((domain, account)) = trimmed.split_once('\\') {
        let domain = domain.trim();
        let account = account.trim();
        if domain.is_empty() || account.is_empty() || account.contains('\\') {
            return Err(TaskError::code("validate domain user", 87));
        }
        return Ok((Some(domain), account));
    }
    if let Some((local, realm)) = trimmed.split_once('@') {
        if local.trim().is_empty() || realm.trim().is_empty() || realm.contains('@') {
            return Err(TaskError::code("validate upn", 87));
        }
        return Ok((None, trimmed));
    }
    Ok((Some("."), trimmed))
}

fn validate_options(options: &TaskOptions) -> Result<(), TaskError> {
    if !valid(&options.command) {
        return Err(TaskError::code("validate", 87));
    }
    if options.effective_identity() == TaskIdentity::OtherUser {
        parse_user_account(&options.user)?;
        if options.password.contains('\0')
            || options.password.encode_utf16().count() > MAX_PASSWORD_CHARS
        {
            return Err(TaskError::code("validate password", 87));
        }
    }
    Ok(())
}

fn current_session_id() -> Result<u32, TaskError> {
    let mut session = 0u32;
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) } == 0 {
        return Err(TaskError::code("current session", 50));
    }
    Ok(session)
}

fn system_directory() -> Result<PathBuf, TaskError> {
    let mut buf = [0u16; 1024];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(TaskError::code("system directory", 3));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

/// Expands `%NAME%` placeholders against a target environment block (`NAME=value`
/// pairs), leaving unknown placeholders intact just like `ExpandEnvironmentStringsW`.
fn expand_with_entries(command: &str, entries: &[(&str, &str)]) -> Result<String, TaskError> {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after_start = &rest[start + 1..];
        if let Some(end) = after_start.find('%') {
            let var_name = &after_start[..end];
            if !var_name.is_empty()
                && let Some((_, value)) = entries
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(var_name))
            {
                out.push_str(value);
                rest = &after_start[end + 1..];
                if out.encode_utf16().count() > 32767 {
                    return Err(TaskError::code("environment expansion", 87));
                }
                continue;
            }
            // Keep the leading `%` literal and continue scanning from after it
            // so `%UNKNOWN% %SystemRoot%` still expands `%SystemRoot%`.
            out.push('%');
            rest = after_start;
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    if out.encode_utf16().count() > 32767 {
        return Err(TaskError::code("environment expansion", 87));
    }
    Ok(out)
}

fn expand_for_token(command: &str, env_block: Option<*const c_void>) -> Result<String, TaskError> {
    if let Some(ptr) = env_block
        && !ptr.is_null()
    {
        let owned: Vec<(String, String)> =
            environment_entries(unsafe { environment_block(ptr.cast()) })
                .into_iter()
                .map(|(k, v)| (String::from_utf16_lossy(k), String::from_utf16_lossy(v)))
                .collect();
        let refs: Vec<(&str, &str)> = owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        return expand_with_entries(command, &refs);
    }
    let input = wide(command);
    let needed = unsafe { ExpandEnvironmentStringsW(PCWSTR(input.as_ptr()), None) } as usize;
    if needed == 0 || needed > 32767 {
        return Err(TaskError::code("environment expansion", 87));
    }
    let mut expanded = vec![0u16; needed];
    let written =
        unsafe { ExpandEnvironmentStringsW(PCWSTR(input.as_ptr()), Some(&mut expanded)) } as usize;
    if written == 0 || written > expanded.len() {
        return Err(TaskError::code("environment expansion", 87));
    }
    Ok(String::from_utf16_lossy(&expanded[..written - 1]))
}

/// Resolves `command` into a command line suitable for `CreateProcess*` with
/// `lpApplicationName == None`, rewriting `.msc`, `.cpl`, and directory targets
/// to their standard Windows host executables so shell-like targets work under
/// `SYSTEM`, `TrustedInstaller`, and `OtherUser` tokens too.
fn build_process_command_line(
    expanded: &str,
    sys_dir: &Path,
    probe_dir: &Path,
    existing: impl Fn(&Path) -> Option<Existing>,
) -> Result<String, TaskError> {
    let (file, arguments) = split_command(expanded, |candidate| {
        let path = Path::new(candidate);
        let full = if path.is_absolute() {
            path.to_path_buf()
        } else {
            probe_dir.join(path)
        };
        existing(&full).or_else(|| {
            (!path.is_absolute())
                .then(|| existing(&sys_dir.join(path)))
                .flatten()
        })
    })?;

    let resolve_candidate = |raw: &str| -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            return p.to_path_buf();
        }
        let in_probe = probe_dir.join(p);
        if existing(&in_probe).is_some() {
            return in_probe;
        }
        let in_sys = sys_dir.join(p);
        if existing(&in_sys).is_some() {
            return in_sys;
        }
        p.to_path_buf()
    };

    let resolved = resolve_candidate(file);
    if existing(&resolved) == Some(Existing::Other) && !file.contains("://") {
        let explorer = sys_dir
            .parent()
            .unwrap_or(sys_dir)
            .join("explorer.exe")
            .to_string_lossy()
            .into_owned();
        let target = resolved.to_string_lossy();
        let line = if arguments.is_empty() {
            format!("{} {}", quote(&explorer), quote(&target))
        } else {
            format!("{} {} {arguments}", quote(&explorer), quote(&target))
        };
        return Ok(line);
    }

    let ext = Path::new(file)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("msc" | "cpl")) {
        let host = if ext.as_deref() == Some("msc") {
            "mmc.exe"
        } else {
            "control.exe"
        };
        let host_path = sys_dir.join(host).to_string_lossy().into_owned();
        let target = resolved.to_string_lossy();
        let line = if arguments.is_empty() {
            format!("{} {}", quote(&host_path), quote(&target))
        } else {
            format!("{} {} {arguments}", quote(&host_path), quote(&target))
        };
        return Ok(line);
    }

    let program = if file.contains(char::is_whitespace) {
        format!("\"{file}\"")
    } else {
        file.to_owned()
    };
    let line = if arguments.is_empty() {
        program
    } else {
        format!("{program} {arguments}")
    };
    if line.encode_utf16().count() >= 32767 {
        return Err(TaskError::code("command size", 87));
    }
    Ok(line)
}

fn fs_existing(path: &Path) -> Option<Existing> {
    std::fs::metadata(path).ok().map(|m| {
        if m.is_file() {
            Existing::File
        } else {
            Existing::Other
        }
    })
}

/// Enables every privilege currently present in `token`.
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

fn token_user_sid_string(token: HANDLE) -> Option<String> {
    let data = token_buffer(token, TokenUser).ok()?;
    let user = unsafe { &*data.as_ptr().cast::<TOKEN_USER>() };
    sid_to_string(user.User.Sid)
}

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
fn impersonate_system(session_id: u32) -> Result<(Handle, ImpersonationScope), TaskError> {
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

fn spawn_with_primary_token(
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
    let mut line_w = wide(&line);

    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_SHOWNORMAL.0 as u16,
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
                Some(env.0),
                PCWSTR(sys_dir_w.as_ptr()),
                &startup,
                &mut pi,
            )
        };
        match as_user {
            Ok(()) => {
                close_pi(pi);
                return Ok(());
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
    let mut line_w = wide(&line);
    unsafe {
        CreateProcessWithTokenW(
            primary,
            LOGON_WITH_PROFILE,
            PCWSTR::null(),
            Some(PWSTR(line_w.as_mut_ptr())),
            CREATE_UNICODE_ENVIRONMENT,
            Some(env.0),
            PCWSTR(sys_dir_w.as_ptr()),
            &startup,
            &mut pi,
        )
    }
    .map_err(|e| TaskError::win("CreateProcessWithTokenW", e))?;
    close_pi(pi);
    Ok(())
}

fn launch_administrator_all_privileges(session_id: u32, command: &str) -> Result<(), TaskError> {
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

fn launch_as_system(session_id: u32, command: &str, all_privileges: bool) -> Result<(), TaskError> {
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

fn launch_as_trusted_installer(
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

fn launch_other_user_standard(options: &TaskOptions) -> Result<(), TaskError> {
    let (domain, account) = parse_user_account(&options.user)?;
    let sys_dir = system_directory()?;
    let sys_dir_w = wide(&sys_dir.to_string_lossy());
    let expanded = expand_for_token(&options.command, None)?;
    let line = build_process_command_line(&expanded, &sys_dir, &sys_dir, fs_existing)?;
    let mut line_w = wide(&line);

    let account_w = wide(account);
    let domain_w = domain.map(wide);
    let password_w = WideSecret::new(&options.password);
    let mut desktop = wide(r"WinSta0\Default");
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        dwFlags: STARTF_USESHOWWINDOW,
        wShowWindow: SW_SHOWNORMAL.0 as u16,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessWithLogonW(
            PCWSTR(account_w.as_ptr()),
            domain_w
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            password_w.as_pcwstr(),
            LOGON_WITH_PROFILE,
            PCWSTR::null(),
            Some(PWSTR(line_w.as_mut_ptr())),
            CREATE_UNICODE_ENVIRONMENT,
            None,
            PCWSTR(sys_dir_w.as_ptr()),
            &startup,
            &mut pi,
        )
    }
    .map_err(|e| TaskError::win("CreateProcessWithLogonW", e))?;
    if !pi.hProcess.is_invalid() {
        drop(Handle(pi.hProcess));
    }
    if !pi.hThread.is_invalid() {
        drop(Handle(pi.hThread));
    }
    Ok(())
}

fn launch_other_user_elevated(session_id: u32, options: &TaskOptions) -> Result<(), TaskError> {
    let (domain, account) = parse_user_account(&options.user)?;
    // Impersonate `SYSTEM` so `TokenLinkedToken` yields a full impersonation/primary
    // token rather than an identification-level token.
    let mut sys_guard = impersonate_system(session_id).ok().map(|(_, s)| s);

    let account_w = wide(account);
    let domain_w = domain.map(wide);
    let password_w = WideSecret::new(&options.password);
    let mut logon_tok = HANDLE::default();
    unsafe {
        LogonUserW(
            PCWSTR(account_w.as_ptr()),
            domain_w
                .as_ref()
                .map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            password_w.as_pcwstr(),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut logon_tok,
        )
    }
    .map_err(|e| TaskError::win("LogonUserW", e))?;
    drop(password_w);
    let logon_tok = Handle(logon_tok);

    let mut elev_type = TOKEN_ELEVATION_TYPE::default();
    let mut ret_len = 0u32;
    unsafe {
        GetTokenInformation(
            logon_tok.0,
            TokenElevationType,
            Some((&raw mut elev_type).cast()),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut ret_len,
        )
    }
    .map_err(|e| TaskError::win("GetTokenInformation(TokenElevationType)", e))?;

    let source_tok = if elev_type == TokenElevationTypeLimited {
        let mut linked = TOKEN_LINKED_TOKEN::default();
        unsafe {
            GetTokenInformation(
                logon_tok.0,
                TokenLinkedToken,
                Some((&raw mut linked).cast()),
                size_of::<TOKEN_LINKED_TOKEN>() as u32,
                &mut ret_len,
            )
        }
        .map_err(|e| TaskError::win("GetTokenInformation(TokenLinkedToken)", e))?;
        Handle(linked.LinkedToken)
    } else {
        if options.other_elevated && elev_type != TokenElevationTypeFull {
            let mut elev = TOKEN_ELEVATION::default();
            let _ = unsafe {
                GetTokenInformation(
                    logon_tok.0,
                    TokenElevation,
                    Some((&raw mut elev).cast()),
                    size_of::<TOKEN_ELEVATION>() as u32,
                    &mut ret_len,
                )
            };
            if elev.TokenIsElevated == 0 {
                return Err(TaskError {
                    kind: ErrorKind::AccessDenied,
                    code: 5,
                    stage: "target account is not an administrator",
                });
            }
        }
        logon_tok
    };

    let mut primary = HANDLE::default();
    unsafe {
        DuplicateTokenEx(
            source_tok.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut primary,
        )
    }
    .map_err(|e| TaskError::win("DuplicateTokenEx(OtherUser)", e))?;
    let primary = Handle(primary);

    if options.all_privileges {
        enable_all_token_privileges(primary.0)?;
    }

    if let Some(scope) = &mut sys_guard {
        scope.revert_now();
    }
    // Secondary Logon sets up interactive WindowStation/Desktop ACEs for the
    // other account's logon SID automatically.
    spawn_with_primary_token(primary.0, session_id, &options.command, true, None)
}

/// Runs an elevated task inside an already-elevated process (either Argus itself
/// or the one-shot `--argus-run-task-elevated` UAC helper).
fn execute_elevated_in_process(
    owner: usize,
    session_id: u32,
    options: &TaskOptions,
) -> Result<(), TaskError> {
    match options.effective_identity() {
        TaskIdentity::Standard => standard(owner, &options.command),
        TaskIdentity::Administrator => {
            if options.all_privileges {
                launch_administrator_all_privileges(session_id, &options.command)
            } else {
                activate(owner, &options.command, true)
            }
        }
        TaskIdentity::OtherUser => {
            if options.other_elevated || options.all_privileges {
                launch_other_user_elevated(session_id, options)
            } else {
                launch_other_user_standard(options)
            }
        }
        TaskIdentity::System => {
            launch_as_system(session_id, &options.command, options.all_privileges)
        }
        TaskIdentity::TrustedInstaller => {
            launch_as_trusted_installer(session_id, &options.command, options.all_privileges)
        }
    }
}

fn generate_pipe_name() -> Result<String, TaskError> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(unsafe { GetCurrentProcessId() }.to_le_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.update(nanos.to_le_bytes());
    let addr = (&raw const hasher) as usize;
    hasher.update(addr.to_le_bytes());
    let mut os_rand = [0u8; 16];
    // Mix stack, high-resolution timer, and thread ID; combined with
    // `FILE_FLAG_FIRST_PIPE_INSTANCE` + `GetNamedPipeClientProcessId == child_pid`.
    for (i, b) in os_rand.iter_mut().enumerate() {
        *b = ((nanos >> ((i % 8) * 8)) as u8) ^ ((addr >> ((i % 4) * 8)) as u8);
    }
    hasher.update(os_rand);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    Ok(format!("{PIPE_PREFIX}{}.{hex}", unsafe {
        GetCurrentProcessId()
    }))
}

struct SecurityDescriptorGuard(PSECURITY_DESCRIPTOR);
impl Drop for SecurityDescriptorGuard {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
        }
    }
}

fn create_one_shot_pipe(pipe_name: &str) -> Result<Handle, TaskError> {
    let mut proc_tok = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut proc_tok) }
        .map_err(|e| TaskError::win("OpenProcessToken", e))?;
    let proc_tok = Handle(proc_tok);
    let own_sid =
        token_user_sid_string(proc_tok.0).ok_or_else(|| TaskError::code("caller SID", 87))?;
    // Protected DACL: SYSTEM + Administrators (UAC-elevated helper, including
    // over-the-shoulder admin approval) + caller SID (read/write only, no
    // `FILE_CREATE_PIPE_INSTANCE`).
    let sddl = wide(&format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{own_sid})"));
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
    }
    .map_err(|e| TaskError::win("pipe SDDL", e))?;
    let _sd_guard = SecurityDescriptorGuard(sd);

    let attrs = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    let name_w = wide(pipe_name);
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name_w.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            MAX_PAYLOAD_BYTES as u32,
            MAX_PAYLOAD_BYTES as u32,
            0,
            Some(&attrs),
        )
    };
    if pipe.is_invalid() {
        return Err(TaskError::win(
            "CreateNamedPipeW",
            windows::core::Error::from_thread(),
        ));
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        drop(Handle(pipe));
        return Err(TaskError::code("CreateNamedPipeW collision", 183));
    }
    Ok(Handle(pipe))
}

fn exchange_over_pipe(
    pipe: HANDLE,
    helper_process: HANDLE,
    request: &HelperRequest,
) -> Result<(), TaskError> {
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(Handle)
        .map_err(|e| TaskError::win("CreateEventW", e))?;
    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };

    if let Err(err) = unsafe { ConnectNamedPipe(pipe, Some(&mut overlapped)) } {
        let raw = unsafe { GetLastError() };
        if raw == ERROR_IO_PENDING {
            let handles = [event.0, helper_process];
            let waited = unsafe { WaitForMultipleObjects(&handles, false, 15_000) };
            if waited != WAIT_OBJECT_0 {
                let mut exit_code = 0u32;
                let _ = unsafe { GetExitCodeProcess(helper_process, &mut exit_code) };
                return Err(TaskError::code(
                    "wait UAC helper pipe",
                    if exit_code != 0 && exit_code != 259 {
                        exit_code
                    } else {
                        1460
                    },
                ));
            }
            let mut transferred = 0u32;
            unsafe { GetOverlappedResult(pipe, &overlapped, &mut transferred, false) }
                .map_err(|e| TaskError::win("ConnectNamedPipe result", e))?;
        } else if raw != ERROR_PIPE_CONNECTED {
            return Err(TaskError::win("ConnectNamedPipe", err));
        }
    }

    let helper_pid = unsafe { GetProcessId(helper_process) };
    let mut client_pid = 0u32;
    unsafe { GetNamedPipeClientProcessId(pipe, &mut client_pid) }
        .map_err(|e| TaskError::win("GetNamedPipeClientProcessId", e))?;
    if helper_pid == 0 || client_pid != helper_pid {
        let _ = unsafe { DisconnectNamedPipe(pipe) };
        return Err(TaskError::code("verify UAC helper PID", 5));
    }

    let mut payload =
        serde_json::to_vec(request).map_err(|_| TaskError::code("encode request", 87))?;
    if payload.len() > MAX_PAYLOAD_BYTES {
        zeroize_bytes(&mut payload);
        return Err(TaskError::code("request size", 87));
    }

    let write_res = write_message_overlapped(pipe, &payload, 10_000);
    zeroize_bytes(&mut payload);
    write_res?;
    let _ = unsafe { FlushFileBuffers(pipe) };

    let reply_bytes = read_message_overlapped(pipe, helper_process, 30_000)?;
    let _ = unsafe { DisconnectNamedPipe(pipe) };
    let reply: HelperReply =
        serde_json::from_slice(&reply_bytes).map_err(|_| TaskError::code("decode reply", 13))?;
    if reply.ok {
        Ok(())
    } else {
        let mut mapped = TaskError::code("elevated helper", reply.code);
        if let Some(kind) = reply.kind {
            mapped.kind = kind;
        }
        Ok(()).and(Err(mapped))
    }
}

fn write_message_overlapped(pipe: HANDLE, bytes: &[u8], timeout_ms: u32) -> Result<(), TaskError> {
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(Handle)
        .map_err(|e| TaskError::win("CreateEventW", e))?;
    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    let mut written = 0u32;
    if let Err(err) =
        unsafe { WriteFile(pipe, Some(bytes), Some(&mut written), Some(&mut overlapped)) }
    {
        if unsafe { GetLastError() } != ERROR_IO_PENDING {
            return Err(TaskError::win("WriteFile(pipe)", err));
        }
        if unsafe { WaitForSingleObject(event.0, timeout_ms) } != WAIT_OBJECT_0 {
            return Err(TaskError::code("WriteFile(pipe) timeout", 1460));
        }
        unsafe { GetOverlappedResult(pipe, &overlapped, &mut written, false) }
            .map_err(|e| TaskError::win("GetOverlappedResult(write)", e))?;
    }
    if written as usize != bytes.len() {
        return Err(TaskError::code("short pipe write", 29));
    }
    Ok(())
}

fn read_message_overlapped(
    pipe: HANDLE,
    helper_process: HANDLE,
    timeout_ms: u32,
) -> Result<Vec<u8>, TaskError> {
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map(Handle)
        .map_err(|e| TaskError::win("CreateEventW", e))?;
    let mut overlapped = OVERLAPPED {
        hEvent: event.0,
        ..Default::default()
    };
    let mut buf = vec![0u8; MAX_PAYLOAD_BYTES];
    let mut read = 0u32;
    if let Err(err) =
        unsafe { ReadFile(pipe, Some(&mut buf), Some(&mut read), Some(&mut overlapped)) }
    {
        if unsafe { GetLastError() } != ERROR_IO_PENDING {
            return Err(TaskError::win("ReadFile(pipe)", err));
        }
        let handles = [event.0, helper_process];
        let waited = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
        if waited != WAIT_OBJECT_0 {
            let mut exit_code = 0u32;
            let _ = unsafe { GetExitCodeProcess(helper_process, &mut exit_code) };
            return Err(TaskError::code(
                "ReadFile(pipe) wait",
                if exit_code != 0 && exit_code != 259 {
                    exit_code
                } else {
                    1460
                },
            ));
        }
        unsafe { GetOverlappedResult(pipe, &overlapped, &mut read, false) }
            .map_err(|e| TaskError::win("GetOverlappedResult(read)", e))?;
    }
    buf.truncate(read as usize);
    Ok(buf)
}

fn launch_via_uac_helper(
    owner: usize,
    session_id: u32,
    options: TaskOptions,
) -> Result<(), TaskError> {
    let pipe_name = generate_pipe_name()?;
    let pipe = create_one_shot_pipe(&pipe_name)?;

    let exe = std::env::current_exe()
        .map_err(|e| TaskError::code("current executable", e.raw_os_error().unwrap_or(2) as u32))?;
    let exe_w = wide(&exe.to_string_lossy());
    let params = format!("{ELEVATED_HELPER_ARG} {}", quote(&pipe_name));
    let params_w = wide(&params);
    let sys_dir = system_directory()?;
    let sys_dir_w = wide(&sys_dir.to_string_lossy());

    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(owner as *mut _),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        lpDirectory: PCWSTR(sys_dir_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|e| TaskError::win("UAC helper ShellExecuteExW", e))?;
    if info.hProcess.is_invalid() {
        return Err(TaskError::code("UAC helper handle", 6));
    }
    let helper = Handle(info.hProcess);
    let request = HelperRequest {
        owner,
        session_id,
        options,
    };
    let result = exchange_over_pipe(pipe.0, helper.0, &request);
    let _ = unsafe { WaitForSingleObject(helper.0, 5_000) };
    result
}

/// Client side executed inside `argus.exe --argus-run-task-elevated <pipe>`.
pub(super) fn run_elevated_helper_mode(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some(ELEVATED_HELPER_ARG) {
        return None;
    }
    if args.len() != 3 {
        return Some(87);
    }
    let pipe_name = &args[2];
    if !pipe_name.starts_with(PIPE_PREFIX) || pipe_name.len() > 256 {
        return Some(87);
    }
    if !argus_core::privilege::is_elevated() {
        return Some(740);
    }
    Some(run_elevated_helper_client(pipe_name))
}

fn run_elevated_helper_client(pipe_name: &str) -> i32 {
    let name_w = wide(pipe_name);
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name_w.as_ptr()),
            GENERIC_READ.0 | GENERIC_WRITE.0,
            FILE_SHARE_NONE,
            None,
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            None,
        )
    };
    let Ok(raw_handle) = handle else {
        return windows::core::Error::from_thread().code().0 & 0xffff;
    };
    let pipe = Handle(raw_handle);

    let mut buf = vec![0u8; MAX_PAYLOAD_BYTES];
    let mut read = 0u32;
    if unsafe { ReadFile(pipe.0, Some(&mut buf), Some(&mut read), None) }.is_err() || read == 0 {
        zeroize_bytes(&mut buf);
        return 13;
    }
    let parsed: Result<HelperRequest, _> = serde_json::from_slice(&buf[..read as usize]);
    zeroize_bytes(&mut buf);
    let Ok(req) = parsed else {
        return 87;
    };

    let outcome = validate_options(&req.options)
        .and_then(|()| execute_elevated_in_process(req.owner, req.session_id, &req.options));
    let reply = match outcome {
        Ok(()) => HelperReply {
            ok: true,
            code: 0,
            stage: String::new(),
            kind: None,
        },
        Err(err) => HelperReply {
            ok: false,
            code: err.code,
            stage: err.stage.into(),
            kind: Some(err.kind),
        },
    };
    if let Ok(encoded) = serde_json::to_vec(&reply) {
        let mut written = 0u32;
        let _ = unsafe { WriteFile(pipe.0, Some(&encoded), Some(&mut written), None) };
        let _ = unsafe { FlushFileBuffers(pipe.0) };
    }
    0
}

pub fn launch_with(owner: usize, options: TaskOptions) -> Result<(), TaskError> {
    validate_options(&options)?;
    let identity = options.effective_identity();
    let all_privileges = options.all_privileges;
    let other_elevated = options.other_elevated;

    let result = run_worker(true, move || {
        let elevated_host = argus_core::privilege::is_elevated();
        match identity {
            TaskIdentity::Standard => {
                if elevated_host {
                    standard(owner, &options.command)
                } else {
                    activate(owner, &options.command, false)
                }
            }
            TaskIdentity::Administrator if !all_privileges => {
                activate(owner, &options.command, true)
            }
            TaskIdentity::OtherUser if !other_elevated && !all_privileges => {
                launch_other_user_standard(&options)
            }
            _ => {
                let session_id = current_session_id()?;
                if elevated_host {
                    execute_elevated_in_process(owner, session_id, &options)
                } else {
                    launch_via_uac_helper(owner, session_id, options)
                }
            }
        }
    });

    if let Err(error) = &result
        && !matches!(error.kind, ErrorKind::Cancelled)
    {
        log::warn!(
            "new task failed at {}; identity={}; all_privileges={all_privileges}; error=0x{:08X}",
            error.stage,
            identity.as_str(),
            error.code
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn danger_warning_triggers_for_system_trusted_installer_or_all_privileges() {
        assert!(!requires_danger_warning(TaskIdentity::Standard, false));
        assert!(!requires_danger_warning(TaskIdentity::Administrator, false));
        assert!(!requires_danger_warning(TaskIdentity::OtherUser, false));
        assert!(requires_danger_warning(TaskIdentity::System, false));
        assert!(requires_danger_warning(
            TaskIdentity::TrustedInstaller,
            false
        ));
        assert!(requires_danger_warning(TaskIdentity::Standard, true));
        assert!(requires_danger_warning(TaskIdentity::Administrator, true));
        assert!(requires_danger_warning(TaskIdentity::OtherUser, true));
    }

    #[test]
    fn effective_identity_upgrades_legacy_elevated_and_all_privileges() {
        let mut opts = TaskOptions {
            command: "cmd.exe".into(),
            ..Default::default()
        };
        assert_eq!(opts.effective_identity(), TaskIdentity::Standard);
        assert!(!opts.requires_elevation());

        opts.elevated = Some(true);
        assert_eq!(opts.effective_identity(), TaskIdentity::Administrator);
        assert!(opts.requires_elevation());

        opts.elevated = None;
        opts.all_privileges = true;
        assert_eq!(opts.effective_identity(), TaskIdentity::Administrator);
        assert!(opts.requires_elevation());

        let other = TaskOptions {
            command: "cmd.exe".into(),
            identity: TaskIdentity::OtherUser,
            user: "Contoso\\Operator".into(),
            ..Default::default()
        };
        assert!(!other.requires_elevation());
        let mut other_admin = other.clone();
        other_admin.other_elevated = true;
        assert!(other_admin.requires_elevation());
    }

    #[test]
    fn user_account_parser_handles_domain_local_and_upn_formats() {
        assert_eq!(
            parse_user_account(r"CONTOSO\alice").unwrap(),
            (Some("CONTOSO"), "alice")
        );
        assert_eq!(
            parse_user_account(r".\operator").unwrap(),
            (Some("."), "operator")
        );
        assert_eq!(
            parse_user_account("alice@contoso.example").unwrap(),
            (None, "alice@contoso.example")
        );
        assert_eq!(
            parse_user_account("  localadmin  ").unwrap(),
            (Some("."), "localadmin")
        );

        for invalid in [
            "",
            "   ",
            r"\missingdomain",
            r"CONTOSO\",
            r"A\B\C",
            "@norealm",
            "nouser@",
            "a@b@c",
            "bad\0user",
            "bad\nuser",
        ] {
            assert!(parse_user_account(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn debug_formatting_never_exposes_credentials_or_commands() {
        let opts = TaskOptions {
            command: "cmd.exe /c secret-arg".into(),
            identity: TaskIdentity::OtherUser,
            user: r"CONTOSO\secretuser".into(),
            password: "SuperSecretPassword!42".into(),
            ..Default::default()
        };
        let rendered = format!("{opts:?}");
        assert!(!rendered.contains("SuperSecretPassword"));
        assert!(!rendered.contains("secretuser"));
        assert!(!rendered.contains("secret-arg"));
    }

    #[test]
    fn environment_placeholder_expansion_uses_target_entries_case_insensitively() {
        let entries = [
            ("USERPROFILE", r"C:\Users\ContosoAdmin"),
            ("SystemRoot", r"C:\Windows"),
        ];
        assert_eq!(
            expand_with_entries(
                r#"%userprofile%\Tools\run.exe --sys "%SYSTEMROOT%\Temp" --keep %UNSET%"#,
                &entries
            )
            .unwrap(),
            r#"C:\Users\ContosoAdmin\Tools\run.exe --sys "C:\Windows\Temp" --keep %UNSET%"#
        );
    }

    #[test]
    fn process_command_line_rewrites_snapins_folders_and_spaced_executables() {
        let sys = Path::new(r"C:\Windows\System32");
        let probe = Path::new(r"C:\Users\Contoso");
        let existing = |p: &Path| match p.to_str()? {
            r"C:\Windows\System32\services.msc" => Some(Existing::File),
            r"C:\Windows\System32\ncpa.cpl" => Some(Existing::File),
            r"C:\Program Files\Contoso\App Tool.exe" => Some(Existing::File),
            r"C:\Work Folder" => Some(Existing::Other),
            _ => None,
        };

        assert_eq!(
            build_process_command_line("services.msc", sys, probe, existing).unwrap(),
            r#""C:\Windows\System32\mmc.exe" "C:\Windows\System32\services.msc""#
        );
        assert_eq!(
            build_process_command_line("ncpa.cpl", sys, probe, existing).unwrap(),
            r#""C:\Windows\System32\control.exe" "C:\Windows\System32\ncpa.cpl""#
        );
        assert_eq!(
            build_process_command_line(r"C:\Work Folder", sys, probe, existing).unwrap(),
            r#""C:\Windows\explorer.exe" "C:\Work Folder""#
        );
        assert_eq!(
            build_process_command_line(
                r#"C:\Program Files\Contoso\App Tool.exe --flag "a b""#,
                sys,
                probe,
                existing
            )
            .unwrap(),
            r#""C:\Program Files\Contoso\App Tool.exe" --flag "a b""#
        );
        assert_eq!(
            build_process_command_line("powershell -NoLogo", sys, probe, existing).unwrap(),
            "powershell -NoLogo"
        );
    }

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
    #[ignore = "child fixture for one_shot_pipe_verifies_client_pid_and_round_trips_reply"]
    fn pipe_client_fixture() {
        let Ok(pipe_name) = std::env::var("ARGUS_TASK_PIPE_TEST") else {
            return;
        };
        let name_w = wide(&pipe_name);
        let pipe = Handle(
            unsafe {
                CreateFileW(
                    PCWSTR(name_w.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                    None,
                )
            }
            .expect("connect test pipe"),
        );
        let mut buf = vec![0u8; MAX_PAYLOAD_BYTES];
        let mut read = 0u32;
        unsafe { ReadFile(pipe.0, Some(&mut buf), Some(&mut read), None) }.expect("read request");
        let req: HelperRequest = serde_json::from_slice(&buf[..read as usize]).unwrap();
        assert_eq!(req.options.effective_identity(), TaskIdentity::System);
        assert!(req.options.all_privileges);
        let reply = HelperReply {
            ok: false,
            code: 1326,
            stage: "test".into(),
            kind: Some(ErrorKind::LogonFailed),
        };
        let encoded = serde_json::to_vec(&reply).unwrap();
        let mut written = 0u32;
        unsafe { WriteFile(pipe.0, Some(&encoded), Some(&mut written), None) }
            .expect("write reply");
        let _ = unsafe { FlushFileBuffers(pipe.0) };
    }

    #[test]
    fn one_shot_pipe_verifies_client_pid_and_round_trips_reply() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;

        let pipe_name = generate_pipe_name().expect("pipe name");
        let pipe = create_one_shot_pipe(&pipe_name).expect("create pipe");
        let fixture_name = format!(
            "{}::pipe_client_fixture",
            module_path!().split_once("::").unwrap().1
        );
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &fixture_name, "--ignored"])
            .env("ARGUS_TASK_PIPE_TEST", &pipe_name)
            .creation_flags(super::super::CREATE_NO_WINDOW.0)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn pipe client child");

        let child_handle = HANDLE(child.as_raw_handle());
        let req = HelperRequest {
            owner: 0,
            session_id: 1,
            options: TaskOptions {
                command: "cmd.exe".into(),
                identity: TaskIdentity::System,
                all_privileges: true,
                ..Default::default()
            },
        };
        let err = exchange_over_pipe(pipe.0, child_handle, &req).unwrap_err();
        let _ = child.wait();
        assert!(matches!(err.kind, ErrorKind::LogonFailed));
        assert_eq!(err.code, 1326);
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
