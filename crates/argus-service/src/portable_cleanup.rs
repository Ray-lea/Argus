//! Single-UAC elevated cleanup for portable builds: restores Task Manager,
//! removes the privileged service, deletes the administrator startup task and
//! runtime files of the account that asked, and cleans up empty protected
//! folders. The first two serve every account on the computer; the other
//! accounts' administrator startup stays theirs.

use std::path::{Path, PathBuf};

use crate::install::ServiceState;
use crate::util::{Result, ServiceIssue, issue};

/// Outcome of the elevated portable cleanup routine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ElevatedOutcome {
    /// The `ArgusPrivileged` service was marked for deletion and will clear
    /// once programs holding a handle to it close or Windows restarts.
    pub delete_pending: bool,
    /// A running administrator/taskmgr copy inside `Argus Privileged` was
    /// locked and scheduled for deletion on the next Windows restart.
    pub copy_locked: bool,
}

const EXIT_DELETE_PENDING: i32 = 100;
const EXIT_COPY_LOCKED: i32 = 101;
const EXIT_BOTH: i32 = 102;

/// Encodes [`ElevatedOutcome`] into a process exit code for the UAC helper.
pub const fn encode_exit(outcome: ElevatedOutcome) -> i32 {
    match (outcome.delete_pending, outcome.copy_locked) {
        (false, false) => 0,
        (true, false) => EXIT_DELETE_PENDING,
        (false, true) => EXIT_COPY_LOCKED,
        (true, true) => EXIT_BOTH,
    }
}

/// Decodes a helper process exit code into [`ElevatedOutcome`], or `None` when
/// the exit code represents an error code.
pub const fn decode_exit(code: u32) -> Option<ElevatedOutcome> {
    match code {
        0 => Some(ElevatedOutcome {
            delete_pending: false,
            copy_locked: false,
        }),
        100 => Some(ElevatedOutcome {
            delete_pending: true,
            copy_locked: false,
        }),
        101 => Some(ElevatedOutcome {
            delete_pending: false,
            copy_locked: true,
        }),
        102 => Some(ElevatedOutcome {
            delete_pending: true,
            copy_locked: true,
        }),
        _ => None,
    }
}

/// The account running this process, as the elevated cleanup is told whose
/// administrator startup to remove: an administrator who approves the prompt
/// for a standard account runs it as an account of their own.
pub fn current_account() -> Result<String> {
    crate::security::current_sid()
}

/// Whether `account` names a person's account, as `current_account` gives it.
pub fn valid_account(account: &str) -> bool {
    crate::security::validate_sid(account).is_ok()
}

/// Whether the protected folder holds anything the elevated cleanup removes
/// for `account`: the service's or the Task Manager replacement's files, the
/// sensor driver's setup, or the account's own administrator startup. Other
/// accounts' administrator startup is no reason to ask for elevation. When
/// unsure, it says yes.
pub fn leftovers(id: &str, account: &str) -> bool {
    let (Ok(base), Ok(folders)) = (
        crate::layout::root(),
        crate::admin::account_folders(id, account),
    ) else {
        return true;
    };
    leftovers_in(&base, &folders)
}

fn leftovers_in(base: &Path, account_folders: &[PathBuf]) -> bool {
    let shared = match std::fs::read_dir(base) {
        Ok(mut entries) => entries.any(|entry| {
            !entry.is_ok_and(|entry| {
                entry
                    .file_name()
                    .eq_ignore_ascii_case(crate::layout::RUNTIME)
            })
        }),
        Err(error) => error.kind() != std::io::ErrorKind::NotFound,
    };
    shared || account_folders.iter().any(|folder| folder.exists())
}

/// Runs the elevated cleanup steps in-process (caller must already be
/// elevated) for `account`'s administrator startup.
pub fn run_elevated(id: &str, account: &str) -> std::result::Result<ElevatedOutcome, ServiceIssue> {
    let install_root = crate::layout::root().ok();
    run_elevated_code(id, account).map_err(|code| issue(code, install_root.as_deref()))
}

/// Same as [`run_elevated`] returning raw Win32/Argus error codes for helper
/// process exit codes.
pub fn run_elevated_code(id: &str, account: &str) -> Result<ElevatedOutcome> {
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    crate::security::validate_sid(account)?;
    // 1. Restore Windows Task Manager if IFEO currently points to Argus.
    crate::taskmgr::restore_for_cleanup()?;
    // 2. Stop and uninstall ArgusPrivileged (and leftover service files).
    crate::install::run_helper("uninstall", "")?;
    let delete_pending =
        crate::install::status().is_ok_and(|status| status.state == ServiceState::DeletePending);
    // 3. Remove the account's administrator startup task and protected runtime files.
    let copy_locked = crate::admin::remove_for_cleanup(id, account)?;
    // 4. Remove sensor staging leftovers and any now-empty protected folders.
    let _ = crate::driver::remove_setup_folder();
    if let Ok(base) = crate::layout::root()
        && let Ok(Some(dir)) = crate::cleanup::Directory::open(&base)
    {
        let _ = dir.remove_empty();
    }
    Ok(ElevatedOutcome {
        delete_pending,
        copy_locked,
    })
}

#[cfg(test)]
mod tests {
    use super::{ElevatedOutcome, decode_exit, encode_exit, leftovers_in};
    use std::fs;

    #[test]
    fn another_accounts_administrator_startup_asks_for_no_elevation() {
        let base =
            std::env::temp_dir().join(format!("argus-portable-leftovers-{}", std::process::id()));
        let runtime = base.join(crate::layout::RUNTIME).join("dev.argus.test");
        let mine = runtime.join("S-1-5-21-1-2-3-1001");
        let folders = [
            mine.clone(),
            base.join("legacy").join("S-1-5-21-1-2-3-1001"),
        ];
        // Nothing there at all.
        assert!(!leftovers_in(&base, &folders));
        // Only another account's administrator startup.
        fs::create_dir_all(runtime.join("S-1-5-21-1-2-3-1002")).unwrap();
        assert!(!leftovers_in(&base, &folders));
        // This account's own.
        fs::create_dir_all(&mine).unwrap();
        assert!(leftovers_in(&base, &folders));
        fs::remove_dir(&mine).unwrap();
        // What every account shares: the service's or the replacement's files.
        fs::write(base.join("argus-service.exe"), b"x").unwrap();
        assert!(leftovers_in(&base, &folders));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn exit_codes_round_trip_every_outcome() {
        for outcome in [
            ElevatedOutcome {
                delete_pending: false,
                copy_locked: false,
            },
            ElevatedOutcome {
                delete_pending: true,
                copy_locked: false,
            },
            ElevatedOutcome {
                delete_pending: false,
                copy_locked: true,
            },
            ElevatedOutcome {
                delete_pending: true,
                copy_locked: true,
            },
        ] {
            let code = encode_exit(outcome);
            assert_eq!(decode_exit(code as u32), Some(outcome));
        }
        assert_eq!(decode_exit(5), None);
        assert_eq!(decode_exit(1223), None);
    }
}
