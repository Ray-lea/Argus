use std::path::Path;
use std::time::Duration;

use argus_core::{ProcessBirthMs, actions, details, process};

/// Longest wait for the leftovers to finish exiting before starting anyway.
const WAIT: Duration = Duration::from_secs(3);

/// The installer and the uninstaller run Argus with this; see `close_copies`.
pub const CLOSE_COPIES_ARG: &str = "--argus-close-copies";

pub fn is_close_arg(arg: &str) -> bool {
    arg == CLOSE_COPIES_ARG
}

/// Closes verified task manager interface copies and administrator copies
/// during installation or removal.
pub fn close_copies(identifier: &str) {
    close_other_copies(identifier, 0);
}

/// Closes verified copies in `Argus Privileged`, skipping `skip_pid` and the
/// current process so an interactive cleanup window does not terminate itself.
pub fn close_other_copies(identifier: &str, skip_pid: u32) {
    close_matching(skip_pid, |path| {
        argus_service::admin::is_copy(path, identifier)
    });
}

/// As `close_other_copies`, for the portable cleanup of the account
/// `account`: the Task Manager replacement's copies, which it removes for
/// every account, and that account's administrator copies only.
pub fn close_account_copies(identifier: &str, skip_pid: u32, account: &str) {
    close_matching(skip_pid, |path| {
        argus_service::admin::is_account_copy(path, identifier, account)
    });
}

/// Closes the Task Manager replacement's interface copies and the
/// administrator copies `admin_copy` accepts.
fn close_matching(skip_pid: u32, admin_copy: impl Fn(&Path) -> bool) {
    let self_pid = std::process::id();
    // A copy an update replaced while it ran is listed under its new name.
    let copies: Vec<(u32, ProcessBirthMs)> = process::find_by(|name| {
        let name = name.to_ascii_lowercase();
        name.starts_with("argus-taskmgr-ui") || name.starts_with("argus-admin")
    })
    .into_iter()
    .filter(|p| p.pid != self_pid && p.pid != skip_pid)
    .filter(|p| {
        details::image_path_of(p.pid).is_some_and(|path| {
            argus_service::taskmgr::is_interface_copy(Path::new(&path))
                || admin_copy(Path::new(&path))
        })
    })
    .map(|p| (p.pid, p.create_time))
    .collect();
    actions::end_and_wait(&copies, WAIT);
}
