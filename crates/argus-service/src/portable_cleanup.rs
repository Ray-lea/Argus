//! Single-UAC elevated cleanup for portable builds: restores Task Manager,
//! removes the privileged service, deletes administrator startup tasks and
//! runtime files, and cleans up empty protected folders.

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

/// Whether `Program Files\Argus Privileged` currently exists on disk.
pub fn protected_root_exists() -> bool {
    crate::layout::root().is_ok_and(|path| path.exists())
}

/// Runs the elevated cleanup steps in-process (caller must already be elevated).
pub fn run_elevated(id: &str) -> std::result::Result<ElevatedOutcome, ServiceIssue> {
    let install_root = crate::layout::root().ok();
    run_elevated_code(id).map_err(|code| issue(code, install_root.as_deref()))
}

/// Same as [`run_elevated`] returning raw Win32/Argus error codes for helper
/// process exit codes.
pub fn run_elevated_code(id: &str) -> Result<ElevatedOutcome> {
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    // 1. Restore Windows Task Manager if IFEO currently points to Argus.
    crate::taskmgr::restore_for_cleanup()?;
    // 2. Stop and uninstall ArgusPrivileged (and leftover service files).
    crate::install::run_helper("uninstall", "")?;
    let delete_pending =
        crate::install::status().is_ok_and(|status| status.state == ServiceState::DeletePending);
    // 3. Remove administrator startup scheduled tasks and protected runtime files.
    let copy_locked = crate::admin::remove_for_cleanup(id)?;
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
    use super::{ElevatedOutcome, decode_exit, encode_exit};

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
