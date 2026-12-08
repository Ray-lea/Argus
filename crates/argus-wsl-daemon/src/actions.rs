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
    if !valid_service_name(name) {
        return Err("invalidServiceName".into());
    }
    let output = match probe {
        "systemd" => {
            if !matches!(action, "start" | "stop" | "restart" | "enable" | "disable") {
                return Err("invalidAction".into());
            }
            Command::new("systemctl")
                .args([action, name])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("execFailed: {e}"))?
        }
        "sysv" => {
            if !matches!(action, "start" | "stop" | "restart") {
                return Err("unsupportedAction".into());
            }
            Command::new(format!("/etc/init.d/{name}"))
                .arg(action)
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("execFailed: {e}"))?
        }
        "openrc" => {
            if !matches!(action, "start" | "stop" | "restart") {
                return Err("unsupportedAction".into());
            }
            Command::new("rc-service")
                .args([name, action])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("execFailed: {e}"))?
        }
        _ => return Err("unsupportedProbe".into()),
    };
    if output.status.success() {
        Ok(())
    } else {
        let detail = String::from_utf8_lossy(&output.stderr)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(ToOwned::to_owned);
        Err(detail.unwrap_or_else(|| "actionFailed".into()))
    }
}

fn valid_service_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && !name.contains("..")
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'@' | b'.' | b'_' | b'-' | b':' | b'\\')
        })
}

#[cfg(test)]
mod tests {
    use super::valid_service_name;

    #[test]
    fn rejects_shell_metacharacters_and_path_traversal() {
        assert!(valid_service_name("ssh.service"));
        assert!(valid_service_name("user@1000.service"));
        assert!(!valid_service_name("../etc/passwd"));
        assert!(!valid_service_name("ssh;rm -rf /"));
        assert!(!valid_service_name("-flag"));
    }
}
