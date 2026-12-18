//! Application command use-cases orchestrated over core state and host ports.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use argus_core::actions;
use argus_core::actions::{
    ActionError, CpuSets, IoPriority, MemoryPriority, Priority, TreeKillReport,
};
#[cfg(windows)]
use argus_core::app_windows;
use argus_core::app_windows::WindowAction;
#[cfg(windows)]
use argus_core::connections;
use argus_core::connections::Connection;
#[cfg(windows)]
use argus_core::details;
use argus_core::details::ProcessDetails;
#[cfg(windows)]
use argus_core::filelock;
use argus_core::filelock::LockReport;
use argus_core::history::{self, HistoryUsage};
use argus_core::i18n::Locale;
use argus_core::rules::ProcessRule;
use argus_core::services::{ServiceAction, ServiceCatalog, ServiceInfo, StartType};
#[cfg(windows)]
use argus_core::startup;
use argus_core::startup::StartupItem;
use argus_core::{ProcessBirthMs, os_message, tr};

use crate::config::{BuildKind, manifest};
use crate::explorer::{self, RestartError};
use crate::ports::{
    GraphicsPort, KernelSensorError, PrivilegeRouter, PrivilegedOperation, PrivilegedReply,
    PrivilegedRoute, ShellPort,
};
use crate::preferences::Preferences;
use crate::sampler::{ClearHistoryError, Control, Sampler, StorageController};
use crate::settings::transfer::{self, ImportedConfig, TransferError, TransferOp};
use crate::settings::{
    BACKGROUND_INTERVALS, DesktopMonitorPatch, GraphicsAdapter, HistoryLeftBehind,
    HistoryOptionsPatch, Language, Settings, SettingsStore, TaskbarMonitorPatch, Theme,
    ThresholdsPatch, TrayPatch, Unsaved,
};
use crate::tasks::TaskError;

static OUTDATED_LOGGED: AtomicBool = AtomicBool::new(false);
static SENSOR_CHANGE: AtomicBool = AtomicBool::new(false);

/// Application-layer failure independent of UI-only errors (such as hotkeys or updater transport).
#[derive(Debug, Clone)]
pub enum AppActionError {
    Action(ActionError),
    ServiceOutdated,
    AccessDeniedPrivileged,
    Task(TaskError),
    Restart(RestartError),
    /// The privileged service could not be asked: why, in the words the host
    /// has for it.
    Routing(String),
    Message(String),
}

impl From<ActionError> for AppActionError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

impl From<TaskError> for AppActionError {
    fn from(error: TaskError) -> Self {
        Self::Task(error)
    }
}

impl From<RestartError> for AppActionError {
    fn from(error: RestartError) -> Self {
        Self::Restart(error)
    }
}

impl From<String> for AppActionError {
    fn from(error: String) -> Self {
        Self::Message(error)
    }
}

impl AppActionError {
    pub fn diagnostic(&self) -> Cow<'static, str> {
        match self {
            Self::Action(error) => error.diagnostic(),
            Self::ServiceOutdated => "privileged service protocol incompatible".into(),
            Self::AccessDeniedPrivileged => "access denied with administrator rights".into(),
            Self::Task(error) => format!("task error {:?} ({})", error.kind, error.code).into(),
            Self::Restart(_) => "explorer restart error".into(),
            Self::Routing(message) | Self::Message(message) => {
                argus_core::diagnostics::failure(message)
            }
        }
    }
}

/// What the application is, which the host knows of itself. The strings are
/// owned: a test's fixture names a version and a system of its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    /// The release version, for comparisons.
    pub version: String,
    /// The version shown: a build that is not of a release adds its commit
    /// (`build-support/build-version.rs`).
    pub build: String,
    pub build_kind: BuildKind,
    pub windows: Option<String>,
    pub elevated: bool,
    /// Relaunched by the installer of an update.
    pub updated: bool,
    /// Started by the task manager replacement: the system may be struggling,
    /// so the UI holds back what is not urgent.
    pub task_manager: bool,
    /// The standalone exe of a release or test build, which the interface
    /// tells what it lacks beside the installed version. Not a development
    /// build: it is no download either.
    pub portable: bool,
    /// Whether embedded PawnIO CPU/board sensor modules support this target.
    pub kernel_sensors_supported: bool,
}

/// What deleting a service came to: gone, or `pending` until it has
/// stopped and every handle to it is closed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServiceDeletion {
    pub pending: bool,
}

/// What the history keeps, and where: the settings show the folder and
/// whether it is the default one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HistoryUsageView {
    #[serde(flatten)]
    pub usage: HistoryUsage,
    pub dir: String,
    pub default_dir: String,
    pub custom: bool,
    /// Why the records do not reach the folder, while the recorder keeps
    /// failing to write there.
    pub not_saved: Option<history::WriteFailure>,
}

pub struct HistoryLocation<'a> {
    pub path: &'a RwLock<PathBuf>,
    pub default: &'a Path,
    pub recording_allowed: bool,
}

impl HistoryLocation<'_> {
    pub fn read(&self) -> std::sync::RwLockReadGuard<'_, PathBuf> {
        self.path.read().unwrap_or_else(|e| e.into_inner())
    }

    pub fn write(&self) -> std::sync::RwLockWriteGuard<'_, PathBuf> {
        self.path.write().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn desktop_shell() -> Option<explorer::Identity> {
    explorer::current()
}

pub fn restart_explorer(pid: u32, create_time: i64) -> Result<(), RestartError> {
    explorer::restart(pid, ProcessBirthMs::from_raw(create_time))
}

pub fn set_interval(sampler: &Sampler, ms: u64) {
    let ms = ms.clamp(250, 10_000);
    sampler.send(Control::SetInterval(Duration::from_millis(ms)));
}

pub fn set_paused(sampler: &Sampler, paused: bool) {
    sampler.send(Control::SetPaused(paused));
}

pub fn set_extra_counters(sampler: &Sampler, rows: argus_core::ExtraCounters, fill: bool) {
    sampler.send(Control::SetExtraCounters { rows, fill });
}

pub fn process_details(pid: u32, path: Option<String>) -> ProcessDetails {
    process_details_instance(pid, ProcessBirthMs::PENDING, path)
}

pub fn process_details_instance(
    pid: u32,
    create_time: ProcessBirthMs,
    path: Option<String>,
) -> ProcessDetails {
    #[cfg(windows)]
    {
        details::query_instance(pid, create_time, path.as_deref())
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, path);
        ProcessDetails::default()
    }
}

pub fn sign_out_user(
    sampler: &Sampler,
    user: String,
    domain: String,
    sessions: Vec<u32>,
) -> Result<(), AppActionError> {
    #[cfg(windows)]
    let raw = argus_core::sessions::sign_out(&user, &domain, &sessions);
    #[cfg(not(windows))]
    let raw = {
        let _ = (user, domain, sessions);
        unsupported()
    };
    let result = action_result("sign out user", "local", raw.map_err(AppActionError::from));
    sampler.send(Control::Refresh);
    result
}

/// A denial with administrator rights in hand: the target guards itself.
pub fn guarded<T>(
    with_rights: bool,
    result: Result<T, AppActionError>,
) -> Result<T, AppActionError> {
    result.map_err(|e| match e {
        AppActionError::Action(ActionError::AccessDenied) if with_rights => {
            AppActionError::AccessDeniedPrivileged
        }
        e => e,
    })
}

pub fn action_result<T>(
    operation: &'static str,
    source: &'static str,
    result: Result<T, AppActionError>,
) -> Result<T, AppActionError> {
    if let Err(error) = &result {
        argus_core::diagnostics::warn(
            operation,
            format!("source={source}; {}", error.diagnostic()),
        );
    }
    result
}

/// What an operation comes to once the service has `routed` it.
pub fn settle<T>(
    routed: PrivilegedRoute,
    replied: impl FnOnce(PrivilegedReply) -> Option<T>,
    local: impl FnOnce() -> Result<T, ActionError>,
) -> Result<T, AppActionError> {
    match routed {
        PrivilegedRoute::Absent => local().map_err(AppActionError::from),
        PrivilegedRoute::Outdated => {
            if !OUTDATED_LOGGED.swap(true, Ordering::Relaxed) {
                log::warn!("privileged service: incompatible protocol; acting with own rights");
            }
            outdated(local())
        }
        PrivilegedRoute::Replied(reply) => match *reply {
            PrivilegedReply::Error(e) => Err(AppActionError::from(e)),
            reply => replied(reply).ok_or(AppActionError::Action(ActionError::UnexpectedReply)),
        },
    }
}

/// The outdated service refused the operation without running it, so it ran
/// here: where Argus's own rights fall short, updating the service helps, and
/// the UI offers it.
fn outdated<T>(result: Result<T, ActionError>) -> Result<T, AppActionError> {
    result.map_err(|e| match e {
        ActionError::AccessDenied => AppActionError::ServiceOutdated,
        e => AppActionError::from(e),
    })
}

pub fn done(reply: PrivilegedReply) -> Option<()> {
    matches!(reply, PrivilegedReply::Done).then_some(())
}

fn operation_name(operation: &PrivilegedOperation) -> &'static str {
    match operation {
        PrivilegedOperation::Terminate { .. } => "terminate process",
        PrivilegedOperation::Priority { .. } => "set process priority",
        PrivilegedOperation::Efficiency { .. } => "set process efficiency",
        PrivilegedOperation::IoPriority { .. } => "set process I/O priority",
        PrivilegedOperation::MemoryPriority { .. } => "set process memory priority",
        PrivilegedOperation::CpuSets { .. } => "set process CPU sets",
        PrivilegedOperation::Suspend { .. } => "suspend or resume process",
        PrivilegedOperation::ControlService { .. } => "control Windows service",
        PrivilegedOperation::ServiceStartType { .. } => "set service start type",
        PrivilegedOperation::DeleteService { .. } => "delete Windows service",
        PrivilegedOperation::ServiceStartTypeRegistry { .. } => {
            "set packaged service start type in registry"
        }
        PrivilegedOperation::CloseConnection { .. } => "close TCP connection",
        PrivilegedOperation::SetDeviceState { .. } => "enable or disable device",
        PrivilegedOperation::RemoveDevice { .. } => "remove device",
        PrivilegedOperation::RescanDevices { .. } => "rescan devices",
        PrivilegedOperation::InstallDriver { .. } => "install device driver",
        PrivilegedOperation::RollbackDriver { .. } => "roll back device driver",
        PrivilegedOperation::SetWakeArmed { .. } => "change device wake setting",
    }
}

/// Runs `operation` through [`PrivilegeRouter`] when not elevated, else `local`
/// with Argus's own rights.
pub fn privileged<T>(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    operation: PrivilegedOperation,
    replied: impl FnOnce(PrivilegedReply) -> Option<T>,
    local: impl FnOnce() -> Result<T, ActionError>,
) -> Result<T, AppActionError> {
    let name = operation_name(&operation);
    let guards = guards_itself(&operation);
    if elevated {
        return action_result(
            name,
            "local elevated",
            guarded(guards, local().map_err(AppActionError::from)),
        );
    }
    let routed = router.route(&operation).map_err(AppActionError::Routing);
    let routed = action_result(name, "service routing", routed)?;
    let (source, with_rights) = match &routed {
        PrivilegedRoute::Absent => ("local fallback (no service)", false),
        PrivilegedRoute::Outdated => ("local fallback (incompatible service)", false),
        PrivilegedRoute::Replied(_) => ("privileged service", true),
    };
    let result = settle(routed, replied, local);
    action_result(name, source, guarded(guards && with_rights, result))
}

/// Whether a denial of `operation` with administrator rights (elevated, or
/// through the service) means the target guards itself
/// ([`AppActionError::AccessDeniedPrivileged`]): processes and services,
/// which have texts that say so instead of suggesting rights already held.
/// Closing a connection keeps the general denial.
fn guards_itself(operation: &PrivilegedOperation) -> bool {
    match operation {
        PrivilegedOperation::Terminate { .. }
        | PrivilegedOperation::Priority { .. }
        | PrivilegedOperation::Efficiency { .. }
        | PrivilegedOperation::IoPriority { .. }
        | PrivilegedOperation::MemoryPriority { .. }
        | PrivilegedOperation::CpuSets { .. }
        | PrivilegedOperation::Suspend { .. }
        | PrivilegedOperation::ControlService { .. }
        | PrivilegedOperation::ServiceStartType { .. }
        | PrivilegedOperation::DeleteService { .. }
        | PrivilegedOperation::ServiceStartTypeRegistry { .. } => true,
        PrivilegedOperation::CloseConnection { .. }
        | PrivilegedOperation::SetDeviceState { .. }
        | PrivilegedOperation::RemoveDevice { .. }
        | PrivilegedOperation::RescanDevices { .. }
        | PrivilegedOperation::InstallDriver { .. }
        | PrivilegedOperation::RollbackDriver { .. }
        | PrivilegedOperation::SetWakeArmed { .. } => false,
    }
}

/// What an action answers where nothing carries it out: never a success,
/// and the variant the interface can tell from a failed attempt.
#[cfg(not(windows))]
fn unsupported<T>() -> Result<T, ActionError> {
    Err(ActionError::UnsupportedPlatform)
}

fn terminate_local(
    pid: u32,
    create_time: ProcessBirthMs,
    force: bool,
    quiet_denied: bool,
) -> Result<(), ActionError> {
    #[cfg(windows)]
    {
        if quiet_denied {
            actions::terminate_quiet_denied(pid, create_time, force)
        } else {
            actions::terminate(pid, create_time, force)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, create_time, force, quiet_denied);
        unsupported()
    }
}

fn terminate(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: ProcessBirthMs,
    force: bool,
) -> Result<(), AppActionError> {
    if pid == std::process::id() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    explorer::check_termination(pid).map_err(AppActionError::from)?;
    // When running un-elevated, try terminating ordinary user-owned processes
    // locally first so a stalled privileged service cannot block ending our own
    // processes; escalate via the service only when local rights are denied.
    #[cfg(windows)]
    let preflight_err = if !elevated {
        match terminate_local(pid, create_time, force, true) {
            Ok(()) => return Ok(()),
            Err(error @ (ActionError::NotFound | ActionError::Refused | ActionError::Critical)) => {
                return action_result(
                    "terminate process",
                    "local",
                    Err(AppActionError::Action(error)),
                );
            }
            Err(error) => Some(error),
        }
    } else {
        None
    };
    #[cfg(not(windows))]
    let preflight_err: Option<ActionError> = None;
    privileged(
        elevated,
        router,
        PrivilegedOperation::Terminate { pid, create_time },
        done,
        || {
            if let Some(error) = preflight_err {
                Err(error)
            } else {
                terminate_local(pid, create_time, force, false)
            }
        },
    )
}

pub fn kill_process(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    force: bool,
) -> Result<(), AppActionError> {
    let result = terminate(
        elevated,
        router,
        pid,
        ProcessBirthMs::from_raw(create_time),
        force,
    );
    sampler.send(Control::Refresh);
    result
}

pub fn kill_process_tree(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
) -> Result<TreeKillReport, AppActionError> {
    explorer::check_termination(pid).map_err(AppActionError::from)?;
    #[cfg(windows)]
    let result = {
        let mut stalled_routing: Option<String> = None;
        actions::terminate_tree_with(
            pid,
            ProcessBirthMs::from_raw(create_time),
            |pid, created| {
                if let Some(reason) = &stalled_routing {
                    if pid == std::process::id() {
                        return Err(AppActionError::Action(ActionError::Refused));
                    }
                    explorer::check_termination(pid).map_err(AppActionError::from)?;
                    return match terminate_local(pid, created, false, true) {
                        Ok(()) => Ok(()),
                        Err(ActionError::AccessDenied) => action_result(
                            "terminate process",
                            "service routing",
                            Err(AppActionError::Routing(reason.clone())),
                        ),
                        Err(error) => action_result(
                            "terminate process",
                            "local fallback (service stalled)",
                            Err(AppActionError::from(error)),
                        ),
                    };
                }
                let res = terminate(elevated, router, pid, created, false);
                if let Err(AppActionError::Routing(reason)) = &res {
                    stalled_routing = Some(reason.clone());
                }
                res
            },
            |err| {
                (
                    matches!(err, AppActionError::Action(ActionError::CriticalityUnknown)),
                    matches!(err, AppActionError::ServiceOutdated),
                )
            },
        )
    };
    #[cfg(not(windows))]
    let result = {
        let _ = (elevated, router, pid, create_time);
        unsupported().map_err(AppActionError::from)
    };
    sampler.send(Control::Refresh);
    result
}

pub fn set_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: Priority,
) -> Result<Priority, AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Priority {
            pid,
            create_time,
            priority,
        },
        |reply| match reply {
            PrivilegedReply::Priority(p) => Some(p),
            _ => None,
        },
        || {
            #[cfg(windows)]
            {
                actions::set_priority(pid, create_time, priority)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_efficiency_mode(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    on: bool,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Efficiency {
            pid,
            create_time,
            on,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_efficiency_mode(pid, create_time, on)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, on);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_io_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: IoPriority,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::IoPriority {
            pid,
            create_time,
            priority,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_io_priority(pid, create_time, priority).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_memory_priority(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    priority: MemoryPriority,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::MemoryPriority {
            pid,
            create_time,
            priority,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_memory_priority(pid, create_time, priority).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, priority);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_cpu_sets(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    sets: CpuSets,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::CpuSets {
            pid,
            create_time,
            sets,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_cpu_sets(pid, create_time, sets).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, sets);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_suspended(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    pid: u32,
    create_time: i64,
    suspend: bool,
) -> Result<(), AppActionError> {
    let create_time = ProcessBirthMs::from_raw(create_time);
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::Suspend {
            pid,
            create_time,
            suspend,
        },
        done,
        || {
            #[cfg(windows)]
            {
                actions::set_suspended(pid, create_time, suspend)
            }
            #[cfg(not(windows))]
            {
                let _ = (pid, create_time, suspend);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn create_dump(elevated: bool, pid: u32, create_time: i64) -> Result<String, AppActionError> {
    #[cfg(windows)]
    {
        action_result(
            "create memory dump",
            if elevated { "local elevated" } else { "local" },
            guarded(
                elevated,
                argus_core::dump::create(pid, ProcessBirthMs::from_raw(create_time))
                    .map_err(AppActionError::from),
            ),
        )
        .map(|path| path.to_string_lossy().into_owned())
    }
    #[cfg(not(windows))]
    {
        let _ = (elevated, pid, create_time);
        unsupported().map_err(AppActionError::from)
    }
}

pub fn registered_debugger() -> Option<String> {
    #[cfg(windows)]
    {
        argus_core::debugger::registered()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn debug_process(elevated: bool, pid: u32, create_time: i64) -> Result<(), AppActionError> {
    #[cfg(windows)]
    {
        action_result(
            "debug process",
            if elevated { "local elevated" } else { "local" },
            guarded(
                elevated,
                argus_core::debugger::attach(pid, ProcessBirthMs::from_raw(create_time))
                    .map_err(AppActionError::from),
            ),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (elevated, pid, create_time);
        unsupported().map_err(AppActionError::from)
    }
}

/// Performs `action` on the window `window` names (the one the menu showed),
/// or without one on the process's front-most taskbar window.
pub fn control_process_window(
    elevated: bool,
    sampler: &Sampler,
    shell: &dyn ShellPort,
    pid: u32,
    create_time: i64,
    window: Option<isize>,
    action: WindowAction,
) -> Result<(), AppActionError> {
    if shell.windows_system_pointer_ignored() {
        return Err(AppActionError::Action(ActionError::Refused));
    }
    #[cfg(windows)]
    let raw = app_windows::control(pid, ProcessBirthMs::from_raw(create_time), window, action);
    #[cfg(not(windows))]
    let raw = {
        let _ = (pid, create_time, window);
        unsupported()
    };
    let result = action_result(
        "control process window",
        if elevated { "local elevated" } else { "local" },
        guarded(elevated, raw.map_err(AppActionError::from)),
    );
    if result.is_ok() && action == WindowAction::Close {
        sampler.send(Control::Refresh);
    }
    result
}

pub fn reveal_in_explorer(shell: &dyn ShellPort, path: String) -> Result<(), String> {
    shell.reveal_in_explorer(&path)
}

/// Switches the language at once; the change is left to save
/// (`SettingsStore::save`) off the interface thread.
pub fn set_language(
    store: &SettingsStore,
    shell: &dyn ShellPort,
    language: Language,
    apply_catalog: impl FnOnce(Locale),
) -> Unsaved {
    let unsaved = store.change(move |s| s.language = language);
    apply_catalog(language.resolve());
    shell.apply_language();
    unsaved
}

/// Switches the theme at once; the change is left to save
/// (`SettingsStore::save`) off the interface thread.
pub fn set_theme(store: &SettingsStore, shell: &dyn ShellPort, theme: Theme) -> Unsaved {
    let unsaved = store.change(move |s| s.theme = theme);
    shell.apply_theme(theme);
    unsaved
}

pub fn complete_onboarding(store: &SettingsStore, version: u32) -> Result<(), String> {
    store
        .update(|s| s.onboarding = s.onboarding.max(version))
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

pub fn set_whats_new(store: &SettingsStore, enabled: bool) -> Result<(), String> {
    store
        .update(|s| s.whats_new = enabled)
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

pub fn set_update_notify(store: &SettingsStore, enabled: bool) -> Result<(), String> {
    store
        .update(|s| s.update_notify = enabled)
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

pub fn set_hardware_acceleration(
    store: &SettingsStore,
    graphics: &dyn GraphicsPort,
    enabled: bool,
) -> Result<(), String> {
    let updated = store
        .update(|s| s.hardware_acceleration = enabled)
        .map_err(|e| os_message::io_error(&e))?;
    log::info!("hardware acceleration set; enabled={enabled}");
    graphics.apply(&updated);
    Ok(())
}

pub fn set_graphics_adapter(
    store: &SettingsStore,
    graphics: &dyn GraphicsPort,
    adapter: GraphicsAdapter,
    log_id: &str,
) -> Result<(), String> {
    let updated = store
        .update(|s| s.graphics_adapter = adapter)
        .map_err(|e| os_message::io_error(&e))?;
    log::info!("graphics adapter set; adapter={log_id}");
    graphics.apply(&updated);
    Ok(())
}

pub fn note_version_seen(store: &SettingsStore, version: &str) -> Result<(), String> {
    if store.get().seen_version != version {
        store
            .update(|s| s.seen_version = version.into())
            .map_err(|e| os_message::io_error(&e))?;
    }
    Ok(())
}

pub fn set_close_to_tray(store: &SettingsStore, value: bool) -> Result<(), String> {
    store
        .update(|s| s.close_to_tray = value)
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

/// Exports current in-memory settings and preferences to `path`.
pub fn export_config(
    store: &SettingsStore,
    preferences: &Preferences,
    app_version: &str,
    now: time::OffsetDateTime,
    path: &Path,
) -> Result<(), (TransferOp, TransferError)> {
    let settings = store.get();
    let bytes = transfer::export(&settings, preferences, app_version, now).map_err(|error| {
        (
            TransferOp::Export,
            TransferError::from(std::io::Error::other(error)),
        )
    })?;
    transfer::write_file(path, &bytes).map_err(|error| (TransferOp::Export, error))
}

/// Reads and validates a configuration file from `path` without modifying state.
pub fn read_config_import(path: &Path) -> Result<ImportedConfig, (TransferOp, TransferError)> {
    transfer::read_file(path).map_err(|error| (TransferOp::ImportRead, error))
}

/// Merges `imported` over `store`'s local-only fields and persists atomically,
/// returning the pre-import settings snapshot for rollback if a later step fails.
pub fn apply_imported_settings(
    store: &SettingsStore,
    imported: &Settings,
) -> Result<Settings, (TransferOp, TransferError)> {
    let mut previous = None;
    store
        .update(|current| {
            previous = Some(current.clone());
            *current = transfer::merge_settings(imported, current);
        })
        .map_err(|error| (TransferOp::ImportApply, TransferError::from(error)))?;
    Ok(previous.expect("captured before update"))
}

/// Restores `previous` settings after a post-settings import step failed.
pub fn rollback_imported_settings(store: &SettingsStore, previous: Settings) {
    if let Err(error) = store.update(|current| *current = previous) {
        argus_core::diagnostics::warn(
            "rollback imported settings",
            argus_core::diagnostics::io(&error),
        );
    }
}

/// Saves whether AI clients are answered; `apply` opens or closes the pipe.
pub fn set_ai_access(
    store: &SettingsStore,
    value: bool,
    apply: impl FnOnce(bool),
) -> Result<(), String> {
    store
        .update(|s| s.ai_access = value)
        .map_err(|e| os_message::io_error(&e))?;
    apply(value);
    Ok(())
}

/// Saves the tray's settings `patch` gives; the icon follows at once.
pub fn set_tray(
    store: &SettingsStore,
    shell: &dyn ShellPort,
    patch: TrayPatch,
) -> Result<(), String> {
    let saved = store
        .update(|s| {
            if let Some(visible) = patch.visible {
                s.tray_visible = visible;
            }
            if let Some(icon) = patch.icon {
                s.tray_icon = icon;
            }
            if let Some(card) = patch.card {
                s.tray_card = card;
            }
            if let Some(menu) = patch.menu {
                s.tray_menu = menu;
            }
        })
        .map_err(|e| os_message::io_error(&e))?;
    shell.apply_tray(&saved);
    Ok(())
}

pub fn set_desktop_monitor(
    store: &SettingsStore,
    patch: DesktopMonitorPatch,
) -> Result<(), String> {
    if !patch.valid() {
        return Err(tr!("app.invalidRequest"));
    }
    store
        .update(|s| patch.apply(&mut s.desktop_monitor))
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

pub fn set_taskbar_monitor(
    store: &SettingsStore,
    shell: &dyn ShellPort,
    patch: TaskbarMonitorPatch,
) -> Result<(), String> {
    if !patch.valid() {
        return Err(tr!("app.invalidRequest"));
    }
    let saved = store
        .update(|s| patch.apply(&mut s.taskbar_monitor))
        .map_err(|e| os_message::io_error(&e))?;
    shell.apply_taskbar_monitor(&saved.taskbar_monitor);
    Ok(())
}

/// Validates and saves threshold overrides for monitor and tray colour bands.
pub fn set_thresholds(store: &SettingsStore, patch: ThresholdsPatch) -> Result<(), String> {
    if !patch.valid() {
        return Err(tr!("app.invalidRequest"));
    }
    store
        .update(|s| patch.apply(&mut s.thresholds))
        .map_err(|e| os_message::io_error(&e))?;
    Ok(())
}

pub fn set_background_intervals(
    store: &SettingsStore,
    sampler: &Sampler,
    minimized: u64,
    tray: u64,
) -> Result<(), String> {
    if ![minimized, tray]
        .iter()
        .all(|ms| BACKGROUND_INTERVALS.contains(ms))
    {
        return Err(tr!("host.invalidInterval"));
    }
    let saved = store
        .update(|s| {
            s.minimized_interval = minimized;
            s.tray_interval = tray;
        })
        .map_err(|e| os_message::io_error(&e))?;
    sampler.send(saved.background_intervals());
    Ok(())
}

pub fn set_rules(
    store: &SettingsStore,
    sampler: &Sampler,
    rules: Vec<ProcessRule>,
    apply_rules: impl FnOnce(Vec<ProcessRule>),
) -> Result<(), String> {
    store
        .update(|s| s.rules = rules.clone())
        .map_err(|e| os_message::io_error(&e))?;
    apply_rules(rules);
    sampler.send(Control::Refresh);
    Ok(())
}

// ---- History --------------------------------------------------------------------

pub fn history_range(dir: &Path) -> Option<(i64, i64)> {
    history::range(dir)
}

pub fn history_points(
    dir: &Path,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> history::HistorySeries {
    history::series(dir, from, to, bucket, origin, &keys)
}

pub fn history_events(dir: &Path, from: i64, to: i64) -> Result<history::HistoryEvents, String> {
    history::events(dir, from, to).ok_or_else(|| tr!("app.invalidRequest"))
}

pub fn history_channels(dir: &Path, from: i64, to: i64) -> Vec<history::HistoryChannel> {
    history::channels(dir, from, to)
}

pub fn history_frame(dir: &Path, ts: i64) -> Option<history::HistoryFrame> {
    history::frame(dir, ts)
}

pub fn history_table(
    dir: &Path,
    from: i64,
    to: i64,
    trend: String,
    points: usize,
) -> Result<history::HistoryTable, String> {
    if points > 4096 || !matches!(trend.as_str(), "cpu" | "mem" | "disk" | "net" | "gpu") {
        return Err(tr!("app.invalidRequest"));
    }
    Ok(history::table(dir, from, to, &trend, points))
}

pub fn history_usage(store: &SettingsStore, location: &HistoryLocation<'_>) -> HistoryUsageView {
    let path = location.read().clone();
    HistoryUsageView {
        usage: history::usage_with(&path, store.get().history_options()),
        dir: path.display().to_string(),
        default_dir: location.default.display().to_string(),
        custom: path != location.default,
        not_saved: history::write_failure(&path),
    }
}

/// Typed failure for process-watch commands before desktop catalog translation.
#[derive(Debug)]
pub enum WatchCommandError {
    Unavailable,
    Watch(argus_core::watch::WatchError),
}

/// Typed failure for history settings and storage commands before desktop
/// catalog translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryCommandError {
    InvalidRequest,
    SamplerStalled,
    Save,
    Directory,
    /// This run is elevated and can write the folder, but Argus started with
    /// the account's standard rights could not (GitHub issue 327).
    StandardRights,
    Move,
    Open,
    Clear,
    /// The saved settings could not be read at start
    /// (`SettingsStore::unread`): the folder they name is unknown.
    SettingsUnread,
}

pub fn watch_process(
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    action: argus_core::watch::WatchAction,
) -> Result<Option<argus_core::watch::WatchView>, WatchCommandError> {
    let history_dir = location.read();
    let (tx, rx) = std::sync::mpsc::channel();
    sampler.send(Control::Watch(history_dir.clone(), action, tx));
    let result = rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|_| WatchCommandError::Unavailable)?;
    drop(history_dir);
    result.map_err(WatchCommandError::Watch)
}

#[allow(clippy::too_many_arguments)]
pub fn watch_points(
    dir: &Path,
    pid: u32,
    create_time: i64,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> Result<history::HistorySeries, WatchCommandError> {
    let query = argus_core::watch::SeriesQuery {
        pid,
        create_time: ProcessBirthMs::from_raw(create_time),
        from,
        to,
        bucket,
        origin,
        keys,
    };
    argus_core::watch::WatchRecorder::query_series(dir, &query)
        .map_err(|_| WatchCommandError::Watch(argus_core::watch::WatchError::Missing))
}

pub fn set_history_enabled(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    enabled: bool,
) -> Result<(), String> {
    let path = location.write();
    store
        .update(|s| s.history = enabled)
        .map_err(|e| os_message::io_error(&e))?;
    sampler.send(Control::SetHistoryDir(
        (enabled && location.recording_allowed).then(|| path.clone()),
    ));
    Ok(())
}

pub fn set_history_options(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    options: HistoryOptionsPatch,
) -> Result<(), HistoryCommandError> {
    if !options.valid() {
        return Err(HistoryCommandError::InvalidRequest);
    }
    let path = location.write();
    let saved = store
        .update(|s| options.apply(s))
        .map_err(|_| HistoryCommandError::Save)?;
    if location.recording_allowed {
        sampler.send(Control::SetHistoryOptions(
            path.clone(),
            saved.history_options(),
        ));
    }
    Ok(())
}

/// Changes the history folder, moving the records along when asked. What
/// the folder given up kept of them is told back.
pub fn history_move(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
    dir: String,
    move_records: bool,
) -> Result<Option<HistoryLeftBehind>, HistoryCommandError> {
    // The folder in use stands in for the one the unread settings name:
    // nothing moves from it.
    if store.unread() {
        return Err(HistoryCommandError::SettingsUnread);
    }
    let mut current = location.write();
    let saved = store.get();
    let requested = (!dir.is_empty()).then(|| PathBuf::from(dir));
    let destination = match &requested {
        Some(path) => path.clone(),
        None => location.default.to_path_buf(),
    };
    if destination == *current && requested.is_none() {
        store
            .update(|s| s.history_dir = None)
            .map_err(|_| HistoryCommandError::Save)?;
        return Ok(None);
    }
    let destination = history::select_directory(&current, location.default, requested.as_deref())
        .map_err(|e| {
        if history::denied_to_standard_rights(&e) {
            argus_core::diagnostics::file_failure(
                "history directory denied to standard rights",
                &destination,
                &e,
            );
            HistoryCommandError::StandardRights
        } else {
            argus_core::diagnostics::file_failure("history validate directory", &destination, &e);
            HistoryCommandError::Directory
        }
    })?;
    let previous = current.clone();
    StorageController::pause_history(
        sampler,
        &current,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
    )
    .map_err(|_| HistoryCommandError::SamplerStalled)?;
    let requested = requested.map(|_| destination.clone());
    let mut save_failed = false;
    let save = || {
        store
            .update(|s| s.history_dir = requested)
            .inspect_err(|_| save_failed = true)
    };
    let result = if move_records {
        history::move_records(&current, &destination, save).map(|moved| moved.left_behind)
    } else {
        save().map(|_| 0)
    };
    if result.is_ok() {
        *current = destination;
    }
    StorageController::resume_history(
        sampler,
        &current,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
        move_records || result.is_err(),
    );
    let left_behind = result.map_err(|e| {
        argus_core::diagnostics::file_failure("history move", &current, &e);
        if save_failed {
            HistoryCommandError::Save
        } else {
            HistoryCommandError::Move
        }
    })?;
    Ok((left_behind > 0).then(|| HistoryLeftBehind {
        dir: previous.display().to_string(),
        files: left_behind,
    }))
}

pub fn history_open_dir(shell: &dyn ShellPort, dir: &Path) -> Result<(), HistoryCommandError> {
    shell
        .open_folder(dir)
        .map_err(|_| HistoryCommandError::Open)
}

pub fn set_kernel_sensors(
    store: &SettingsStore,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    enabled: bool,
    replace: bool,
) -> Result<(), KernelSensorError> {
    if SENSOR_CHANGE.swap(true, Ordering::AcqRel) {
        return Err(tr!("sensorSetup.busy").into());
    }
    struct Change;
    impl Drop for Change {
        fn drop(&mut self) {
            SENSOR_CHANGE.store(false, Ordering::Release);
        }
    }
    let _change = Change;
    if enabled {
        router
            .ensure_kernel_sensors_ready(replace)
            .inspect_err(|error| {
                if error.reboot_required
                    && let Err(e) = store.update(|settings| settings.sensor_setup_pending = true)
                {
                    argus_core::diagnostics::warn(
                        "sensor setup reminder save",
                        format!("kind={:?}", e.kind()),
                    );
                }
                argus_core::diagnostics::warn(
                    "kernel sensor preparation failed",
                    format!(
                        "{}; replace={replace}; PawnIO state after failure: {}",
                        argus_core::diagnostics::failure(&error.message),
                        router.kernel_sensors_diagnostic_status()
                    ),
                );
            })?;
    }
    store
        .update(|s| {
            s.kernel_sensors = enabled;
            s.sensor_setup_pending = false;
        })
        .map_err(|e| os_message::io_error(&e))?;
    sampler.send(Control::SetKernelSensors(enabled));
    Ok(())
}

pub fn clear_history(
    store: &SettingsStore,
    sampler: &Sampler,
    location: &HistoryLocation<'_>,
) -> Result<(), HistoryCommandError> {
    // The folder in use stands in for the one the unread settings name:
    // what it holds is not this history to clear.
    if store.unread() {
        return Err(HistoryCommandError::SettingsUnread);
    }
    let path = location.write();
    let saved = store.get();
    StorageController::clear_history(
        sampler,
        &path,
        location.recording_allowed,
        saved.history,
        saved.history_options(),
    )
    .map_err(|err| match err {
        ClearHistoryError::SamplerStalled => HistoryCommandError::SamplerStalled,
        ClearHistoryError::Io(_) => HistoryCommandError::Clear,
    })
}

pub fn quit(shell: &dyn ShellPort) {
    shell.quit();
}

// ---- Web links & folders --------------------------------------------------------

/// The website's page at `path` in the language `locale`: Simplified Chinese
/// at the root and every other language in its own folder.
pub fn website_page(homepage: &str, locale: Locale, path: &str) -> String {
    let folder = match locale {
        Locale::ZhCn => "",
        Locale::ZhTw => "/zh-TW",
        Locale::EnUs => "/en",
        Locale::EsEs => "/es",
        Locale::DeDe => "/de",
        Locale::JaJp => "/ja",
        Locale::KoKr => "/ko",
        Locale::FrFr => "/fr",
        Locale::RuRu => "/ru",
        Locale::TrTr => "/tr",
        Locale::UkUa => "/uk",
        Locale::PtBr | Locale::HeIl | Locale::ArSa => "/en",
    };
    format!("{}{folder}{path}", homepage.trim_end_matches('/'))
}

pub fn homepage() -> &'static str {
    manifest()["homepage"].as_str().expect("project homepage")
}

/// A project destination named by the interface. Unknown names and arbitrary
/// URLs are rejected.
pub fn project_page(
    homepage: &str,
    repository: &str,
    locale: Locale,
    page: &str,
) -> Option<String> {
    let docs = if matches!(locale, Locale::ZhCn | Locale::ZhTw) {
        "/docs"
    } else {
        "/en/docs"
    };
    Some(match page {
        "download" => website_page(homepage, locale, "/download/"),
        "changelog" => website_page(homepage, locale, "/changelog/"),
        "guide" => format!("{}{docs}/guide/", homepage.trim_end_matches('/')),
        "aiAccess" => format!(
            "{}{docs}/guide/settings/ai-access/",
            homepage.trim_end_matches('/')
        ),
        // The issue forms, with the questions forum and the guide among them.
        "issues" => format!("{repository}/issues/new/choose"),
        "discussions" => format!("{repository}/discussions"),
        "releases" => format!("{repository}/releases"),
        "discord" => manifest()["community"]["discord"].as_str()?.to_owned(),
        _ => return None,
    })
}

pub fn open_sensor_driver_page(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url("https://pawnio.eu/")
}

pub fn open_homepage(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(&website_page(homepage(), argus_core::i18n::locale(), "/"))
}

pub fn open_repository(shell: &dyn ShellPort, repository: &str) -> Result<(), String> {
    shell.open_url(repository)
}

pub fn open_download_page(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(&website_page(
        homepage(),
        argus_core::i18n::locale(),
        "/download/",
    ))
}

pub fn open_project_page(
    shell: &dyn ShellPort,
    repository: &str,
    page: String,
) -> Result<(), String> {
    let url = project_page(homepage(), repository, argus_core::i18n::locale(), &page)
        .ok_or_else(|| format!("unknown project page {page}"))?;
    shell.open_url(&url)
}

pub fn open_latest_release(shell: &dyn ShellPort, repository: &str) -> Result<(), String> {
    shell.open_url(&format!("{repository}/releases/latest"))
}

pub fn open_community(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(
        manifest()["community"]["url"]
            .as_str()
            .expect("community URL"),
    )
}

pub fn open_channel(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_url(
        manifest()["community"]["channel"]
            .as_str()
            .expect("channel URL"),
    )
}

pub fn open_log_dir(shell: &dyn ShellPort, app_log_dir: &Path) -> Result<(), String> {
    shell.open_folder(&app_log_dir.join("diagnostics"))
}

// ---- Services, Startup, Connections, File locks ---------------------------------

pub fn list_services(services: &ServiceCatalog) -> Result<Vec<ServiceInfo>, AppActionError> {
    #[cfg(windows)]
    let raw = services.list();
    #[cfg(not(windows))]
    let raw = {
        let _ = services;
        unsupported()
    };
    action_result(
        "list Windows services",
        "local",
        raw.map_err(AppActionError::from),
    )
}

pub fn control_service(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
    action: ServiceAction,
) -> Result<(), AppActionError> {
    let result = privileged(
        elevated,
        router,
        PrivilegedOperation::ControlService {
            name: name.clone(),
            action,
        },
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.control(&name, action)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, action);
                unsupported()
            }
        },
    );
    sampler.send(Control::Refresh);
    result
}

pub fn set_service_start_type(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
    start_type: StartType,
) -> Result<(), AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::ServiceStartType {
            name: name.clone(),
            start_type,
        },
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.set_start_type(&name, start_type)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, start_type);
                unsupported()
            }
        },
    )
}

#[cfg(windows)]
pub fn set_device_state(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    instance_id: String,
    enable: bool,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::SetDeviceState {
        instance_id: instance_id.clone(),
        enable,
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::set_device_state(&instance_id, enable)),
    )
}

#[cfg(windows)]
pub fn remove_device(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    instance_id: String,
    delete_driver: bool,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::RemoveDevice {
        instance_id: instance_id.clone(),
        delete_driver,
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::remove_device(&instance_id, delete_driver)),
    )
}

#[cfg(windows)]
pub fn rescan_devices(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    synchronous: bool,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::RescanDevices { synchronous };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::rescan_devices(synchronous)),
    )
}

#[cfg(windows)]
pub fn install_driver(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    inf_path: String,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::InstallDriver {
        inf_path: inf_path.clone(),
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::install_driver(&inf_path)),
    )
}

#[cfg(windows)]
pub fn rollback_driver(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    instance_id: String,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::RollbackDriver {
        instance_id: instance_id.clone(),
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::rollback_driver(&instance_id)),
    )
}

#[cfg(windows)]
pub fn set_wake_armed(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    instance_id: String,
    enable: bool,
) -> Result<argus_service::DeviceOpOutcome, AppActionError> {
    let operation = PrivilegedOperation::SetWakeArmed {
        instance_id: instance_id.clone(),
        enable,
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| match reply {
            PrivilegedReply::DeviceOp(outcome) => Some(outcome),
            _ => None,
        },
        || Ok(argus_service::set_wake_armed(&instance_id, enable)),
    )
}

pub fn delete_service(
    elevated: bool,
    sampler: &Sampler,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
) -> Result<ServiceDeletion, AppActionError> {
    let result = if router.is_own_service(&name) {
        action_result(
            "delete Windows service",
            "local",
            Err(AppActionError::Action(ActionError::Refused)),
        )
    } else {
        privileged(
            elevated,
            router,
            PrivilegedOperation::DeleteService { name: name.clone() },
            |reply| {
                done(reply)?;
                services.invalidate(&name);
                Some(())
            },
            || {
                #[cfg(windows)]
                {
                    services.delete(&name)
                }
                #[cfg(not(windows))]
                {
                    let _ = (services, &name);
                    unsupported()
                }
            },
        )
    };
    sampler.send(Control::Refresh);
    #[cfg(windows)]
    let pending = argus_core::services::remains(&name);
    #[cfg(not(windows))]
    let pending = false;
    result.map(|()| ServiceDeletion { pending })
}

pub fn set_service_start_type_registry(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    services: &ServiceCatalog,
    name: String,
    start_type: StartType,
) -> Result<(), AppActionError> {
    let operation = PrivilegedOperation::ServiceStartTypeRegistry {
        name: name.clone(),
        start_type,
    };
    router
        .validate_operation(&operation)
        .map_err(AppActionError::from)?;
    privileged(
        elevated,
        router,
        operation,
        |reply| {
            done(reply)?;
            services.invalidate(&name);
            Some(())
        },
        || {
            #[cfg(windows)]
            {
                services.set_start_type_in_registry(&name, start_type)
            }
            #[cfg(not(windows))]
            {
                let _ = (services, &name, start_type);
                unsupported()
            }
        },
    )
}

pub fn open_services_console(shell: &dyn ShellPort) -> Result<(), String> {
    shell.open_services_console()
}

pub fn list_startup(meta: &argus_core::MetaStore) -> Vec<StartupItem> {
    #[cfg(windows)]
    {
        startup::list(meta)
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        Vec::new()
    }
}

pub fn set_startup_enabled(id: String, enabled: bool) -> Result<(), AppActionError> {
    #[cfg(windows)]
    let raw = startup::set_enabled(&id, enabled);
    #[cfg(not(windows))]
    let raw = {
        let _ = (id, enabled);
        unsupported()
    };
    action_result(
        if enabled {
            "enable startup item"
        } else {
            "disable startup item"
        },
        "local",
        raw.map_err(AppActionError::from),
    )
}

pub fn delete_startup_item(id: String) -> Result<(), AppActionError> {
    #[cfg(windows)]
    let raw = startup::delete(&id);
    #[cfg(not(windows))]
    let raw = {
        let _ = id;
        unsupported()
    };
    action_result(
        "delete startup item",
        "local",
        raw.map_err(AppActionError::from),
    )
}

pub fn list_connections() -> Vec<Connection> {
    #[cfg(windows)]
    {
        connections::list()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub fn close_connection(
    elevated: bool,
    router: &dyn PrivilegeRouter,
    local_address: String,
    local_port: u16,
    remote_address: String,
    remote_port: u16,
) -> Result<(), AppActionError> {
    privileged(
        elevated,
        router,
        PrivilegedOperation::CloseConnection {
            local_address: local_address.clone(),
            local_port,
            remote_address: remote_address.clone(),
            remote_port,
        },
        done,
        || {
            #[cfg(windows)]
            {
                connections::close_tcp(&local_address, local_port, &remote_address, remote_port)
            }
            #[cfg(not(windows))]
            {
                let _ = (&local_address, local_port, &remote_address, remote_port);
                unsupported()
            }
        },
    )
}

pub fn find_lockers(
    router: &dyn PrivilegeRouter,
    paths: Vec<String>,
) -> Result<LockReport, AppActionError> {
    #[cfg(windows)]
    let base = filelock::find_lockers(&paths);
    #[cfg(not(windows))]
    let base = unsupported();
    action_result(
        "find file locks",
        "Restart Manager and handle scan",
        LockReport::combine(base, router.find_handle_lockers(paths)).map_err(AppActionError::from),
    )
}

pub fn pick_path(shell: &dyn ShellPort, folder: bool, task: Option<bool>) -> Option<String> {
    shell.pick_path(folder, task)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denied() -> Result<(), ActionError> {
        Err(ActionError::AccessDenied)
    }

    #[test]
    fn a_denial_while_the_service_is_outdated_asks_for_its_update() {
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, denied),
            Err(AppActionError::ServiceOutdated)
        ));
        // Other failures and success are what they are.
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, || Err(
                ActionError::NotFound
            )),
            Err(AppActionError::Action(ActionError::NotFound))
        ));
        assert!(matches!(
            settle(PrivilegedRoute::Outdated, done, || Ok(())),
            Ok(())
        ));
    }

    #[test]
    fn only_a_denial_with_administrator_rights_says_so() {
        assert!(matches!(
            guarded(true, denied().map_err(AppActionError::from)),
            Err(AppActionError::AccessDeniedPrivileged)
        ));
        // Acting with its own rights, Argus may still lack them.
        assert!(matches!(
            guarded(false, denied().map_err(AppActionError::from)),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
        assert!(matches!(
            guarded(
                true,
                Err::<(), _>(AppActionError::Action(ActionError::NotFound))
            ),
            Err(AppActionError::Action(ActionError::NotFound))
        ));
        assert!(matches!(guarded(true, Ok(())), Ok(())));
    }

    /// A router that answers every operation with `route`.
    struct Routes(PrivilegedRoute);

    impl PrivilegeRouter for Routes {
        fn is_own_service(&self, _: &str) -> bool {
            false
        }
        fn validate_operation(&self, _: &PrivilegedOperation) -> Result<(), ActionError> {
            Ok(())
        }
        fn route(&self, _: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
            Ok(self.0.clone())
        }
        fn ensure_kernel_sensors_ready(&self, _: bool) -> Result<(), KernelSensorError> {
            if matches!(self.0, PrivilegedRoute::Outdated) {
                return Err(KernelSensorError {
                    reboot_required: true,
                    ..String::new().into()
                });
            }
            Ok(())
        }
        fn kernel_sensors_diagnostic_status(&self) -> String {
            String::new()
        }
        fn find_handle_lockers(&self, _: Vec<String>) -> argus_core::handles::HandleReport {
            argus_core::handles::HandleReport::default()
        }
    }

    #[test]
    fn sensor_reboot_reminder_survives_reload_without_enabling_collection() {
        let path = std::env::temp_dir().join(format!(
            "argus-sensor-reboot-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let sampler = Sampler::inactive();
        for resume in [false, true] {
            let store = SettingsStore::load(path.clone());
            set_kernel_sensors(
                &store,
                &sampler,
                &Routes(PrivilegedRoute::Absent),
                false,
                false,
            )
            .unwrap();
            let result = set_kernel_sensors(
                &store,
                &sampler,
                &Routes(PrivilegedRoute::Outdated),
                true,
                false,
            );
            assert!(result.unwrap_err().reboot_required);
            let next = SettingsStore::load(path.clone());
            assert!(next.get().sensor_setup_pending);
            assert!(!next.get().kernel_sensors);
            set_kernel_sensors(
                &next,
                &sampler,
                &Routes(PrivilegedRoute::Absent),
                resume,
                false,
            )
            .unwrap();
            let saved = SettingsStore::load(path.clone()).get();
            assert!(!saved.sensor_setup_pending);
            assert_eq!(saved.kernel_sensors, resume);
        }
        std::fs::remove_file(path).unwrap();
    }

    /// A process action denied with administrator rights in hand, elevated
    /// or through the service, says the target guards itself; without them,
    /// or with an outdated service, the usual guidance stands.
    #[test]
    fn a_process_action_denied_with_administrator_rights_says_so() {
        let birth = ProcessBirthMs::from_raw(1);
        let operations = [
            PrivilegedOperation::Terminate {
                pid: 4,
                create_time: birth,
            },
            PrivilegedOperation::Priority {
                pid: 4,
                create_time: birth,
                priority: Priority::High,
            },
            PrivilegedOperation::Efficiency {
                pid: 4,
                create_time: birth,
                on: true,
            },
            PrivilegedOperation::IoPriority {
                pid: 4,
                create_time: birth,
                priority: IoPriority::Low,
            },
            PrivilegedOperation::MemoryPriority {
                pid: 4,
                create_time: birth,
                priority: MemoryPriority::Low,
            },
            PrivilegedOperation::CpuSets {
                pid: 4,
                create_time: birth,
                sets: CpuSets::Performance,
            },
            PrivilegedOperation::Suspend {
                pid: 4,
                create_time: birth,
                suspend: false,
            },
        ];
        let replied_denial = || {
            Routes(PrivilegedRoute::Replied(Box::new(PrivilegedReply::Error(
                ActionError::AccessDenied,
            ))))
        };
        for operation in operations {
            let run = |elevated: bool, router: &dyn PrivilegeRouter| {
                privileged(elevated, router, operation.clone(), done, denied)
            };
            assert!(
                matches!(
                    run(false, &replied_denial()),
                    Err(AppActionError::AccessDeniedPrivileged)
                ),
                "{operation:?} through the service"
            );
            assert!(
                matches!(
                    run(true, &Routes(PrivilegedRoute::Absent)),
                    Err(AppActionError::AccessDeniedPrivileged)
                ),
                "{operation:?} elevated"
            );
            assert!(
                matches!(
                    run(false, &Routes(PrivilegedRoute::Absent)),
                    Err(AppActionError::Action(ActionError::AccessDenied))
                ),
                "{operation:?} without the service"
            );
            assert!(
                matches!(
                    run(false, &Routes(PrivilegedRoute::Outdated)),
                    Err(AppActionError::ServiceOutdated)
                ),
                "{operation:?} with an outdated service"
            );
        }
        // Closing a connection keeps the general denial.
        let close = PrivilegedOperation::CloseConnection {
            local_address: "192.0.2.1".into(),
            local_port: 1,
            remote_address: "198.51.100.1".into(),
            remote_port: 2,
        };
        assert!(matches!(
            privileged(false, &replied_denial(), close, done, denied),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
    }

    #[test]
    fn other_denials_stay_plain() {
        // Without a service, updating one would not help.
        assert!(matches!(
            settle(PrivilegedRoute::Absent, done, denied),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
        // The service itself was denied (a protected process, say).
        let replied =
            PrivilegedRoute::Replied(Box::new(PrivilegedReply::Error(ActionError::AccessDenied)));
        assert!(matches!(
            settle(replied, done, || unreachable!("acted locally")),
            Err(AppActionError::Action(ActionError::AccessDenied))
        ));
    }

    #[test]
    fn the_download_page_follows_the_interface_language() {
        // The website keeps Simplified Chinese at its root.
        assert_eq!(
            website_page("https://argustask.com", Locale::ZhCn, "/download/"),
            "https://argustask.com/download/"
        );
        assert_eq!(
            website_page("https://argustask.com/", Locale::ZhTw, "/download/"),
            "https://argustask.com/zh-TW/download/"
        );
        // The website has no Hebrew pages: Hebrew opens the English ones.
        assert_eq!(
            website_page("https://argustask.com", Locale::HeIl, "/download/"),
            website_page("https://argustask.com", Locale::EnUs, "/download/")
        );
        // Every language the website offers has its own address.
        let pages = Locale::ALL
            .iter()
            .filter(|locale| !matches!(locale, Locale::PtBr | Locale::HeIl | Locale::ArSa))
            .map(|locale| website_page("https://argustask.com", *locale, "/download/"))
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(pages.len(), Locale::ALL.len() - 3);
        assert_eq!(
            website_page("https://argustask.com", Locale::KoKr, "/download/"),
            "https://argustask.com/ko/download/"
        );
        assert_eq!(
            website_page("https://argustask.com", Locale::TrTr, "/download/"),
            "https://argustask.com/tr/download/"
        );
        assert_eq!(
            website_page("https://argustask.com", Locale::UkUa, "/download/"),
            "https://argustask.com/uk/download/"
        );
        assert_eq!(
            website_page("https://argustask.com/", Locale::ZhCn, "/"),
            "https://argustask.com/"
        );
        assert_eq!(
            website_page("https://argustask.com", Locale::EnUs, "/"),
            "https://argustask.com/en/"
        );
    }

    #[test]
    fn project_links_open_only_known_destinations() {
        let repo = "https://github.com/example/argus";
        let page = |locale, name| project_page("https://argustask.com/", repo, locale, name);
        assert_eq!(
            page(Locale::EnUs, "changelog").as_deref(),
            Some("https://argustask.com/en/changelog/")
        );
        assert_eq!(
            page(Locale::ZhCn, "download").as_deref(),
            Some("https://argustask.com/download/")
        );
        // Chinese interfaces open the Chinese guide; every other language
        // opens the English guide.
        for locale in [Locale::ZhCn, Locale::ZhTw] {
            assert_eq!(
                page(locale, "guide").as_deref(),
                Some("https://argustask.com/docs/guide/")
            );
            assert_eq!(
                page(locale, "aiAccess").as_deref(),
                Some("https://argustask.com/docs/guide/settings/ai-access/")
            );
        }
        for locale in Locale::ALL
            .iter()
            .copied()
            .filter(|l| !matches!(l, Locale::ZhCn | Locale::ZhTw))
        {
            assert_eq!(
                page(locale, "guide").as_deref(),
                Some("https://argustask.com/en/docs/guide/")
            );
            assert_eq!(
                page(locale, "aiAccess").as_deref(),
                Some("https://argustask.com/en/docs/guide/settings/ai-access/")
            );
        }
        for name in ["issues", "discussions", "releases"] {
            let address = page(Locale::DeDe, name).expect("repository page");
            assert!(address.starts_with(&format!("{repo}/")), "{address}");
        }
        let invite = page(Locale::ZhCn, "discord").unwrap();
        assert!(invite.starts_with("https://discord.gg/"));
        assert_eq!(invite, manifest()["community"]["discord"]);
        assert_eq!(page(Locale::EnUs, "discord"), Some(invite));
        // Nothing else, so a request cannot name an address of its own.
        assert_eq!(page(Locale::ZhCn, "https://example.com"), None);
        assert_eq!(page(Locale::ZhCn, ""), None);
    }

    #[cfg(windows)]
    fn own_watch_start() -> argus_core::watch::WatchAction {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, std::process::id()) }
                .unwrap();
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .unwrap();
        unsafe {
            let _ = CloseHandle(handle);
        }
        let ticks =
            ((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)) as i64;
        argus_core::watch::WatchAction::Start {
            pid: std::process::id(),
            create_time: ProcessBirthMs::from_raw(ticks / 10_000 - 11_644_473_600_000),
            name: "watch-race-self.exe".into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn start_watch_and_move_history_interleavings_never_write_to_old_directory() {
        use crate::sampler::WatchSlot;
        use argus_core::watch::{FILE_NAME, WatchAction};
        use std::sync::{Arc, mpsc};

        let root = std::env::temp_dir().join(format!(
            "argus-watch-move-race-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let default_dir = root.join("default-history");
        let moved_dir_1 = root.join("moved-history-1");
        let moved_dir_2 = root.join("moved-history-2");
        history::prepare_directory(&default_dir, None).unwrap();

        let store = Arc::new(SettingsStore::load(root.join("settings.json")));
        let path_lock = Arc::new(RwLock::new(default_dir.clone()));

        let (ctrl_tx, ctrl_rx) = mpsc::channel::<Control>();
        let (watch_entered_tx, watch_entered_rx) = mpsc::channel::<()>();
        let (watch_release_tx, watch_release_rx) = mpsc::channel::<()>();
        let (pause_entered_tx, pause_entered_rx) = mpsc::channel::<()>();
        let (pause_release_tx, pause_release_rx) = mpsc::channel::<()>();

        let sampler_worker = std::thread::spawn(move || {
            let mut slot = WatchSlot::default();
            let mut gate_first_watch = true;
            let mut gate_second_pause = false;
            let mut pause_count = 0usize;
            while let Ok(control) = ctrl_rx.recv() {
                match control {
                    Control::SetHistoryOptions(dir, _) => slot.set_active_dir(dir),
                    Control::SetHistoryDir(Some(dir)) => slot.set_active_dir(dir),
                    Control::SetHistoryDir(None) => {}
                    Control::PauseHistory(reply) => {
                        pause_count += 1;
                        if pause_count == 2 {
                            gate_second_pause = true;
                        }
                        slot.pause();
                        if gate_second_pause {
                            gate_second_pause = false;
                            let _ = pause_entered_tx.send(());
                            let _ = pause_release_rx.recv_timeout(Duration::from_secs(5));
                        }
                        let _ = reply.send(());
                    }
                    Control::ResumeWatch {
                        dir,
                        keep_observation,
                    } => {
                        slot.resume(dir, keep_observation);
                    }
                    Control::Watch(dir, action, reply) => {
                        if gate_first_watch {
                            gate_first_watch = false;
                            let _ = watch_entered_tx.send(());
                            let _ = watch_release_rx.recv_timeout(Duration::from_secs(5));
                        }
                        let _ = reply.send(slot.action(dir, action));
                    }
                    Control::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                    _ => {}
                }
            }
        });

        let sampler = Arc::new(Sampler::from_sender(ctrl_tx));
        sampler.send(Control::SetHistoryOptions(
            default_dir.clone(),
            Default::default(),
        ));

        // Interleaving A: `watch_process(Start)` enters first and waits for sampler
        // confirmation while `history_move(..., move_records=true)` starts concurrently.
        let watch_thread = {
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                watch_process(&sampler, &loc, own_watch_start())
            })
        };
        watch_entered_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let (move_started_tx, move_started_rx) = mpsc::channel();
        let move_thread = {
            let store = Arc::clone(&store);
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            let target = moved_dir_1.to_string_lossy().into_owned();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                let _ = move_started_tx.send(());
                history_move(&store, &sampler, &loc, target, true)
            })
        };
        move_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        // Give `history_move` a moment to contend on `location.write()` while `watch_process` holds `read()`.
        std::thread::sleep(Duration::from_millis(25));
        let _ = watch_release_tx.send(());

        let started_view = watch_thread.join().unwrap().unwrap().unwrap();
        assert_eq!(started_view.pid, std::process::id());
        move_thread.join().unwrap().unwrap();

        assert_eq!(*path_lock.read().unwrap(), moved_dir_1);
        assert!(
            !default_dir.join(FILE_NAME).exists(),
            "old directory must not retain or receive watch file after migration"
        );
        assert!(
            moved_dir_1.join(FILE_NAME).exists(),
            "migrated directory must hold the active watch file"
        );

        // Delete the first watch cleanly before testing the reverse interleaving.
        {
            let loc = HistoryLocation {
                path: &path_lock,
                default: &default_dir,
                recording_allowed: true,
            };
            assert!(
                watch_process(&sampler, &loc, WatchAction::Delete)
                    .unwrap()
                    .is_none()
            );
        }
        assert!(!moved_dir_1.join(FILE_NAME).exists());

        // Interleaving B: `history_move(..., move_records=false)` holds `location.write()`
        // mid-migration while `watch_process(Start)` races concurrently.
        let move_thread_2 = {
            let store = Arc::clone(&store);
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            let target = moved_dir_2.to_string_lossy().into_owned();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                history_move(&store, &sampler, &loc, target, false)
            })
        };
        pause_entered_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();

        let (watch_started_tx, watch_started_rx) = mpsc::channel();
        let watch_thread_2 = {
            let sampler = Arc::clone(&sampler);
            let path_lock = Arc::clone(&path_lock);
            let default_dir = default_dir.clone();
            std::thread::spawn(move || {
                let loc = HistoryLocation {
                    path: &path_lock,
                    default: &default_dir,
                    recording_allowed: true,
                };
                let _ = watch_started_tx.send(());
                watch_process(&sampler, &loc, own_watch_start())
            })
        };
        watch_started_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        std::thread::sleep(Duration::from_millis(25));
        let _ = pause_release_tx.send(());

        move_thread_2.join().unwrap().unwrap();
        let started_view_2 = watch_thread_2.join().unwrap().unwrap().unwrap();
        assert_eq!(started_view_2.pid, std::process::id());
        assert_eq!(*path_lock.read().unwrap(), moved_dir_2);
        assert!(
            !moved_dir_1.join(FILE_NAME).exists(),
            "superseded directory must not receive a concurrent StartWatch write"
        );
        assert!(
            moved_dir_2.join(FILE_NAME).exists(),
            "concurrent StartWatch must bind the newly migrated directory"
        );

        sampler.shutdown();
        sampler_worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn watch_status_and_folder_move_stay_functional_when_background_recording_is_disallowed() {
        use crate::sampler::WatchSlot;
        use argus_core::watch::{FILE_NAME, WatchAction, WatchError};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        };

        let root = std::env::temp_dir().join(format!(
            "argus-watch-no-bg-record-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let default_dir = root.join("default-history");
        let moved_dir = root.join("moved-history");
        history::prepare_directory(&default_dir, None).unwrap();

        let store = SettingsStore::load(root.join("settings.json"));
        let path_lock = RwLock::new(default_dir.clone());

        // Fixture / inactive sampler: `watch_process` fails immediately with `Unavailable`
        // and `history_move(..., recording_allowed=false)` succeeds without waiting on `_rx`.
        let inactive = Sampler::inactive();
        {
            let loc = HistoryLocation {
                path: &path_lock,
                default: &default_dir,
                recording_allowed: false,
            };
            assert!(matches!(
                watch_process(&inactive, &loc, WatchAction::Status),
                Err(WatchCommandError::Unavailable)
            ));
        }

        // Live `--test` sampler (`recording_allowed == false`): `WatchAction::Status` returns
        // `Ok(None)`, and `history_move` updates `WatchSlot::active_dir` via `ResumeWatch`
        // without ever dispatching `SetHistoryOptions` or `SetHistoryDir`.
        let (ctrl_tx, ctrl_rx) = mpsc::channel::<Control>();
        let history_recorder_started = Arc::new(AtomicBool::new(false));
        let started_flag = Arc::clone(&history_recorder_started);

        let worker = std::thread::spawn(move || {
            let mut slot = WatchSlot::default();
            while let Ok(control) = ctrl_rx.recv() {
                match control {
                    Control::SetHistoryOptions(_, _) | Control::SetHistoryDir(_) => {
                        started_flag.store(true, Ordering::SeqCst);
                    }
                    Control::PauseHistory(reply) => {
                        slot.pause();
                        let _ = reply.send(());
                    }
                    Control::ResumeWatch {
                        dir,
                        keep_observation,
                    } => {
                        slot.resume(dir, keep_observation);
                    }
                    Control::Watch(dir, action, reply) => {
                        let _ = reply.send(slot.action(dir, action));
                    }
                    Control::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                    _ => {}
                }
            }
        });

        let sampler = Sampler::from_sender(ctrl_tx);
        let loc = HistoryLocation {
            path: &path_lock,
            default: &default_dir,
            recording_allowed: false,
        };

        assert!(
            watch_process(&sampler, &loc, WatchAction::Status)
                .unwrap()
                .is_none()
        );

        history_move(
            &store,
            &sampler,
            &loc,
            moved_dir.to_string_lossy().into_owned(),
            true,
        )
        .unwrap();
        assert!(!history_recorder_started.load(Ordering::SeqCst));
        assert_eq!(*path_lock.read().unwrap(), moved_dir);

        // Stale command against the superseded `default_dir` is rejected by `WatchSlot::active_dir`.
        let (stale_tx, stale_rx) = mpsc::channel();
        sampler.send(Control::Watch(
            default_dir.clone(),
            own_watch_start(),
            stale_tx,
        ));
        assert!(matches!(
            stale_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(WatchError::Storage)
        ));
        assert!(!default_dir.join(FILE_NAME).exists());

        // Current migrated directory works for both Status and Start even with `recording_allowed == false`.
        assert!(
            watch_process(&sampler, &loc, WatchAction::Status)
                .unwrap()
                .is_none()
        );
        assert!(
            watch_process(&sampler, &loc, own_watch_start())
                .unwrap()
                .is_some()
        );
        assert!(moved_dir.join(FILE_NAME).exists());

        clear_history(&store, &sampler, &loc).unwrap();
        assert!(!history_recorder_started.load(Ordering::SeqCst));
        assert!(!moved_dir.join(FILE_NAME).exists());

        sampler.shutdown();
        worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Moving away from a folder this run may read but not change (GitHub
    /// issue 327) goes through and says what stayed there, and where.
    #[cfg(windows)]
    #[test]
    fn a_folder_move_tells_the_records_left_in_the_old_folder() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::sync::mpsc;
        use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;

        let root = std::env::temp_dir().join(format!(
            "argus-history-left-behind-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let default_dir = root.join("default-history");
        let moved_dir = root.join("moved-history");
        history::prepare_directory(&default_dir, None).unwrap();
        for name in ["2026-01-01.hist", "2026-01-02.hist"] {
            std::fs::write(default_dir.join(name), name).unwrap();
        }
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ.0)
            .open(default_dir.join("2026-01-01.hist"))
            .unwrap();

        let store = SettingsStore::load(root.join("settings.json"));
        let path_lock = RwLock::new(default_dir.clone());
        let (tx, rx) = mpsc::channel::<Control>();
        let worker = std::thread::spawn(move || {
            while let Ok(control) = rx.recv() {
                match control {
                    Control::PauseHistory(reply) => {
                        let _ = reply.send(());
                    }
                    Control::Shutdown(reply) => {
                        let _ = reply.send(());
                        break;
                    }
                    _ => {}
                }
            }
        });
        let sampler = Sampler::from_sender(tx);
        let loc = HistoryLocation {
            path: &path_lock,
            default: &default_dir,
            recording_allowed: false,
        };
        let left = history_move(
            &store,
            &sampler,
            &loc,
            moved_dir.to_string_lossy().into_owned(),
            true,
        )
        .unwrap();
        assert_eq!(
            left,
            Some(HistoryLeftBehind {
                dir: default_dir.display().to_string(),
                files: 1,
            })
        );
        assert_eq!(*path_lock.read().unwrap(), moved_dir);
        assert!(moved_dir.join("2026-01-01.hist").exists());
        assert!(moved_dir.join("2026-01-02.hist").exists());

        drop(held);
        sampler.shutdown();
        worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
}
