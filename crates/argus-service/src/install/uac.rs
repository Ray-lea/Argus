use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use argus_core::tr;
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::INFINITE;
use windows::core::PCWSTR;

use super::health::{Health, OwnerStore, Record, ServiceStatus, directory, examine, status};
use super::scm::{Machine, ScmControl, binary, open, scm, unless_orphaned};
use super::tx::{
    clean, install_or_update, prepare_task_manager_update, restore_for_removal,
    restore_task_manager, unregister,
};
use crate::security;
use crate::util::{DAMAGED, OTHER_OWNER, Result, TASK_MANAGER_FOLLOW, io, message, wide, win};

static MANAGING: AtomicBool = AtomicBool::new(false);
pub(super) const LOCK_FILE: &str = "install.lock";
/// What `manage` and the elevated helper accept.
const ACTIONS: [&str; 5] = ["install", "update", "start", "uninstall", "repair"];

pub(crate) fn run_helper(action: &str, sid: &str) -> Result<()> {
    if !ACTIONS.contains(&action) {
        return Err(87);
    }
    // Uninstalling authorizes nobody, and an uninstaller may run as SYSTEM
    // (deployment tools do), whose SID is not a user account's.
    if action != "uninstall" {
        security::validate_sid(sid)?;
    }
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    if action == "uninstall" {
        return uninstall();
    }
    let manager = scm(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let existing = open(&manager, SERVICE_ALL_ACCESS)?;
    let dir = directory()?;
    let _parent = security::protect_directory(dir.parent().ok_or(87u32)?)?;
    // An orphaned registration is none; an installation takes its name back.
    let existing = unless_orphaned(existing, &manager, &dir, action == "install")?;
    match (action, &existing) {
        ("install", Some(_)) => return Err(1073),
        ("install", None) => {}
        (_, None) => return Err(1060),
        // Not another program's service of this name, whatever is asked.
        (_, Some(service)) => {
            binary(service, &dir)?;
        }
    }
    // A repair brings back a folder that is gone, as an installation makes it.
    if matches!(action, "install" | "repair") {
        let sd = security::directory_descriptor()?;
        if let Err(e) = unsafe {
            CreateDirectoryW(
                PCWSTR(wide(&dir.to_string_lossy()).as_ptr()),
                Some(&sd.attributes()),
            )
        } {
            let code = win(e);
            if code != 183 {
                return Err(code);
            }
        }
    }
    let guard = security::protect_directory(&dir)?;
    let lock = management_lock(&dir)?;
    let mut machine = Machine {
        manager: &manager,
        service: existing,
        dir: &dir,
    };
    // Whose the registered service is. Only a repair goes on without a
    // record: its elevation was confirmed as an installation's is, and it
    // authorizes `sid` as one does. Never a record that names another account.
    let reauthorize = action != "install"
        && match machine.record() {
            Record::Account(owner) if owner == sid => false,
            Record::Account(_) => return Err(OTHER_OWNER),
            Record::Unsafe(code) => return Err(code),
            Record::Unusable(code) => {
                argus_core::diagnostics::warn(
                    "service authorization record unusable",
                    format!("{}; action={action}", argus_core::diagnostics::code(code)),
                );
                if action != "repair" {
                    return Err(DAMAGED);
                }
                true
            }
        };
    let result = if action == "start" {
        machine.start()
    } else {
        if reauthorize {
            // As before a removal: the replacement was enabled for the
            // account the lost record named.
            restore_for_removal(&dir)?;
            machine.authorize(sid)?;
        } else {
            // An enabled replacement comes along and stays on: its files are
            // apart from the service's and its launcher does not need it.
            // Anything else is restored first: never retire service/recovery
            // files while IFEO still owns them.
            prepare_task_manager_update(
                action,
                &dir,
                |d| crate::taskmgr::follow_update(d).map_err(|_| TASK_MANAGER_FOLLOW),
                restore_task_manager,
            )?;
        }
        install_or_update(&mut machine, sid)
    };
    drop(lock);
    drop(guard);
    result
}

fn management_lock(dir: &Path) -> Result<fs::File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join(LOCK_FILE))
        .map_err(io)
        .inspect_err(|code| {
            argus_core::diagnostics::warn(
                "service management lock",
                format!(
                    "{}; path={}",
                    argus_core::diagnostics::code(*code),
                    argus_core::diagnostics::path(&dir.join(LOCK_FILE))
                ),
            )
        })
}

fn uninstall() -> Result<()> {
    let manager = scm(SC_MANAGER_CONNECT)?;
    let existing = open(&manager, SERVICE_ALL_ACCESS)?;
    let dir = directory()?;
    // Deleted first, leaving files without a registration: the rest goes on
    // as when another program deleted the service outright.
    let existing = unless_orphaned(existing, &manager, &dir, true)?;
    let protected = (|| {
        let parent = security::protect_directory(dir.parent().ok_or(87u32)?)?;
        let directory = security::protect_directory(&dir)?;
        Ok((parent, directory))
    })();
    let pins = match protected {
        Ok(pins) => Some(pins),
        Err(code) if crate::util::is_unsafe_path(code) || matches!(code, 2 | 3 | 5) => None,
        Err(code) => return Err(code),
    };
    // Healthy installations retain the same lock as install/update. A
    // damaged path cannot authorize those operations, but can still revoke.
    let lock = pins.as_ref().map(|_| management_lock(&dir)).transpose()?;
    // SCM owns this configuration. Do not read authorization records from a
    // damaged directory or execute any program stored there while removing it.
    if let Some(service) = &existing {
        binary(service, &dir)?;
    }
    if lock.is_some() {
        restore_for_removal(&dir)?;
    } else {
        crate::taskmgr::restore().map_err(|_| crate::taskmgr::maintenance_error(&dir))?;
    }
    let mut machine = Machine {
        manager: &manager,
        service: existing,
        dir: &dir,
    };
    // The files go only once the deletion is on disk: a crash could
    // otherwise bring back a registration that names a deleted image and
    // starts with Windows. A registration that another program's handle
    // keeps for now is marked for deletion there, and never starts again.
    if !unregister(&mut machine)? {
        return Ok(());
    }
    let Some(directory) = crate::cleanup::Directory::open(&dir)? else {
        return Ok(());
    };
    let removed = clean(&directory);
    drop(lock);
    drop(pins);
    directory.remove_file(LOCK_FILE)?;
    directory.remove_empty()?;
    removed
}

/// Brings an installed service to this executable, for the installer: it
/// already runs elevated after replacing argus.exe, so an update asks for
/// administrator rights once. The service stays with the account that
/// installed it, and an enabled task manager replacement follows along and
/// stays on. When this fails, Argus offers the service update when it starts.
///
/// A registered service whose image is gone comes back with the update: its
/// record still says whose it is. One whose record is gone stays as it is,
/// since nothing here says whom to authorize and the installer may run as
/// another account: Argus reports the damage and offers the repair when it
/// starts.
pub(crate) fn refresh() -> Result<()> {
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    let owner = {
        let manager = scm(SC_MANAGER_CONNECT)?;
        let Some(service) = open(&manager, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)? else {
            return Ok(());
        };
        let dir = directory()?;
        let image = match binary(&service, &dir) {
            // Not installed, as Argus says when it starts and offers to.
            Err(code) if code == crate::util::ORPHANED => return Ok(()),
            image => image?,
        };
        match examine(&dir, &image, &security::protect_present).1 {
            Health::Whole(owner) => owner,
            Health::Unsafe(code) => return Err(code),
            Health::Damaged(finding) => {
                argus_core::diagnostics::warn(
                    "privileged service installation damaged",
                    format!(
                        "{}; {}",
                        finding.damage.log(),
                        argus_core::diagnostics::code(finding.code)
                    ),
                );
                finding.owner.ok_or(DAMAGED)?
            }
        }
    };
    run_helper("update", &owner)
}

/// UAC belongs to this explicit settings action, never a background retry.
pub fn manage(action: &str) -> std::result::Result<ServiceStatus, String> {
    if !ACTIONS.contains(&action) {
        return Err(message(87));
    }
    if MANAGING.swap(true, Ordering::AcqRel) {
        return Err(tr!("service.busy"));
    }
    struct Busy;
    impl Drop for Busy {
        fn drop(&mut self) {
            crate::verified::global().invalidate();
            MANAGING.store(false, Ordering::Release);
        }
    }
    let _busy = Busy;
    let sid = crate::util::stage(
        "service management current account",
        security::current_sid(),
    )
    .map_err(message)?;
    if argus_core::privilege::is_elevated() {
        crate::util::stage("service management helper", run_helper(action, &sid))
            .map_err(message)?;
    } else {
        let executable = std::env::current_exe().map_err(|error| {
            argus_core::diagnostics::warn(
                "service helper executable",
                argus_core::diagnostics::io(&error),
            );
            error.to_string()
        })?;
        let parameters = format!("{} {action} {sid}", crate::INSTALL_ARG);
        let working = directory()
            .map_err(message)?
            .parent()
            .ok_or_else(|| message(87))?
            .to_path_buf();
        let exit = crate::uac::run(&crate::uac::Request {
            exe: &executable,
            parameters: &parameters,
            directory: Some(&working),
            timeout_ms: INFINITE,
            shell_stage: "service ShellExecuteExW (UAC)",
            exit_stage: Some("service GetExitCodeProcess"),
            collect_label: Some("privileged service elevated operation"),
        })
        .map_err(|err| match err {
            crate::uac::Error::Shell(code) | crate::uac::Error::ExitCode(code) => message(code),
            crate::uac::Error::NoProcessHandle | crate::uac::Error::Timeout => message(6),
            crate::uac::Error::ShellMessage(msg) | crate::uac::Error::ExitCodeMessage(msg) => msg,
        })?;
        if exit != 0 {
            return Err(message(exit));
        }
    }
    status()
}
