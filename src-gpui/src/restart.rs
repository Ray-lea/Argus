//! Self-restart helper used after configuration import.
//!
//! Spawns a fresh copy of `current_exe()` carrying only identity arguments
//! (`--test`, `--identifier`) plus `--after-exit <pid>` (and `--hidden` when the
//! main window is hidden), inheriting the current process's privilege level.
//! On startup, `--after-exit <pid>` waits up to 20 seconds for the previous
//! process to finish flushing and release single-instance ownership before
//! calling `instance::acquire`.

use std::sync::OnceLock;
use std::time::Duration;

use crate::native_runtime::Host;

pub const AFTER_EXIT_ARG: &str = "--after-exit";
const WAIT_PREVIOUS_EXIT: Duration = Duration::from_secs(20);

struct LaunchIdentity {
    test: bool,
    identifier: String,
}

static LAUNCH_IDENTITY: OnceLock<LaunchIdentity> = OnceLock::new();

/// Records the identity flags parsed at startup so a later restart forwards
/// only those and drops one-shot flags (`--page`, `--fixture`, `--stop-after`,
/// `--control-stdin`, task manager arguments, etc.).
pub fn record_identity(options: &crate::Options) {
    let _ = LAUNCH_IDENTITY.set(LaunchIdentity {
        test: options.test,
        identifier: options.identifier.clone(),
    });
}

/// Builds the command-line arguments passed to the restarted process.
pub fn restart_args(
    test: bool,
    identifier: &str,
    default_identifier: &str,
    hidden: bool,
    after_exit_pid: u32,
) -> Vec<String> {
    let mut args = Vec::new();
    if test {
        args.push("--test".into());
    }
    if test || identifier != default_identifier {
        args.push("--identifier".into());
        args.push(identifier.to_owned());
    }
    if hidden {
        args.push("--hidden".into());
    }
    args.push(AFTER_EXIT_ARG.into());
    args.push(after_exit_pid.to_string());
    args
}

/// Extracts `<pid>` from `--after-exit <pid>` when valid and non-zero.
pub fn parse_after_exit(args: &[String]) -> Option<u32> {
    args.iter()
        .position(|arg| arg == AFTER_EXIT_ARG)
        .and_then(|index| args.get(index + 1))
        .and_then(|raw| raw.parse::<u32>().ok())
        .filter(|&pid| pid != 0)
}

/// Whether `args` came from an in-place self-restart (`--after-exit`).
pub fn has_after_exit(args: &[String]) -> bool {
    args.iter().any(|arg| arg == AFTER_EXIT_ARG)
}

/// Waits for the exiting predecessor named by `--after-exit <pid>` before
/// acquiring single-instance ownership.
pub fn wait_for_previous(args: &[String]) {
    if let Some(pid) = parse_after_exit(args) {
        wait_for_pid_exit(pid, WAIT_PREVIOUS_EXIT);
    }
}

pub fn wait_for_pid_exit(pid: u32, timeout: Duration) {
    if pid == 0 || pid == std::process::id() {
        return;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
        };
        struct ProcessHandle(HANDLE);
        impl Drop for ProcessHandle {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let Ok(raw) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
            return;
        };
        let handle = ProcessHandle(raw);
        let ms = timeout.as_millis().min(u128::from(u32::MAX)) as u32;
        unsafe {
            WaitForSingleObject(handle.0, ms);
        }
    }
    #[cfg(not(windows))]
    let _ = timeout;
}

/// Spawns the replacement Argus process with the current privilege level and
/// requests a clean shutdown (`app.exit(0)`) once the child starts.
pub fn relaunch(app: &Host) -> std::io::Result<()> {
    let exe = std::env::current_exe().inspect_err(|error| {
        argus_core::diagnostics::warn(
            "resolve executable for restart",
            argus_core::diagnostics::io(error),
        );
    })?;
    let (test, identifier) = match LAUNCH_IDENTITY.get() {
        Some(id) => (id.test, id.identifier.as_str()),
        None => (false, app.config().identifier.as_str()),
    };
    let hidden = app
        .get_window("main")
        .is_some_and(|w| !w.is_visible().unwrap_or(false));
    let args = restart_args(
        test,
        identifier,
        &crate::default_identifier(),
        hidden,
        std::process::id(),
    );
    std::process::Command::new(exe)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .inspect_err(|error| {
            argus_core::diagnostics::warn(
                "spawn restarted process",
                argus_core::diagnostics::io(error),
            );
        })?;
    app.exit(0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        AFTER_EXIT_ARG, has_after_exit, parse_after_exit, restart_args, wait_for_pid_exit,
    };

    #[test]
    fn restart_args_keep_only_identity_visibility_and_predecessor_pid() {
        assert_eq!(
            restart_args(
                false,
                "dev.argus.taskmanager",
                "dev.argus.taskmanager",
                false,
                4242
            ),
            vec![AFTER_EXIT_ARG, "4242"]
        );
        assert_eq!(
            restart_args(
                false,
                "dev.argus.taskmanager.custom",
                "dev.argus.taskmanager",
                true,
                99
            ),
            vec![
                "--identifier",
                "dev.argus.taskmanager.custom",
                "--hidden",
                AFTER_EXIT_ARG,
                "99"
            ]
        );
        assert_eq!(
            restart_args(
                true,
                "dev.argus.taskmanager.test.transfer",
                "dev.argus.taskmanager",
                false,
                1234
            ),
            vec![
                "--test",
                "--identifier",
                "dev.argus.taskmanager.test.transfer",
                AFTER_EXIT_ARG,
                "1234"
            ]
        );
    }

    #[test]
    fn parse_after_exit_reads_valid_pid_and_ignores_missing_or_malformed_values() {
        let vec_str = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse_after_exit(&vec_str(&["argus.exe", "--after-exit", "7890"])),
            Some(7890)
        );
        assert!(has_after_exit(&vec_str(&[
            "argus.exe",
            "--after-exit",
            "7890"
        ])));
        for invalid in [
            &["argus.exe"][..],
            &["argus.exe", "--after-exit"][..],
            &["argus.exe", "--after-exit", "0"][..],
            &["argus.exe", "--after-exit", "abc"][..],
        ] {
            assert_eq!(parse_after_exit(&vec_str(invalid)), None);
        }
    }

    #[test]
    fn wait_for_pid_exit_returns_immediately_for_exited_or_own_pid() {
        let start = Instant::now();
        wait_for_pid_exit(0, Duration::from_secs(5));
        wait_for_pid_exit(std::process::id(), Duration::from_secs(5));
        wait_for_pid_exit(u32::MAX, Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
