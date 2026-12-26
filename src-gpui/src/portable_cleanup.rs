//! One-step cleanup for portable builds before the user deletes the standalone
//! executable: runs a single elevated helper when system integrations exist,
//! disables the account's autostart, and optionally clears the current
//! account's data folders and the records in its history folder.

use std::path::PathBuf;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use argus_service::{
    ServiceState,
    portable_cleanup::{self, ElevatedOutcome},
    taskmgr::TaskmgrState,
};
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Foundation::{CloseHandle, GetLastError, HANDLE, WAIT_OBJECT_0},
    System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
    UI::{
        Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW},
        WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL},
    },
};
use windows::core::{PCWSTR, w};

use crate::help::Guided;
use crate::native_runtime::Host;
use crate::sampler::{Control, StorageController};

const ARG: &str = "--argus-portable-cleanup";

static DATA_DELETED: AtomicBool = AtomicBool::new(false);
static REVEAL_TARGET: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Summary returned to the UI after portable cleanup completes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PortableCleanupReport {
    /// The `ArgusPrivileged` service is marked for deletion and waiting for
    /// open handles or a Windows restart.
    pub delete_pending: bool,
    /// A running copy inside `Program Files\Argus Privileged` was scheduled for
    /// deletion on the next Windows restart.
    pub copy_locked: bool,
    /// Data folders requested for removal that still had locked files.
    pub data_left: Vec<String>,
}

/// Whether portable cleanup has already removed the current account's data
/// folders: from then on this run writes no preferences or settings, also not
/// for what the user changes before leaving Argus.
pub fn data_deleted() -> bool {
    DATA_DELETED.load(Ordering::Acquire)
}

/// Handles `--argus-portable-cleanup <identifier> <caller_pid> <account>`
/// before window or single-instance startup. The account is the caller's:
/// the administrator who approves the prompt may be another.
pub fn run_mode() -> Option<i32> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some(ARG) {
        return None;
    }
    let [_, id, caller, account] = args.as_slice() else {
        return Some(87);
    };
    if !argus_app::config::valid_identifier(id) || !portable_cleanup::valid_account(account) {
        return Some(87);
    }
    let Ok(caller_pid) = caller.parse::<u32>() else {
        return Some(87);
    };
    crate::leftovers::close_account_copies(id, caller_pid, account);
    Some(match portable_cleanup::run_elevated_code(id, account) {
        Ok(outcome) => portable_cleanup::encode_exit(outcome),
        Err(code) => {
            argus_core::diagnostics::warn(
                "portable cleanup elevated helper",
                argus_core::diagnostics::code(code),
            );
            code as i32
        }
    })
}

/// Cleans up all active portable system integrations and optionally removes
/// `%APPDATA%` and `%LOCALAPPDATA%` folders for the current identifier, with
/// what Argus wrote to the history folder in use.
///
/// The elevated step goes first: cancelling its prompt changes nothing. Then
/// the account's own autostart, and last its data.
pub fn run(app: &Host, delete_data: bool) -> Result<PortableCleanupReport, Guided> {
    let id = &app.config().identifier;
    // Remember the original portable executable before admin runtime records
    // are deleted, so "Show file & quit" reveals the user's actual EXE even
    // when invoked from an administrator copy.
    if let Ok(exe) = std::env::current_exe() {
        let target = if argus_service::admin::is_copy(&exe, id) {
            argus_service::admin::source(id)
                .filter(|path| path.is_file())
                .unwrap_or(exe)
        } else {
            exe
        };
        *REVEAL_TARGET.lock().unwrap_or_else(|e| e.into_inner()) = Some(target);
    }

    let account = portable_cleanup::current_account()
        .map_err(|code| Guided::from(argus_core::os_message::win32_text(code)))?;
    let outcome = if needs_elevated_cleanup(id, &account) {
        run_elevated_step(id, &account)?
    } else {
        ElevatedOutcome::default()
    };

    let product = &app.package_info().name;
    let was_autostart = crate::autostart::enabled(product);
    if let Err(error) = crate::autostart::disable(product)
        && was_autostart
    {
        return Err(error.into());
    }

    let data_left = if delete_data {
        remove_data(app)?
    } else {
        if app.settings().get().kernel_sensors {
            let _ = app.settings().update(|s| {
                s.kernel_sensors = false;
                s.sensor_setup_pending = false;
            });
        }
        Vec::new()
    };

    Ok(PortableCleanupReport {
        delete_pending: outcome.delete_pending,
        copy_locked: outcome.copy_locked,
        data_left,
    })
}

/// Reveals the portable executable in File Explorer and exits Argus so the user
/// can delete the unlocked file immediately.
pub fn reveal_and_quit(app: &Host) -> Result<(), String> {
    let target = REVEAL_TARGET
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let id = &app.config().identifier;
            if argus_service::admin::is_copy(&exe, id) {
                argus_service::admin::source(id)
                    .filter(|path| path.is_file())
                    .or(Some(exe))
            } else {
                Some(exe)
            }
        });
    if let Some(path) = target
        && path.exists()
    {
        let _ = argus_app::reveal::reveal(&path.to_string_lossy());
    }
    app.exit(0);
    Ok(())
}

/// Opens Windows Settings -> Apps so the user can uninstall the shared PawnIO
/// driver separately when no longer needed.
pub fn open_windows_apps_settings() -> Result<(), String> {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:appsfeatures"),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (result.0 as isize) <= 32 {
        return Err(argus_core::os_message::win32_text(
            unsafe { GetLastError() }.0,
        ));
    }
    Ok(())
}

/// Deletes the account's settings, logs and history. The history goes from
/// wherever it is kept, which may be a folder of the user's own elsewhere,
/// and only as far as Argus wrote it there. Recording stops first: when the
/// sampler does not let go of the files, nothing is deleted and it records on.
fn remove_data(app: &Host) -> Result<Vec<String>, Guided> {
    let history = app.history_dir();
    let saved = app.settings().get();
    let sampler = &app.app().sampler;
    // Held as a move holds it, so that none starts meanwhile.
    let dir = history.path.write().unwrap_or_else(|e| e.into_inner());
    sampler.send(Control::SetHistoryDir(None));
    StorageController::pause_history(
        sampler,
        &dir,
        history.recording_allowed,
        saved.history,
        saved.history_options(),
    )
    .map_err(|_| Guided::from(argus_core::tr!("host.samplerStalled")))?;
    sampler.send(Control::SetPaused(true));
    let history_kept = argus_core::history::remove_directory(&dir)
        .inspect_err(|error| {
            argus_core::diagnostics::file_failure("portable cleanup history", &dir, error);
        })
        .is_err();
    crate::logging::close();
    crate::window_state::suppress();
    DATA_DELETED.store(true, Ordering::Release);
    // Neither a save in progress nor a later one brings the folders back.
    app.settings().retire();
    argus_view_logic::prefs::flush(std::time::Duration::from_secs(2));
    let dirs: Vec<PathBuf> = [
        app.path().app_config_dir().ok(),
        app.path().app_local_data_dir().ok(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut left = remove_data_dirs(&dirs);
    // Within a data folder, the history is that folder's to report.
    if history_kept && !dirs.iter().any(|data| dir.starts_with(data)) && dir.exists() {
        left.insert(0, dir.to_string_lossy().into_owned());
    }
    Ok(left)
}

fn needs_elevated_cleanup(id: &str, account: &str) -> bool {
    let service_active = !matches!(
        argus_service::status(),
        Ok(status) if status.state == ServiceState::NotInstalled
    );
    let taskmgr_active = !matches!(
        argus_service::taskmgr::status(),
        Ok(status)
            if matches!(
                status.state,
                TaskmgrState::Disabled | TaskmgrState::Conflict | TaskmgrState::Revoked
            )
    );
    let admin_active = argus_service::admin::status(id).enabled;
    service_active || taskmgr_active || admin_active || portable_cleanup::leftovers(id, account)
}

fn run_elevated_step(id: &str, account: &str) -> Result<ElevatedOutcome, Guided> {
    if argus_core::privilege::is_elevated() {
        crate::leftovers::close_account_copies(id, std::process::id(), account);
        return portable_cleanup::run_elevated(id, account)
            .map_err(|issue| crate::errors::service_failure(&issue));
    }
    let exe = std::env::current_exe()
        .map_err(|error| Guided::from(argus_core::os_message::io_error(&error)))?;
    let exe_wide = wide(&exe.to_string_lossy());
    let params = wide(&format!("{ARG} {id} {} {account}", std::process::id()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_wide.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|error| {
        Guided::from(argus_core::os_message::hresult_text(error.code().0 as u32))
    })?;
    let process = info.hProcess;
    let wait = unsafe { WaitForSingleObject(process, INFINITE) };
    let mut exit_code = 1u32;
    let got_code = if wait == WAIT_OBJECT_0 {
        unsafe { GetExitCodeProcess(process, &mut exit_code) }.is_ok()
    } else {
        false
    };
    unsafe {
        let _ = CloseHandle(HANDLE(process.0));
    }
    if !got_code {
        return Err(argus_core::os_message::win32_text(unsafe { GetLastError() }.0).into());
    }
    if let Some(outcome) = portable_cleanup::decode_exit(exit_code) {
        return Ok(outcome);
    }
    let issue = argus_service::issue_for_path(exit_code, None);
    Err(crate::errors::service_failure(&issue))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Removes each directory in `dirs`, retrying briefly for files that are still
/// closing, and returns any paths that could not be fully deleted.
fn remove_data_dirs(dirs: &[PathBuf]) -> Vec<String> {
    let mut leftover = Vec::new();
    for dir in dirs {
        if !dir.exists() {
            continue;
        }
        let mut removed = false;
        for attempt in 0..5 {
            if std::fs::remove_dir_all(dir).is_ok() || !dir.exists() {
                removed = true;
                break;
            }
            if attempt < 4 {
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
        }
        if !removed && dir.exists() {
            leftover.push(dir.to_string_lossy().into_owned());
        }
    }
    leftover
}

/// Formats leftover data paths for display in the completion notice.
pub fn format_leftover_paths(paths: &[String]) -> String {
    paths.join("\n")
}

/// Checks whether `path` is a non-empty existing directory (for tests).
#[cfg(test)]
fn has_entries(path: &std::path::Path) -> bool {
    path.exists()
}

#[cfg(test)]
mod tests {
    use super::{format_leftover_paths, has_entries, remove_data_dirs};
    use std::fs;

    #[test]
    fn remove_data_dirs_deletes_existing_folders_and_skips_missing() {
        let root =
            std::env::temp_dir().join(format!("argus-portable-clean-{}", std::process::id()));
        let first = root.join("roaming");
        let second = root.join("local");
        let missing = root.join("missing");
        fs::create_dir_all(first.join("nested")).unwrap();
        fs::create_dir_all(second.join("logs")).unwrap();
        fs::write(first.join("nested").join("settings.json"), b"{}").unwrap();
        fs::write(second.join("logs").join("argus.log"), b"log").unwrap();

        let left = remove_data_dirs(&[first.clone(), second.clone(), missing]);
        assert!(left.is_empty());
        assert!(!has_entries(&first));
        assert!(!has_entries(&second));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn format_leftover_paths_joins_with_newlines() {
        assert_eq!(
            format_leftover_paths(&["C:\\a".into(), "C:\\b".into()]),
            "C:\\a\nC:\\b"
        );
    }
}
