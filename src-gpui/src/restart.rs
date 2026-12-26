//! Self-restart helper used after configuration import.
//!
//! Spawns a fresh copy of `current_exe()` carrying only identity arguments
//! (`--test`, `--identifier`) plus `--after-exit <pid> <created>` (and
//! `--hidden` when the main window is hidden), inheriting the current process's
//! privilege level. On startup, `--after-exit` waits up to 20 seconds for the
//! previous process to finish flushing and release single-instance ownership
//! before calling `instance::acquire`. The creation time tells that process
//! from a later one that Windows gave the same PID; a version before it was
//! passed gives the PID alone, and reads no further than the PID.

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

/// The process to wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Predecessor {
    pub pid: u32,
    /// When it was created, in `FILETIME` ticks; none when not known.
    pub created: Option<u64>,
}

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
    predecessor: Predecessor,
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
    args.push(predecessor.pid.to_string());
    args.extend(predecessor.created.map(|created| created.to_string()));
    args
}

/// Extracts `--after-exit <pid> [<created>]` when the PID is valid and non-zero.
pub fn parse_after_exit(args: &[String]) -> Option<Predecessor> {
    let at = args.iter().position(|arg| arg == AFTER_EXIT_ARG)?;
    let pid = args.get(at + 1)?.parse::<u32>().ok()?;
    let created = args.get(at + 2).and_then(|raw| raw.parse::<u64>().ok());
    (pid != 0).then_some(Predecessor { pid, created })
}

/// Whether `args` came from an in-place self-restart (`--after-exit`).
pub fn has_after_exit(args: &[String]) -> bool {
    args.iter().any(|arg| arg == AFTER_EXIT_ARG)
}

/// Waits for the exiting predecessor named by `--after-exit` before acquiring
/// single-instance ownership.
pub fn wait_for_previous(args: &[String]) {
    if let Some(previous) = parse_after_exit(args) {
        wait_for_exit(previous, WAIT_PREVIOUS_EXIT);
    }
}

/// When the process behind `handle` was created, in `FILETIME` ticks.
#[cfg(windows)]
fn created(handle: windows::Win32::Foundation::HANDLE) -> Option<u64> {
    let mut times = [windows::Win32::Foundation::FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    unsafe {
        windows::Win32::System::Threading::GetProcessTimes(handle, created, exited, kernel, user)
    }
    .ok()?;
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// This process, as the one it starts is to wait for it.
fn this_process() -> Predecessor {
    #[cfg(windows)]
    let created = created(unsafe { windows::Win32::System::Threading::GetCurrentProcess() });
    #[cfg(not(windows))]
    let created = None;
    Predecessor {
        pid: std::process::id(),
        created,
    }
}

/// Waits up to `timeout` for `previous` to end; whether it has, also when its
/// PID belongs to another process by now.
fn wait_for_exit(previous: Predecessor, timeout: Duration) -> bool {
    if previous.pid == 0 || previous.pid == std::process::id() {
        return true;
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        };
        struct ProcessHandle(HANDLE);
        impl Drop for ProcessHandle {
            fn drop(&mut self) {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
        let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        let Ok(raw) = (unsafe { OpenProcess(access, false, previous.pid) }) else {
            return true;
        };
        let handle = ProcessHandle(raw);
        // The process open here keeps its PID, so what is compared is what
        // is waited for.
        if let (Some(expected), Some(actual)) = (previous.created, created(handle.0))
            && expected != actual
        {
            return true;
        }
        let ms = timeout.as_millis().min(u128::from(u32::MAX)) as u32;
        unsafe { WaitForSingleObject(handle.0, ms) == WAIT_OBJECT_0 }
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        true
    }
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
        this_process(),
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
        AFTER_EXIT_ARG, Predecessor, has_after_exit, parse_after_exit, restart_args, wait_for_exit,
    };

    fn pid(pid: u32) -> Predecessor {
        Predecessor { pid, created: None }
    }

    #[test]
    fn restart_args_keep_only_identity_visibility_and_predecessor_pid() {
        assert_eq!(
            restart_args(
                false,
                "dev.argus.taskmanager",
                "dev.argus.taskmanager",
                false,
                pid(4242)
            ),
            vec![AFTER_EXIT_ARG, "4242"]
        );
        assert_eq!(
            restart_args(
                false,
                "dev.argus.taskmanager.custom",
                "dev.argus.taskmanager",
                true,
                Predecessor {
                    pid: 99,
                    created: Some(133_000_000_000_000_000)
                }
            ),
            vec![
                "--identifier",
                "dev.argus.taskmanager.custom",
                "--hidden",
                AFTER_EXIT_ARG,
                "99",
                "133000000000000000"
            ]
        );
        assert_eq!(
            restart_args(
                true,
                "dev.argus.taskmanager.test.transfer",
                "dev.argus.taskmanager",
                false,
                pid(1234)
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
            Some(pid(7890)),
            "a version before the creation time was passed"
        );
        let both = ["argus.exe", "--after-exit", "7890", "133000000000000000"];
        assert_eq!(
            parse_after_exit(&vec_str(&both)),
            Some(Predecessor {
                pid: 7890,
                created: Some(133_000_000_000_000_000)
            })
        );
        assert_eq!(
            parse_after_exit(&vec_str(&["argus.exe", "--after-exit", "7890", "--hidden"])),
            Some(pid(7890))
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
    fn waiting_returns_immediately_for_exited_or_own_pid() {
        let start = Instant::now();
        for gone in [0, std::process::id(), u32::MAX] {
            assert!(wait_for_exit(pid(gone), Duration::from_secs(5)));
        }
        assert!(start.elapsed() < Duration::from_secs(1));
    }

    /// Windows gives the PID of a process that ended to another one: only the
    /// process that started this one is waited for.
    #[cfg(windows)]
    #[test]
    fn a_pid_that_belongs_to_another_process_is_not_waited_for() {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Waits for a key that never comes.
        let mut running = Command::new("cmd.exe")
            .args(["/d", "/c", "pause"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .unwrap();
        let handle = windows::Win32::Foundation::HANDLE(running.as_raw_handle());
        let created = super::created(handle);
        assert!(created.is_some());
        let previous = Predecessor {
            pid: running.id(),
            created,
        };
        let other = Predecessor {
            created: created.map(|created| created - 1),
            ..previous
        };
        // Neither the one-argument form nor the process itself is taken as gone.
        let still = [previous, pid(running.id())].map(|p| wait_for_exit(p, Duration::ZERO));
        let replaced = wait_for_exit(other, Duration::from_secs(5));
        running.kill().unwrap();
        running.wait().unwrap();
        assert_eq!(still, [false, false]);
        assert!(replaced);
        // Its handle, still open here, keeps the PID from going to another.
        assert!(wait_for_exit(previous, Duration::from_secs(60)));
    }

    #[cfg(windows)]
    #[test]
    fn this_process_is_named_with_the_time_it_was_created() {
        let this = super::this_process();
        assert_eq!(this.pid, std::process::id());
        let args = restart_args(false, "a.b", "a.b", false, this);
        assert_eq!(parse_after_exit(&args), Some(this));
        assert!(this.created.is_some());
    }
}
