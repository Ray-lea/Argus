//! `wsl.exe` started with standard rights for an elevated Argus.
//!
//! Code inside a WSL distribution can start Windows programs with the rights
//! of the `wsl.exe` that started it, and the distribution's root can replace
//! the Argus daemon there. An elevated Argus therefore never starts `wsl.exe`
//! itself for work inside a distribution (`argus_core::wsl`). It starts this
//! executable as a relay, as a child of the desktop shell with the shell's
//! standard token; the relay runs `wsl.exe` with two named pipes of the
//! elevated Argus as its standard input and output, and exits with its exit
//! code. A job ends `wsl.exe` with the relay.
//!
//! What admits the relay to the pipes: `FILE_FLAG_FIRST_PIPE_INSTANCE`, the
//! pipes' DACL (this account) and `GetNamedPipeClientProcessId` naming the
//! relay just started. Without a standard shell of this account (UAC off, the
//! built-in Administrator, another account's credentials) nothing is started.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use argus_core::wsl::{RELAY_FAILED, StandardChild, StandardLauncher};
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
    TokenElevation,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAGS_AND_ATTRIBUTES, PIPE_ACCESS_INBOUND,
    PIPE_ACCESS_OUTBOUND,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Pipes::{
    CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcessToken, TerminateProcess, WaitForSingleObject,
};
use windows::core::PCWSTR;

use super::native::{Shell, shell_process, spawn_under};
use super::tokens::{Handle, quote, token_user_sid_string, wide};

pub(super) const RELAY_ARG: &str = "--argus-wsl-relay";
const PIPE_PREFIX: &str = r"\\.\pipe\Argus.Wsl.";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Longest wait for the relay to open its pipes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Lets `argus_core::wsl` read from distributions while Argus runs elevated.
pub(super) fn install() {
    argus_core::wsl::set_standard_launcher(StandardLauncher { available, spawn });
}

fn token_elevated(process: HANDLE) -> io::Result<bool> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(io::Error::other)?;
    let token = Handle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    }
    .map_err(io::Error::other)?;
    Ok(elevation.TokenIsElevated != 0)
}

/// The desktop shell to start the relay under: this account's, with standard
/// rights. The distributions are this account's, and an elevated shell starts
/// everything elevated.
fn standard_shell() -> io::Result<Handle> {
    let shell = shell_process(Shell::OwnAccount)
        .map_err(|(stage, code)| io::Error::other(format!("{stage}: {code}")))?;
    if token_elevated(shell.0)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the desktop shell is elevated",
        ));
    }
    Ok(shell)
}

fn available() -> bool {
    standard_shell().is_ok()
}

/// A pipe name no other process can predict (see the module's notes).
fn pipe_base() -> io::Result<String> {
    let mut random = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut random, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(io::Error::other)?;
    let hex: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{PIPE_PREFIX}{}.{hex}", unsafe {
        GetCurrentProcessId()
    }))
}

/// The server end of a one-way byte pipe only this account's processes can
/// open, at medium integrity.
fn create_pipe(name: &str, direction: FILE_FLAGS_AND_ATTRIBUTES) -> io::Result<OwnedHandle> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(io::Error::other)?;
    let token = Handle(token);
    let own_sid = token_user_sid_string(token.0).ok_or_else(|| io::Error::other("caller SID"))?;
    let sddl = wide(&format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{own_sid})S:(ML;;NW;;;ME)"
    ));
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl.as_ptr()),
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )
    }
    .map_err(io::Error::other)?;
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: false.into(),
    };
    let name = wide(name);
    let pipe = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            direction | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            Some(&attributes),
        )
    };
    let created = if pipe.is_invalid() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(pipe.0) })
    };
    let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    created
}

/// Waits until `pipe` has a client, which must be the process `relay`.
fn await_client(
    pipe: &OwnedHandle,
    relay: HANDLE,
    relay_pid: u32,
    deadline: Instant,
) -> io::Result<()> {
    loop {
        let mut client = 0u32;
        // Fails while no client has opened the pipe.
        if unsafe { GetNamedPipeClientProcessId(HANDLE(pipe.as_raw_handle()), &mut client) }.is_ok()
        {
            return if client == relay_pid {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "another process opened the relay pipe",
                ))
            };
        }
        if unsafe { WaitForSingleObject(relay, 0) } == WAIT_OBJECT_0 {
            return Err(io::Error::other(
                "the relay exited before opening its pipes",
            ));
        }
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Starts `wsl.exe` with `args` through a relay under the desktop shell.
fn spawn(args: &[String]) -> io::Result<StandardChild> {
    let exe = std::env::current_exe()?;
    spawn_with(&exe.to_string_lossy(), args)
}

fn spawn_with(exe: &str, args: &[String]) -> io::Result<StandardChild> {
    let shell = standard_shell()?;
    let base = pipe_base()?;
    let stdin = create_pipe(&format!("{base}.in"), PIPE_ACCESS_OUTBOUND)?;
    let stdout = create_pipe(&format!("{base}.out"), PIPE_ACCESS_INBOUND)?;
    let mut line = format!("{} {RELAY_ARG} {}", quote(exe), quote(&base));
    for arg in args {
        line.push(' ');
        line.push_str(&quote(arg));
    }
    let mut line = wide(&line);
    if line.len() > 32767 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let started = spawn_under(shell.0, &wide(exe), &mut line)
        .map_err(|error| io::Error::other(format!("{}: {}", error.stage(), error.code)))?;
    drop(Handle(started.hThread));
    let relay = unsafe { OwnedHandle::from_raw_handle(started.hProcess.0) };
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    for pipe in [&stdin, &stdout] {
        if let Err(error) = await_client(pipe, started.hProcess, started.dwProcessId, deadline) {
            let _ = unsafe { TerminateProcess(started.hProcess, 1) };
            return Err(error);
        }
    }
    Ok(StandardChild {
        process: relay,
        stdin: stdin.into(),
        stdout: stdout.into(),
    })
}

/// Ends every process the relay starts when the relay exits or is terminated;
/// whether that is in place.
fn end_children_with_relay() -> bool {
    let Ok(job) = (unsafe { CreateJobObjectW(None, None) }) else {
        return false;
    };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // The job's handle is kept until the process ends: closing it is what
    // ends the job.
    unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    }
    .and_then(|()| unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) })
    .is_ok()
}

/// The relay itself: `args` are the pipe name and the arguments of `wsl.exe`.
/// Refuses to run elevated, as under an elevated shell, or when `wsl.exe`
/// would not end with it.
pub(super) fn run_relay(args: &[String]) -> i32 {
    let failed = RELAY_FAILED as i32;
    let [base, wsl_args @ ..] = args else {
        return failed;
    };
    if !base.starts_with(PIPE_PREFIX) || argus_core::privilege::is_elevated() {
        return failed;
    }
    if !end_children_with_relay() {
        return failed;
    }
    let (Ok(stdin), Ok(stdout)) = (
        File::open(format!("{base}.in")),
        OpenOptions::new().write(true).open(format!("{base}.out")),
    ) else {
        return failed;
    };
    Command::new("wsl.exe")
        .args(wsl_args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::null())
        .status()
        .map_or(failed, |status| status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::{
        File, HANDLE, Instant, OpenOptions, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND,
        await_client, create_pipe, pipe_base, spawn_with,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};

    #[test]
    fn pipes_admit_the_expected_client_and_carry_both_directions() {
        let base = pipe_base().unwrap();
        let own = unsafe { GetCurrentProcessId() };
        let this: HANDLE = unsafe { GetCurrentProcess() };
        let to_child = create_pipe(&format!("{base}.in"), PIPE_ACCESS_OUTBOUND).unwrap();
        let from_child = create_pipe(&format!("{base}.out"), PIPE_ACCESS_INBOUND).unwrap();
        // The name is taken: no second server, and no client yet.
        assert!(create_pipe(&format!("{base}.in"), PIPE_ACCESS_OUTBOUND).is_err());
        assert!(await_client(&to_child, this, own, Instant::now()).is_err());
        // Opened as the relay opens them.
        let mut child_in = File::open(format!("{base}.in")).unwrap();
        let mut child_out = OpenOptions::new()
            .write(true)
            .open(format!("{base}.out"))
            .unwrap();
        await_client(&to_child, this, own, Instant::now()).unwrap();
        await_client(&from_child, this, own, Instant::now()).unwrap();
        assert!(await_client(&to_child, this, own + 4, Instant::now()).is_err());
        let (mut stdin, mut stdout) = (File::from(to_child), File::from(from_child));
        stdin.write_all(b"ask\n").unwrap();
        let mut buf = [0u8; 4];
        child_in.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ask\n");
        child_out.write_all(b"answer").unwrap();
        // The child's end closed: the reader sees the end of the output.
        drop(child_out);
        let mut answer = String::new();
        stdout.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "answer");
    }

    /// Runs `wsl.exe --status` through a real relay under the desktop shell.
    /// `ARGUS_TEST_RELAY_EXE` names a built `argus.exe`; needs WSL installed.
    #[test]
    #[ignore = "starts a process under the desktop shell"]
    fn a_relay_under_the_shell_runs_wsl_and_reports_its_exit_code() {
        let exe = std::env::var("ARGUS_TEST_RELAY_EXE").unwrap();
        let child = spawn_with(&exe, &["--status".to_owned()]).unwrap();
        drop(child.stdin);
        let mut output = Vec::new();
        let mut stdout = child.stdout;
        stdout.read_to_end(&mut output).unwrap();
        assert!(!output.is_empty());
        let process = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(
            &child.process,
        ));
        let mut code = 1;
        unsafe {
            windows::Win32::System::Threading::WaitForSingleObject(process, 10_000);
            windows::Win32::System::Threading::GetExitCodeProcess(process, &mut code).unwrap();
        }
        assert_eq!(code, 0);
    }
}
