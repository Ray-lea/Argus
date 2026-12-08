//! Safe process signal and service control actions inside a WSL distro.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use crate::procfs;

pub fn signal_process(pid: u32, expected_starttime: u64, sig: &str) -> Result<(), &'static str> {
    if pid <= 1 {
        return Err("protectedPid");
    }
    let signal = match sig {
        "term" => SIGTERM,
        "kill" => SIGKILL,
        "stop" => SIGSTOP,
        "cont" => SIGCONT,
        _ => return Err("invalidSignal"),
    };
    // The pidfd pins the process instance before its start time is checked,
    // so the signal cannot reach a process that reused the PID afterwards.
    let pidfd = pidfd_open(pid).map_err(errno_code)?;
    let dir = PathBuf::from(format!("/proc/{pid}"));
    let Some(stat) = procfs::read_stat(&dir) else {
        return Err("notFound");
    };
    if stat.starttime != expected_starttime {
        return Err("pidReused");
    }
    pidfd_send_signal(&pidfd, signal).map_err(errno_code)
}

const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;
const SIGCONT: i32 = 18;
const SIGSTOP: i32 = 19;
// The same numbers on x86_64 and aarch64.
const SYS_PIDFD_SEND_SIGNAL: i64 = 424;
const SYS_PIDFD_OPEN: i64 = 434;

unsafe extern "C" {
    fn syscall(number: i64, ...) -> i64;
}

fn pidfd_open(pid: u32) -> std::io::Result<OwnedFd> {
    let fd = unsafe { syscall(SYS_PIDFD_OPEN, i64::from(pid), 0i64) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd as i32) })
}

fn pidfd_send_signal(pidfd: &OwnedFd, signal: i32) -> std::io::Result<()> {
    let fd = i64::from(pidfd.as_raw_fd());
    let result = unsafe { syscall(SYS_PIDFD_SEND_SIGNAL, fd, i64::from(signal), 0i64, 0i64) };
    if result < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn errno_code(error: std::io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(3) => "notFound",
        Some(1) => "accessDenied",
        _ => "signalFailed",
    }
}

pub fn control_service(probe: &str, name: &str, action: &str) -> Result<(), String> {
    if !crate::services::valid_service_name(probe, name) {
        return Err("invalidServiceName".into());
    }
    let mut command = match probe {
        "systemd" => {
            if !matches!(action, "start" | "stop" | "restart" | "enable" | "disable") {
                return Err("invalidAction".into());
            }
            let mut command = Command::new("systemctl");
            command.args([action, name]);
            command
        }
        "sysv" => {
            if !matches!(action, "start" | "stop" | "restart") {
                return Err("unsupportedAction".into());
            }
            let mut command = Command::new(format!("/etc/init.d/{name}"));
            command.arg(action);
            command
        }
        "openrc" => {
            if !matches!(action, "start" | "stop" | "restart") {
                return Err("unsupportedAction".into());
            }
            let mut command = Command::new("rc-service");
            command.args([name, action]);
            command
        }
        _ => return Err("unsupportedProbe".into()),
    };
    // No pipes: a worker the script leaves running would keep them open, and
    // reading them to their end would then outlast the script itself. Only
    // the exit status is waited for.
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "execFailed".to_owned())?;
    if status.success() {
        Ok(())
    } else {
        Err("actionFailed".into())
    }
}
