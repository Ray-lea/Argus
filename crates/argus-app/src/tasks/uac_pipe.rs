//! Multi-identity task launching (`Current user`, `Administrator`, `Other user`,
//! `SYSTEM`, `TrustedInstaller`), `Enable all privileges`, and the one-shot UAC
//! helper used when Argus itself runs with standard user rights.
//!
//! Security boundary: the background `ArgusPrivileged` service is intentionally
//! never used to launch arbitrary programs (`docs/architecture/privileged-service.md`).
//! Elevated identities run directly when Argus is already elevated, or through
//! a one-shot `ShellExecuteExW("runas")` helper that receives its request over
//! a single-instance local pipe bound to the spawned helper PID.

use argus_core::command_line::quote;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    GetLastError, HANDLE, HLOCAL, HWND, LocalFree, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_ANONYMOUS,
    SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, GetCurrentProcessId, GetExitCodeProcess, GetProcessId,
    OpenProcessToken, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};
use zeroize::Zeroize;

use super::command_line::system_directory;
use super::credentials::{
    launch_other_user_elevated, launch_other_user_standard, validate_options,
};
use super::options::{TaskIdentity, TaskOptions};
use super::tokens::{
    Handle, current_session_id, launch_administrator_all_privileges, launch_as_system,
    launch_as_trusted_installer, token_user_sid_string, wide,
};
use super::{ErrorKind, TaskError, activate, run_worker, standard};

pub(super) const ELEVATED_HELPER_ARG: &str = "--argus-run-task-elevated";
const PIPE_PREFIX: &str = r"\\.\pipe\Argus.RunTask.";
const MAX_PAYLOAD_BYTES: usize = 64 * 1024;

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

/// A pipe name no other process can predict. The name is not what admits the
/// helper: `FILE_FLAG_FIRST_PIPE_INSTANCE`, the pipe's DACL and
/// `GetNamedPipeClientProcessId == child_pid` are; 128 random bits from the
/// system RNG keep anyone from squatting the name first.
fn generate_pipe_name() -> Result<String, TaskError> {
    let mut random = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| TaskError::win("BCryptGenRandom", e))?;
    let mut hex = String::with_capacity(32);
    for byte in random {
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
                drain_pending(pipe, &overlapped);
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

    // One allocation up front: growing the buffer would free copies of the
    // credentials that zeroization can no longer reach.
    let mut payload = Vec::with_capacity(MAX_PAYLOAD_BYTES);
    if serde_json::to_writer(&mut payload, request).is_err() {
        payload.zeroize();
        return Err(TaskError::code("encode request", 87));
    }
    if payload.len() > MAX_PAYLOAD_BYTES {
        payload.zeroize();
        return Err(TaskError::code("request size", 87));
    }

    let write_res = write_message_overlapped(pipe, &payload, 10_000);
    payload.zeroize();
    write_res?;
    // No FlushFileBuffers here: it waits without a deadline for the helper to
    // read, and the reply below already confirms that it did.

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
        Err(mapped)
    }
}

/// Cancels the operation `overlapped` describes and waits until the system no
/// longer uses it: an operation left pending would later write its result into
/// `overlapped`, and its data into the buffer, after both were dropped.
fn drain_pending(pipe: HANDLE, overlapped: &OVERLAPPED) {
    unsafe {
        let _ = CancelIoEx(pipe, Some(overlapped));
        let mut transferred = 0u32;
        let _ = GetOverlappedResult(pipe, overlapped, &mut transferred, true);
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
            drain_pending(pipe, &overlapped);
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
            drain_pending(pipe, &overlapped);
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
        buf.zeroize();
        return 13;
    }
    let parsed: Result<HelperRequest, _> = serde_json::from_slice(&buf[..read as usize]);
    buf.zeroize();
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
    use super::super::options::requires_danger_warning;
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
}
