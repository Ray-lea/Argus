use argus_app::commands as app_commands;
use argus_core::actions::{
    CoreChange, CoreLimits, IoPriority, MemoryPriority, Priority, TreeKillReport,
};
use argus_core::app_windows::WindowAction;
use argus_core::details::ProcessDetails;

use super::{HostShellPort, ServicePrivilegeRouter};
use crate::AppState;
use crate::native_runtime::Host;
use crate::updater;

pub fn desktop_shell() -> Option<crate::explorer::Identity> {
    app_commands::desktop_shell()
}

pub fn restart_explorer(pid: u32, create_time: i64) -> Result<(), crate::explorer::RestartError> {
    app_commands::restart_explorer(pid, create_time)
}

pub fn run_task(
    app: &Host,
    options: crate::tasks::TaskOptions,
) -> Result<(), crate::tasks::TaskError> {
    let owner = app
        .get_window("main")
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as usize);
    crate::tasks::launch_with(owner, options)
}

/// Opens Control Panel's User Accounts, as Task Manager's "Manage user
/// accounts" does. Started with the desktop's rights also when Argus is
/// elevated: Control Panel asks for elevation where a change needs it.
pub fn open_user_accounts(app: &Host) -> Result<(), crate::tasks::TaskError> {
    let owner = app
        .get_window("main")
        .and_then(|w| w.hwnd().ok())
        .map_or(0, |h| h.0 as usize);
    crate::tasks::launch(
        owner,
        "control.exe /name Microsoft.UserAccounts".into(),
        false,
    )
}

/// Signs a user out of the sessions the process list showed for them. Acts
/// with Argus's own rights: another user's session needs an elevated Argus.
pub fn sign_out_user(
    state: &AppState,
    user: String,
    domain: String,
    sessions: Vec<u32>,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::sign_out_user(&state.sampler, user, domain, sessions).map_err(Into::into)
}

pub fn task_manager_status() -> Result<argus_service::taskmgr::Status, String> {
    argus_service::taskmgr::status().map_err(|error| crate::errors::format_taskmgr_error(&error))
}

pub fn open_native_task_manager() -> Result<(), String> {
    argus_service::taskmgr::open_native()
        .map_err(|error| crate::errors::format_taskmgr_error(&error))
}

pub fn manage_task_manager(
    action: argus_service::taskmgr::ManageTaskmgrAction,
) -> Result<argus_service::taskmgr::Status, crate::help::Guided> {
    argus_service::taskmgr::manage(action).map_err(|failure| {
        log::warn!(
            "task manager {} failed {}",
            argus_core::diagnostics::action(action.as_str()),
            failure.log()
        );
        crate::errors::taskmgr_failure(&failure.error)
    })
}

pub fn set_interval(state: &AppState, ms: u64) {
    app_commands::set_interval(&state.sampler, ms);
}

pub fn set_paused(state: &AppState, paused: bool) {
    app_commands::set_paused(&state.sampler, paused);
}

/// Which process rows carry the counters only some optional columns and the
/// details pane show (`argus_core::ProcessExtra`); with `fill`, rows that
/// join are sampled at once. Only the interface calls it.
pub(crate) fn set_extra_counters(state: &AppState, rows: argus_core::ExtraCounters, fill: bool) {
    app_commands::set_extra_counters(&state.sampler, rows, fill);
}

pub(crate) fn set_process_user_names(state: &AppState, enabled: bool) {
    app_commands::set_process_user_names(&state.sampler, enabled);
}

/// Whether the programs that processes run have their signatures checked in
/// the background.
pub(crate) fn set_signature_checks(state: &AppState, checks: bool) {
    state
        .signatures
        .set_enabled(checks && state.signature_checks);
}

/// Checks a program file's signature, on the caller's worker thread.
pub(crate) fn check_signature(state: &AppState, path: &str) -> argus_core::Signature {
    argus_core::Signature::clone(&state.signatures.check(path))
}

pub fn process_details(pid: u32, create_time: Option<i64>, path: Option<String>) -> ProcessDetails {
    match create_time {
        Some(ct) => {
            app_commands::process_details_instance(pid, argus_core::ProcessBirthMs(ct), path)
        }
        None => app_commands::process_details(pid, path),
    }
}

/// Reads a disk's details, on the caller's worker thread. The read reaches the
/// disk's storage driver: it is made with the marker on disk (`disk_reads`),
/// so that a read which brings the system down is not made again by itself at
/// the next start.
pub fn disk_details(index: u32) -> argus_core::hardware::disk_details::DiskDetails {
    crate::disk_reads::read(index, || argus_service::disk_details(index))
}

pub fn kill_process(
    state: &AppState,
    pid: u32,
    create_time: i64,
    force: bool,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::kill_process(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        force,
    )
    .map_err(Into::into)
}

pub fn kill_process_tree(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<TreeKillReport, crate::app_command::HostActionError> {
    app_commands::kill_process_tree(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
    )
    .map_err(Into::into)
}

pub fn set_priority(
    state: &AppState,
    pid: u32,
    create_time: i64,
    priority: Priority,
) -> Result<Priority, crate::app_command::HostActionError> {
    app_commands::set_priority(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        priority,
    )
    .map_err(Into::into)
}

pub fn set_efficiency_mode(
    state: &AppState,
    pid: u32,
    create_time: i64,
    on: bool,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::set_efficiency_mode(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        on,
    )
    .map_err(Into::into)
}

pub fn set_io_priority(
    state: &AppState,
    pid: u32,
    create_time: i64,
    priority: IoPriority,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::set_io_priority(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        priority,
    )
    .map_err(Into::into)
}

pub fn set_memory_priority(
    state: &AppState,
    pid: u32,
    create_time: i64,
    priority: MemoryPriority,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::set_memory_priority(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        priority,
    )
    .map_err(Into::into)
}

/// Returns what the process is kept to afterwards: Windows may take a change
/// without following it.
pub fn set_cores(
    state: &AppState,
    pid: u32,
    create_time: i64,
    change: &CoreChange,
) -> Result<CoreLimits, crate::app_command::HostActionError> {
    app_commands::set_cores(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        change,
    )
    .map_err(Into::into)
}

pub fn set_suspended(
    state: &AppState,
    pid: u32,
    create_time: i64,
    suspend: bool,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::set_suspended(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        pid,
        create_time,
        suspend,
    )
    .map_err(Into::into)
}

/// Acts with Argus's own rights: the privileged service writes no dumps.
pub fn create_dump(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<String, crate::app_command::HostActionError> {
    app_commands::create_dump(state.elevated, pid, create_time).map_err(Into::into)
}

pub fn registered_debugger() -> Option<String> {
    app_commands::registered_debugger()
}

pub fn debug_process(
    state: &AppState,
    pid: u32,
    create_time: i64,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::debug_process(state.elevated, pid, create_time).map_err(Into::into)
}

pub fn control_process_window(
    state: &AppState,
    pid: u32,
    create_time: i64,
    window: Option<isize>,
    action: WindowAction,
) -> Result<(), crate::app_command::HostActionError> {
    app_commands::control_process_window(
        state.elevated,
        &state.sampler,
        &HostShellPort(None),
        pid,
        create_time,
        window,
        action,
    )
    .map_err(Into::into)
}

/// Opens Explorer with the file selected.
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    app_commands::reveal_in_explorer(&HostShellPort(None), path)
}

pub fn app_info(app: &Host) -> argus_app::commands::AppInfo {
    let state = app.app();
    argus_app::commands::AppInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        build: env!("ARGUS_VERSION").into(),
        build_kind: argus_app::config::build_kind(env!("ARGUS_VERSION"), cfg!(debug_assertions)),
        windows: crate::diagnostics::windows_version().map(str::to_owned),
        elevated: state.elevated,
        updated: std::env::args().any(|a| a == updater::UPDATED_ARG),
        task_manager: state.task_manager_start,
        portable: !cfg!(debug_assertions) && updater::status(app).portable,
        kernel_sensors_supported: crate::platform::KERNEL_SENSORS_SUPPORTED,
        board: argus_core::hardware::board_identity(),
    }
}
