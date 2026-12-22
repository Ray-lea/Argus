//! Strongly typed host commands, request metadata, replies, and errors.
//! `commands::execute` carries a command out.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::explorer::RestartError;
use crate::hotkey::HotkeyError;
use crate::settings::{
    DesktopMonitorPatch, GraphicsAdapter, HistoryOptionsPatch, Language, Settings, SettingsView,
    TaskbarMonitorPatch, Theme, ThresholdsPatch, TrayPatch, UpdateChannel, UpdateRoute,
};
use crate::tasks::{TaskError, TaskOptions};
use crate::updater::{InstallError, UpdateStatus};
use argus_app::preferences::Preferences;
use argus_app::settings::transfer::{ImportedConfig, TransferError, TransferOp};
use argus_core::actions::{
    ActionError, CpuSets, IoPriority, MemoryPriority, Priority, TreeKillReport,
};
use argus_core::app_windows::WindowAction;
use argus_core::connections::Connection;
use argus_core::details::ProcessDetails;
use argus_core::filelock::LockReport;
use argus_core::hardware::disk_details::DiskDetails;
use argus_core::history;
use argus_core::rules::{ProcessRule, RuleStats};
use argus_core::services::{ServiceAction, ServiceInfo, StartType};
use argus_core::startup::StartupItem;
use argus_core::watch::{WatchAction, WatchView};
use argus_service::ServiceStatus;

/// Host-level command failure, wrapping core action errors together with
/// host-only escalation/service mismatch variants and task/hotkey/updater errors.
#[derive(Debug, Clone)]
pub enum HostActionError {
    Action(ActionError),
    ServiceOutdated,
    AccessDeniedPrivileged,
    Task(TaskError),
    Hotkey(HotkeyError),
    Restart(RestartError),
    Install(InstallError),
    Transfer {
        op: TransferOp,
        error: TransferError,
    },
    /// The privileged service could not be asked: why, in the host's words.
    Routing(String),
    Message(String),
    /// A failure the guide tells how to resolve: the host's words, and the
    /// section the card links to.
    Guided {
        message: String,
        help: crate::help::Help,
    },
}

impl HostActionError {
    /// `message`, with the section of the guide on resolving it where there
    /// is one.
    pub fn guided(message: String, help: Option<crate::help::Help>) -> Self {
        match help {
            Some(help) => Self::Guided { message, help },
            None => Self::Message(message),
        }
    }

    /// The guide's section on resolving this failure, if it has one.
    pub fn help(&self) -> Option<crate::help::Help> {
        match self {
            Self::Guided { help, .. } => Some(*help),
            _ => None,
        }
    }
}

impl From<ActionError> for HostActionError {
    fn from(error: ActionError) -> Self {
        Self::Action(error)
    }
}

impl From<TaskError> for HostActionError {
    fn from(error: TaskError) -> Self {
        Self::Task(error)
    }
}

impl From<HotkeyError> for HostActionError {
    fn from(error: HotkeyError) -> Self {
        Self::Hotkey(error)
    }
}

impl From<RestartError> for HostActionError {
    fn from(error: RestartError) -> Self {
        Self::Restart(error)
    }
}

impl From<InstallError> for HostActionError {
    fn from(error: InstallError) -> Self {
        Self::Install(error)
    }
}

impl From<String> for HostActionError {
    fn from(error: String) -> Self {
        Self::Message(error)
    }
}

impl From<crate::help::Guided> for HostActionError {
    fn from(error: crate::help::Guided) -> Self {
        Self::guided(error.message, error.help)
    }
}

impl From<argus_app::commands::AppActionError> for HostActionError {
    fn from(error: argus_app::commands::AppActionError) -> Self {
        use argus_app::commands::AppActionError;
        match error {
            AppActionError::Action(error) => Self::Action(error),
            AppActionError::ServiceOutdated => Self::ServiceOutdated,
            AppActionError::AccessDeniedPrivileged => Self::AccessDeniedPrivileged,
            AppActionError::Task(error) => Self::Task(error),
            AppActionError::Restart(error) => Self::Restart(error),
            AppActionError::Routing(message) => Self::Routing(message),
            AppActionError::Message(message) => Self::Message(message),
        }
    }
}

impl HostActionError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::ServiceOutdated => "serviceOutdated",
            Self::AccessDeniedPrivileged => "accessDeniedPrivileged",
            Self::Action(ActionError::AccessDenied) => "accessDenied",
            Self::Action(ActionError::NotFound) => "notFound",
            Self::Action(ActionError::Critical) => "critical",
            Self::Action(ActionError::CriticalityUnknown) => "criticalityUnknown",
            Self::Action(ActionError::Refused) => "refused",
            Self::Action(ActionError::StillSuspended) => "stillSuspended",
            Self::Action(ActionError::UnsupportedPlatform) => "unsupportedPlatform",
            Self::Action(ActionError::Ipv4Only) => "ipv4Only",
            Self::Action(ActionError::DebuggerUnregistered) => "debuggerUnregistered",
            Self::Action(ActionError::ServiceStopTimeout) => "serviceStopTimeout",
            Self::Action(ActionError::StartupManaged) => "startupManaged",
            Self::Action(ActionError::StartupUnavailable) => "startupUnavailable",
            Self::Action(ActionError::StartupChanged) => "startupChanged",
            Self::Action(ActionError::HandleScan(_)) => "handleScan",
            Self::Action(ActionError::Os { .. }) => "os",
            Self::Action(ActionError::Shell { .. }) => "shell",
            Self::Action(ActionError::WindowRejected) => "windowRejected",
            Self::Action(ActionError::DesktopShell) => "desktopShell",
            Self::Action(ActionError::UnexpectedReply) => "unexpectedReply",
            Self::Action(ActionError::Failed) => "failed",
            Self::Routing(_) => "routing",
            Self::Task(error) => match error.kind {
                crate::tasks::ErrorKind::Invalid => "invalid",
                crate::tasks::ErrorKind::Cancelled => "cancelled",
                crate::tasks::ErrorKind::NotFound => "notFound",
                crate::tasks::ErrorKind::AccessDenied => "accessDenied",
                crate::tasks::ErrorKind::LogonFailed => "logonFailed",
                crate::tasks::ErrorKind::IdentityUnavailable => "identityUnavailable",
                crate::tasks::ErrorKind::StandardUnavailable => "standardUnavailable",
                crate::tasks::ErrorKind::ElevationRequired => "elevationRequired",
                crate::tasks::ErrorKind::NoAssociation => "noAssociation",
                crate::tasks::ErrorKind::Busy => "busy",
                crate::tasks::ErrorKind::Os => "os",
            },
            Self::Hotkey(HotkeyError::Invalid { .. }) => "invalid",
            Self::Hotkey(HotkeyError::Taken { .. }) => "taken",
            Self::Hotkey(HotkeyError::Failed { .. }) => "failed",
            Self::Hotkey(HotkeyError::SaveFailed) => "saveFailed",
            Self::Transfer { error, .. } => match error {
                TransferError::TooLarge => "tooLarge",
                TransferError::NotArgusConfig => "notArgusConfig",
                TransferError::NewerVersion { .. } => "newerVersion",
                TransferError::Corrupt => "corrupt",
                TransferError::Io { .. } => "io",
            },
            Self::Install(_) | Self::Restart(_) | Self::Message(_) | Self::Guided { .. } => {
                "failed"
            }
        }
    }

    pub fn localized_message(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Action(error) => {
                crate::errors::format_action_error(error).map(std::borrow::Cow::Owned)
            }
            Self::Install(error) => Some(std::borrow::Cow::Borrowed(error.message.as_str())),
            Self::Transfer { op, error } => Some(std::borrow::Cow::Owned(
                crate::errors::format_transfer_error(*op, error),
            )),
            Self::Routing(message) | Self::Message(message) | Self::Guided { message, .. } => {
                Some(std::borrow::Cow::Borrowed(message.as_str()))
            }
            _ => None,
        }
    }

    /// The reason alone, for the texts that name what failed themselves
    /// (`actions.<action>.failed`): Windows's words for a code, or the host's
    /// for what kept the request from being carried out.
    pub fn cause(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Action(
                ActionError::Os { .. }
                | ActionError::Shell { .. }
                | ActionError::DesktopShell
                | ActionError::UnexpectedReply,
            )
            | Self::Routing(_) => self.localized_message(),
            _ => None,
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Self::Action(error) => serde_json::to_value(error).unwrap_or(Value::Null),
            Self::ServiceOutdated => json!({ "kind": "serviceOutdated" }),
            Self::AccessDeniedPrivileged => json!({ "kind": "accessDeniedPrivileged" }),
            Self::Task(error) => serde_json::to_value(error).unwrap_or(Value::Null),
            Self::Hotkey(error) => serde_json::to_value(error).unwrap_or(Value::Null),
            Self::Restart(error) => serde_json::to_value(error).unwrap_or(Value::Null),
            Self::Install(error) => serde_json::to_value(error).unwrap_or(Value::Null),
            Self::Transfer { op, .. } => json!({ "kind": self.kind(), "op": op }),
            Self::Routing(message) => json!({ "kind": "routing", "message": message }),
            Self::Message(message) => Value::String(message.clone()),
            Self::Guided { message, help } => {
                json!({ "kind": "guided", "message": message, "help": help.name() })
            }
        }
    }

    /// ACL boundary deserializing `--test` `resolve` JSON payloads into typed host errors.
    pub fn from_resolve(command: &str, value: Value) -> Self {
        if let Value::String(message) = value {
            return Self::Message(message);
        }
        // The host's own variants, which `to_value` writes and no wire type
        // of the service or the collection layer holds.
        match value["kind"].as_str() {
            Some("serviceOutdated") => return Self::ServiceOutdated,
            Some("accessDeniedPrivileged") => return Self::AccessDeniedPrivileged,
            Some("routing") => {
                if let Some(message) = value["message"].as_str() {
                    return Self::Routing(message.to_owned());
                }
            }
            Some("guided") => {
                if let (Some(message), Some(help)) = (
                    value["message"].as_str(),
                    value["help"]
                        .as_str()
                        .and_then(crate::help::Help::from_name),
                ) {
                    return Self::Guided {
                        message: message.to_owned(),
                        help,
                    };
                }
            }
            _ => {}
        }
        match command {
            "run_task" | "open_user_accounts" => serde_json::from_value::<TaskError>(value.clone())
                .map(Self::Task)
                .unwrap_or_else(|_| Self::Message(value.to_string())),
            "set_hotkey" | "set_hotkey_enabled" => {
                serde_json::from_value::<HotkeyError>(value.clone())
                    .map(Self::Hotkey)
                    .unwrap_or_else(|_| Self::Message(value.to_string()))
            }
            "restart_explorer" => serde_json::from_value::<RestartError>(value.clone())
                .map(Self::Restart)
                .unwrap_or_else(|_| Self::Message(value.to_string())),
            "install_update" => serde_json::from_value::<InstallError>(value.clone())
                .map(Self::Install)
                .unwrap_or_else(|_| Self::Message(value.to_string())),
            _ => serde_json::from_value::<ActionError>(value.clone())
                .map(Self::from)
                .unwrap_or_else(|_| Self::Message(value.to_string())),
        }
    }
}

/// Which chart series slot a `history_points` / `watch_points` request targets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HistoryPart {
    #[default]
    Points,
    Overview,
}

/// UI-only metadata paired with an [`AppCommand`] so completion handlers never
/// smuggle display context or correlation fields inside command arguments.
#[derive(Debug, Clone, Default)]
pub struct RequestMeta {
    pub target_name: Option<String>,
    pub title: Option<String>,
    pub display: Option<String>,
    pub debugger: Option<String>,
    pub locker: bool,
    pub registry_start_type_allowed: bool,
    /// What a `control_service` request asked of the service, for the notice
    /// that names the operation that failed.
    pub service_action: Option<ServiceAction>,
    /// The local and remote ends of a connection to close (`endpoint`), for
    /// the notice that names it.
    pub connection: Option<(String, String)>,
    /// The startup entry a `set_startup_enabled` or `delete_startup_item`
    /// request names is a scheduled task, as its ID said when it was sent.
    pub scheduled_task: bool,
    /// Hides the tray icon without asking first: a notice says so once the
    /// change is saved.
    pub tray_hidden: bool,
    /// Turns on running in the background after the window closes, asked
    /// as the window closed: the window goes once the change is made.
    pub keep_running: bool,
    pub generation: Option<u64>,
    pub inspector_opening: Option<u64>,
    pub history_tip: Option<(i64, i64)>,
    pub history_part: HistoryPart,
    pub history_incremental: bool,
}

/// An address and port as the connections page writes them: an IPv6
/// address in brackets.
pub fn endpoint(address: &str, port: u16) -> String {
    if address.contains(':') {
        format!("[{address}]:{port}")
    } else {
        format!("{address}:{port}")
    }
}

impl RequestMeta {
    /// For a request that changes or deletes the startup entry `id`, named
    /// `name` in its notices. Whether the entry is a scheduled task is read
    /// from the ID now: by the time a refusal answers, the list may show
    /// another entry of the name, or none.
    pub fn startup(id: &str, name: Option<String>) -> Self {
        Self {
            target_name: name,
            scheduled_task: argus_core::startup::is_task_id(id),
            ..Default::default()
        }
    }

    pub fn from_json(args: &Value) -> Self {
        let port = |key: &str| {
            args.get(key)
                .and_then(Value::as_u64)
                .and_then(|port| u16::try_from(port).ok())
        };
        let end = |address: &str, port_key: &str| {
            Some(endpoint(args.get(address)?.as_str()?, port(port_key)?))
        };
        Self {
            target_name: args.get("name").and_then(Value::as_str).map(str::to_owned),
            title: args.get("title").and_then(Value::as_str).map(str::to_owned),
            display: args
                .get("display")
                .and_then(Value::as_str)
                .map(str::to_owned),
            debugger: args
                .get("debugger")
                .and_then(Value::as_str)
                .map(str::to_owned),
            locker: args.get("locker").and_then(Value::as_bool).unwrap_or(false),
            registry_start_type_allowed: args
                .get("registryStartTypeAllowed")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            service_action: None,
            connection: end("localAddress", "localPort").zip(end("remoteAddress", "remotePort")),
            // Read from a startup request's ID (`startup`), not its arguments.
            scheduled_task: false,
            tray_hidden: false,
            keep_running: false,
            generation: args.get("generation").and_then(Value::as_u64),
            inspector_opening: args.get("inspectorOpening").and_then(Value::as_u64),
            history_tip: args
                .get("tip")
                .and_then(|tip| Some((tip.get(0)?.as_i64()?, tip.get(1)?.as_i64()?))),
            history_part: if args.get("part").and_then(Value::as_str) == Some("overview") {
                HistoryPart::Overview
            } else {
                HistoryPart::Points
            },
            history_incremental: args
                .get("incremental")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
}

/// Process operation performed in a batch across one or more target processes.
#[derive(Debug, Clone)]
pub enum BatchOperation {
    KillProcess { force: bool },
    KillProcessTree,
    SetPriority(Priority),
    SetEfficiencyMode(bool),
    SetIoPriority(IoPriority),
    SetMemoryPriority(MemoryPriority),
    SetCpuSets(CpuSets),
    SetSuspended(bool),
}

impl BatchOperation {
    pub fn command_name(&self) -> &'static str {
        match self {
            Self::KillProcess { .. } => "kill_process",
            Self::KillProcessTree => "kill_process_tree",
            Self::SetPriority(_) => "set_priority",
            Self::SetEfficiencyMode(_) => "set_efficiency_mode",
            Self::SetIoPriority(_) => "set_io_priority",
            Self::SetMemoryPriority(_) => "set_memory_priority",
            Self::SetCpuSets(_) => "set_cpu_sets",
            Self::SetSuspended(_) => "set_suspended",
        }
    }

    pub fn from_name(
        command: &str,
        priority: Option<&Value>,
        on: Option<bool>,
        force: bool,
    ) -> Result<Self, HostActionError> {
        let invalid = || HostActionError::Message(argus_core::tr!("app.invalidRequest"));
        match command {
            "kill_process" => Ok(Self::KillProcess { force }),
            "kill_process_tree" => Ok(Self::KillProcessTree),
            "set_priority" => serde_json::from_value(priority.cloned().unwrap_or(Value::Null))
                .map(Self::SetPriority)
                .map_err(|_| invalid()),
            "set_efficiency_mode" => Ok(Self::SetEfficiencyMode(on.unwrap_or(false))),
            "set_io_priority" => serde_json::from_value(priority.cloned().unwrap_or(Value::Null))
                .map(Self::SetIoPriority)
                .map_err(|_| invalid()),
            "set_memory_priority" => {
                serde_json::from_value(priority.cloned().unwrap_or(Value::Null))
                    .map(Self::SetMemoryPriority)
                    .map_err(|_| invalid())
            }
            "set_cpu_sets" => serde_json::from_value(priority.cloned().unwrap_or(Value::Null))
                .map(Self::SetCpuSets)
                .map_err(|_| invalid()),
            "set_suspended" => Ok(Self::SetSuspended(on.unwrap_or(false))),
            _ => Err(invalid()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BatchTarget {
    pub pid: u32,
    pub create_time: i64,
}

#[derive(Debug, Clone)]
pub struct ProcessBatchRequest {
    pub kind: String,
    pub operation: BatchOperation,
    pub name: String,
    pub priority: Option<Value>,
    pub on: Option<bool>,
    pub picked: Option<u64>,
    pub targets: Vec<BatchTarget>,
}

#[derive(Debug, Clone)]
pub enum BatchItemValue {
    Done,
    Priority(Priority),
    TreeKill(TreeKillReport),
}

#[derive(Debug, Clone)]
pub struct BatchItemResult {
    pub pid: u32,
    pub result: Result<BatchItemValue, HostActionError>,
}

#[derive(Debug, Clone)]
pub struct BatchReply {
    pub kind: String,
    pub command: String,
    pub name: String,
    pub priority: Option<Value>,
    pub on: Option<bool>,
    pub picked: Option<u64>,
    pub results: Vec<BatchItemResult>,
}

impl BatchReply {
    pub fn from_resolve(value: Value) -> Result<Self, HostActionError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct WireBatch {
            kind: String,
            command: String,
            #[serde(default)]
            name: String,
            #[serde(default)]
            priority: Option<Value>,
            #[serde(default)]
            on: Option<bool>,
            #[serde(default)]
            picked: Option<u64>,
            #[serde(default)]
            results: Vec<WireItem>,
        }
        #[derive(Deserialize)]
        struct WireItem {
            #[serde(default)]
            payload: Value,
            ok: bool,
            #[serde(default)]
            value: Value,
        }
        let wire: WireBatch = serde_json::from_value(value)
            .map_err(|_| HostActionError::Message(argus_core::tr!("app.invalidRequest")))?;
        let mut results = Vec::with_capacity(wire.results.len());
        for item in wire.results {
            let pid = item.payload.get("pid").and_then(Value::as_u64).unwrap_or(0) as u32;
            let result = if item.ok {
                if wire.command == "kill_process_tree" {
                    let report: TreeKillReport =
                        serde_json::from_value(item.value).map_err(|_| {
                            HostActionError::Message(argus_core::tr!("app.invalidRequest"))
                        })?;
                    Ok(BatchItemValue::TreeKill(report))
                } else if wire.command == "set_priority" {
                    let priority: Priority = serde_json::from_value(item.value).map_err(|_| {
                        HostActionError::Message(argus_core::tr!("app.invalidRequest"))
                    })?;
                    Ok(BatchItemValue::Priority(priority))
                } else {
                    Ok(BatchItemValue::Done)
                }
            } else {
                Err(HostActionError::from_resolve(&wire.command, item.value))
            };
            results.push(BatchItemResult { pid, result });
        }
        Ok(Self {
            kind: wire.kind,
            command: wire.command,
            name: wire.name,
            priority: wire.priority,
            on: wire.on,
            picked: wire.picked,
            results,
        })
    }
}

/// Strongly typed application commands replacing runtime JSON command routing.
pub enum AppCommand {
    DesktopShell,
    RestartExplorer {
        pid: u32,
        create_time: i64,
    },
    RunTask(TaskOptions),
    OpenUserAccounts,
    SignOutUser {
        user: String,
        domain: String,
        sessions: Vec<u32>,
    },
    TaskManagerStatus,
    OpenNativeTaskManager,
    ManageTaskManager {
        action: argus_service::taskmgr::ManageTaskmgrAction,
    },
    SetInterval {
        ms: u64,
    },
    SetPaused {
        paused: bool,
    },
    ProcessDetails {
        pid: u32,
        create_time: Option<i64>,
        path: Option<String>,
    },
    CheckSignature {
        path: String,
    },
    InspectProcess(argus_core::inspector::Request),
    DiskDetails {
        index: u32,
    },
    /// Runs one interactive hardware self-test off the interface thread.
    RunHardwareTest {
        kind: argus_core::hardware_test::HardwareTestKind,
    },
    KillProcess {
        pid: u32,
        create_time: i64,
        force: bool,
    },
    CreateDump {
        pid: u32,
        create_time: i64,
    },
    RegisteredDebugger,
    DebugProcess {
        pid: u32,
        create_time: i64,
    },
    ControlProcessWindow {
        pid: u32,
        create_time: i64,
        /// The window to act on (the one the menu showed), as a handle; a
        /// test control may leave it out to act on the process's front-most
        /// taskbar window.
        window: Option<isize>,
        action: WindowAction,
    },
    RevealInExplorer {
        path: String,
    },
    GetSettings,
    PrivilegedServiceStatus,
    ManagePrivilegedService {
        action: argus_service::ManageServiceAction,
    },
    SetLanguage {
        language: Language,
    },
    SetTheme {
        theme: Theme,
    },
    AdministratorStatus,
    SetAdministratorMode {
        enabled: bool,
        defer: bool,
        repair: Option<bool>,
    },
    ApplyAdministratorMode,
    CompleteOnboarding {
        version: u32,
    },
    SetWhatsNew {
        enabled: bool,
    },
    SetUpdateNotify {
        enabled: bool,
    },
    SetHardwareAcceleration {
        enabled: bool,
    },
    SetGraphicsAdapter {
        adapter: GraphicsAdapter,
    },
    NoteVersionSeen,
    SetCloseToTray {
        enabled: bool,
    },
    SetAiAccess {
        enabled: bool,
    },
    AiAccessStatus,
    TaskOverview,
    TaskSeries {
        start_ms: i64,
        end_ms: i64,
    },
    StartTask {
        title: Option<String>,
        kind: argus_app::tasks_timeline::TaskKind,
        roots: Vec<argus_app::tasks_timeline::ProcessInstance>,
    },
    AttachTask {
        task_id: u64,
        process: argus_app::tasks_timeline::ProcessInstance,
    },
    TaskPhase {
        task_id: u64,
        name: Option<String>,
    },
    EndTask {
        task_id: u64,
    },
    RemoveTask {
        task_id: u64,
    },
    SetTaskAutomation {
        enabled: bool,
    },
    AddTaskProgram {
        rule: String,
    },
    RemoveTaskProgram {
        rule: String,
    },
    SetTray(TrayPatch),
    SetDesktopMonitor(DesktopMonitorPatch),
    SetTaskbarMonitor(TaskbarMonitorPatch),
    SetThresholds(ThresholdsPatch),
    SetBackgroundIntervals {
        minimized: u64,
        tray: u64,
    },
    SetHotkey {
        hotkey: String,
    },
    SetHotkeyEnabled {
        enabled: bool,
    },
    SuspendHotkey,
    ResumeHotkey,
    SetAutostart {
        enabled: bool,
    },
    SetRules {
        rules: Vec<ProcessRule>,
    },
    RuleStats,
    HistoryRange,
    HistoryPoints {
        from: i64,
        to: i64,
        bucket: i64,
        origin: i64,
        keys: Vec<String>,
    },
    HistoryEvents {
        from: i64,
        to: i64,
    },
    HistoryChannels {
        from: i64,
        to: i64,
    },
    HistoryFrame {
        ts: i64,
    },
    HistoryTable {
        from: i64,
        to: i64,
        trend: String,
        points: usize,
    },
    HistoryUsage,
    WatchProcess {
        action: WatchAction,
    },
    WatchPoints {
        pid: u32,
        create_time: i64,
        from: i64,
        to: i64,
        bucket: i64,
        origin: i64,
        keys: Vec<String>,
    },
    SetHistoryEnabled {
        enabled: bool,
    },
    SetHistoryOptions {
        options: HistoryOptionsPatch,
    },
    HistoryMove {
        dir: String,
        move_records: bool,
    },
    HistoryResetDir {
        move_records: bool,
    },
    HistoryOpenDir,
    SetKernelSensors {
        enabled: bool,
        /// The user agreed to replace a PawnIO registration other software
        /// made (`AppReply::SensorDriverForeign`).
        replace: bool,
    },
    ClearHistory,
    Quit,
    UpdateStatus,
    CheckUpdate,
    InstallUpdate,
    SetUpdateSettings {
        check: bool,
        channel: UpdateChannel,
        route: UpdateRoute,
        proxy: String,
    },
    OpenReleasePage {
        version: String,
    },
    OpenSensorDriverPage,
    OpenHomepage,
    OpenRepository,
    OpenDownloadPage,
    OpenProjectPage {
        page: String,
    },
    /// The guide's section on resolving an error a card shows.
    OpenHelp {
        help: crate::help::Help,
    },
    OpenLatestRelease,
    OpenCommunity,
    OpenChannel,
    OpenLogDir,
    PortableCleanup {
        delete_data: bool,
    },
    RevealPortableAndQuit,
    OpenWindowsAppsSettings,
    ListServices,
    ControlService {
        name: String,
        action: ServiceAction,
    },
    SetServiceStartType {
        name: String,
        start_type: StartType,
    },
    DeleteService {
        name: String,
    },
    SetServiceStartTypeRegistry {
        name: String,
        start_type: StartType,
    },
    OpenServicesConsole,
    ListStartup,
    ListDevices {
        include_hidden: bool,
    },
    DeviceDetails {
        id: String,
    },
    ListVolumes,
    ScanCleanup,
    ApplyCleanup {
        categories: Vec<String>,
    },
    ListInstalledApps,
    UninstallApp {
        id: String,
    },
    SetDeviceState {
        instance_id: String,
        enable: bool,
    },
    RemoveDevice {
        instance_id: String,
        delete_driver: bool,
    },
    RescanDevices {
        synchronous: bool,
    },
    ListDriverPackages,
    SearchDriverUpdates,
    InstallDriver {
        inf_path: String,
    },
    RollbackDriver {
        instance_id: String,
    },
    SetWakeArmed {
        instance_id: String,
        enable: bool,
    },
    OpenDeviceManager,
    OpenAddHardwareWizard,
    PickDriverInf,
    SetStartupEnabled {
        id: String,
        enabled: bool,
    },
    DeleteStartupItem {
        id: String,
    },
    ListConnections,
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
    FindLockers {
        paths: Vec<String>,
    },
    PickPath {
        folder: bool,
        task: Option<bool>,
    },
    ExportConfig {
        path: PathBuf,
        preferences: Preferences,
    },
    ReadConfigImport {
        path: PathBuf,
    },
    ApplyImportedSettings {
        settings: Box<Settings>,
    },
    FinishConfigImport {
        previous_settings: Box<Settings>,
        prefs_write: std::sync::mpsc::Receiver<std::io::Result<()>>,
    },
    ProcessBatch(ProcessBatchRequest),
}

/// Password-free representation stored in `Desktop::pending` for completion matching.
#[derive(Debug, Clone)]
pub enum PendingCommand {
    Unit(&'static str),
    Pid {
        command: &'static str,
        pid: u32,
    },
    CreateDump {
        pid: u32,
        create_time: i64,
    },
    WatchProcess {
        op: &'static str,
    },
    WatchPoints {
        pid: u32,
        create_time: i64,
        from: i64,
        to: i64,
        bucket: i64,
        origin: i64,
        keys: Vec<String>,
    },
    HistoryPoints {
        from: i64,
        to: i64,
        bucket: i64,
        origin: i64,
        keys: Vec<String>,
    },
    HistoryFrame {
        ts: i64,
    },
    HistoryTable {
        from: i64,
        to: i64,
        trend: String,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
}

impl PendingCommand {
    pub fn command_name(&self) -> &'static str {
        match self {
            Self::Unit(name) => name,
            Self::Pid { command, .. } => command,
            Self::CreateDump { .. } => "create_dump",
            Self::WatchProcess { .. } => "watch_process",
            Self::WatchPoints { .. } => "watch_points",
            Self::HistoryPoints { .. } => "history_points",
            Self::HistoryFrame { .. } => "history_frame",
            Self::HistoryTable { .. } => "history_table",
            Self::ServiceStartType { .. } => "set_service_start_type",
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            Self::Pid { pid, .. } => Some(*pid),
            Self::CreateDump { pid, .. } => Some(*pid),
            Self::WatchPoints { pid, .. } => Some(*pid),
            _ => None,
        }
    }

    pub fn is_setter(&self) -> bool {
        self.command_name().starts_with("set_")
    }
}

/// Strongly typed reply variants produced by [`AppCommand`] execution or `--test` `resolve`.
#[allow(clippy::large_enum_variant)]
pub enum AppReply {
    Unit,
    DesktopShell(Option<crate::explorer::Identity>),
    TaskManagerStatus(argus_service::taskmgr::Status),
    ProcessDetails(ProcessDetails),
    Signature(argus_core::Signature),
    Inspection(argus_core::inspector::Report),
    DiskDetails(Box<DiskDetails>),
    HardwareTest(Box<argus_core::hardware_test::HardwareTestResult>),
    Text(String),
    OptionalText(Option<String>),
    Settings(SettingsView),
    PrivilegedServiceStatus(ServiceStatus),
    AdministratorStatus(argus_service::admin::Status),
    AiAccessStatus(argus_app::automation::AccessStatus),
    TaskOverview(argus_app::tasks_timeline::TaskOverview),
    TaskSeries(argus_app::tasks_timeline::TaskSeriesView),
    RuleStats(HashMap<String, RuleStats>),
    HistoryRange(Option<(i64, i64)>),
    Series(history::HistorySeries),
    HistoryEvents(history::HistoryEvents),
    HistoryChannels(Vec<history::HistoryChannel>),
    HistoryFrame(Option<history::HistoryFrame>),
    HistoryTable(history::HistoryTable),
    HistoryUsage(argus_app::commands::HistoryUsageView),
    WatchProcess(Option<WatchView>),
    UpdateStatus(UpdateStatus),
    Services(Vec<ServiceInfo>),
    ServiceDeletion(argus_app::commands::ServiceDeletion),
    Startup(Vec<StartupItem>),
    Devices(argus_core::devices::DeviceTree),
    DeviceDetails(Option<argus_core::devices::DeviceDetails>),
    Volumes(Vec<argus_core::volumes::VolumeSpace>),
    CleanupScan(Vec<argus_core::cleanup::CleanupCategory>),
    CleanupResult(argus_core::cleanup::CleanupResult),
    InstalledApps(Vec<argus_core::apps::InstalledApp>),
    DeviceOp(argus_service::DeviceOpOutcome),
    DriverPackages(Vec<argus_core::device_drivers::DriverPackage>),
    DriverUpdates(argus_core::device_drivers::DriverUpdateSearch),
    Connections(Vec<Connection>),
    LockReport(LockReport),
    Batch(BatchReply),
    /// Preparing the kernel sensors stopped at a PawnIO registration other
    /// software made outside the official folders: the message, and the card
    /// asks whether to replace it.
    SensorDriverForeign(String),
    ImportedConfig(Box<ImportedConfig>),
    SettingsBackup(Box<Settings>),
    PortableCleanup(crate::portable_cleanup::PortableCleanupReport),
}

impl AppReply {
    #[cfg(test)]
    pub fn into_value(self) -> Value {
        match self {
            Self::Unit => Value::Null,
            Self::DesktopShell(v) => serde_json::to_value(v).expect("serializable desktop shell"),
            Self::TaskManagerStatus(v) => {
                serde_json::to_value(v).expect("serializable taskmgr status")
            }
            Self::ProcessDetails(v) => {
                serde_json::to_value(v).expect("serializable process details")
            }
            Self::Signature(v) => serde_json::to_value(v).expect("serializable signature"),
            Self::Inspection(v) => serde_json::to_value(v).expect("serializable inspection"),
            Self::DiskDetails(v) => serde_json::to_value(v).expect("serializable disk details"),
            Self::HardwareTest(v) => {
                serde_json::to_value(v).expect("serializable hardware test result")
            }
            Self::Text(v) | Self::SensorDriverForeign(v) => Value::String(v),
            Self::OptionalText(v) => serde_json::to_value(v).expect("serializable optional text"),
            Self::Settings(v) => serde_json::to_value(v).expect("serializable settings view"),
            Self::PrivilegedServiceStatus(v) => {
                serde_json::to_value(v).expect("serializable service status")
            }
            Self::AdministratorStatus(v) => {
                serde_json::to_value(v).expect("serializable admin status")
            }
            Self::AiAccessStatus(v) => {
                serde_json::to_value(v).expect("serializable AI access status")
            }
            Self::TaskOverview(v) => serde_json::to_value(v).expect("serializable task overview"),
            Self::TaskSeries(v) => serde_json::to_value(v).expect("serializable task series"),
            Self::RuleStats(v) => serde_json::to_value(v).expect("serializable rule stats"),
            Self::HistoryRange(v) => serde_json::to_value(v).expect("serializable history range"),
            Self::Series(v) => serde_json::to_value(v).expect("serializable history series"),
            Self::HistoryEvents(v) => serde_json::to_value(v).expect("serializable history events"),
            Self::HistoryChannels(v) => {
                serde_json::to_value(v).expect("serializable history channels")
            }
            Self::HistoryFrame(v) => serde_json::to_value(v).expect("serializable history frame"),
            Self::HistoryTable(v) => serde_json::to_value(v).expect("serializable history table"),
            Self::HistoryUsage(v) => serde_json::to_value(v).expect("serializable history usage"),
            Self::WatchProcess(v) => serde_json::to_value(v).expect("serializable watch view"),
            Self::UpdateStatus(v) => serde_json::to_value(v).expect("serializable update status"),
            Self::Services(v) => serde_json::to_value(v).expect("serializable services"),
            Self::ServiceDeletion(v) => {
                serde_json::to_value(v).expect("serializable service deletion")
            }
            Self::Startup(v) => serde_json::to_value(v).expect("serializable startup items"),
            Self::Devices(v) => serde_json::to_value(v).expect("serializable devices"),
            Self::DeviceDetails(v) => serde_json::to_value(v).expect("serializable device details"),
            Self::Volumes(v) => serde_json::to_value(v).expect("serializable volumes"),
            Self::CleanupScan(v) => serde_json::to_value(v).expect("serializable cleanup scan"),
            Self::CleanupResult(v) => serde_json::to_value(v).expect("serializable cleanup result"),
            Self::InstalledApps(v) => serde_json::to_value(v).expect("serializable installed apps"),
            Self::DeviceOp(v) => serde_json::to_value(v).expect("serializable device outcome"),
            Self::DriverPackages(v) => {
                serde_json::to_value(v).expect("serializable driver packages")
            }
            Self::DriverUpdates(v) => serde_json::to_value(v).expect("serializable driver updates"),
            Self::Connections(v) => serde_json::to_value(v).expect("serializable connections"),
            Self::LockReport(v) => serde_json::to_value(v).expect("serializable lock report"),
            Self::ImportedConfig(v) => json!({ "appVersion": v.app_version }),
            Self::SettingsBackup(v) => {
                serde_json::to_value(*v).expect("serializable settings backup")
            }
            Self::PortableCleanup(v) => {
                serde_json::to_value(v).expect("serializable portable cleanup report")
            }
            Self::Batch(v) => json!({
                "kind": v.kind,
                "command": v.command,
                "name": v.name,
                "priority": v.priority,
                "on": v.on,
                "picked": v.picked,
                "results": v.results.into_iter().map(|item| {
                    let ok = item.result.is_ok();
                    let value = match item.result {
                        Ok(BatchItemValue::Done) => Value::Null,
                        Ok(BatchItemValue::Priority(p)) => serde_json::to_value(p).unwrap_or(Value::Null),
                        Ok(BatchItemValue::TreeKill(report)) => serde_json::to_value(report).unwrap_or(Value::Null),
                        Err(err) => err.to_value(),
                    };
                    json!({ "payload": { "pid": item.pid }, "ok": ok, "value": value })
                }).collect::<Vec<_>>(),
            }),
        }
    }

    /// ACL boundary deserializing `--test` `resolve` JSON payloads into typed replies.
    pub fn from_resolve(command: &str, value: Value) -> Result<Self, HostActionError> {
        let decode_err = || HostActionError::Message(argus_core::tr!("app.invalidRequest"));
        match command {
            "inspect_process" => serde_json::from_value(value)
                .map(Self::Inspection)
                .map_err(|_| decode_err()),
            "desktop_shell" => serde_json::from_value(value)
                .map(Self::DesktopShell)
                .map_err(|_| decode_err()),
            "process_details" => serde_json::from_value(value)
                .map(Self::ProcessDetails)
                .map_err(|_| decode_err()),
            "check_signature" => serde_json::from_value(value)
                .map(Self::Signature)
                .map_err(|_| decode_err()),
            "disk_details" => serde_json::from_value::<DiskDetails>(value)
                .map(|d| Self::DiskDetails(Box::new(d)))
                .map_err(|_| decode_err()),
            "run_hardware_test" => {
                serde_json::from_value::<argus_core::hardware_test::HardwareTestResult>(value)
                    .map(|result| Self::HardwareTest(Box::new(result)))
                    .map_err(|_| decode_err())
            }
            "create_dump" => serde_json::from_value(value)
                .map(Self::Text)
                .map_err(|_| decode_err()),
            "registered_debugger" | "pick_path" | "pick_driver_inf" => {
                serde_json::from_value(value)
                    .map(Self::OptionalText)
                    .map_err(|_| decode_err())
            }
            "task_overview"
            | "start_task"
            | "attach_task"
            | "task_phase"
            | "end_task"
            | "remove_task"
            | "set_task_automation"
            | "add_task_program"
            | "remove_task_program" => serde_json::from_value(value)
                .map(Self::TaskOverview)
                .map_err(|_| decode_err()),
            "task_series" => serde_json::from_value(value)
                .map(Self::TaskSeries)
                .map_err(|_| decode_err()),
            "get_settings"
            | "set_language"
            | "set_theme"
            | "complete_onboarding"
            | "set_whats_new"
            | "set_update_notify"
            | "set_hardware_acceleration"
            | "set_graphics_adapter"
            | "note_version_seen"
            | "set_close_to_tray"
            | "set_ai_access"
            | "set_tray"
            | "set_desktop_monitor"
            | "set_taskbar_monitor"
            | "set_thresholds"
            | "set_background_intervals"
            | "set_hotkey"
            | "set_hotkey_enabled"
            | "resume_hotkey"
            | "set_autostart"
            | "set_rules"
            | "set_history_enabled"
            | "set_history_options"
            | "history_move"
            | "history_reset_dir"
            | "set_kernel_sensors"
            | "set_update_settings" => serde_json::from_value(value)
                .map(Self::Settings)
                .map_err(|_| decode_err()),
            "privileged_service_status" | "manage_privileged_service" => {
                serde_json::from_value(value)
                    .map(Self::PrivilegedServiceStatus)
                    .map_err(|_| decode_err())
            }
            "administrator_status" | "set_administrator_mode" => serde_json::from_value(value)
                .map(Self::AdministratorStatus)
                .map_err(|_| decode_err()),
            "ai_access_status" => serde_json::from_value(value)
                .map(Self::AiAccessStatus)
                .map_err(|_| decode_err()),
            "task_manager_status" | "manage_task_manager" => serde_json::from_value(value)
                .map(Self::TaskManagerStatus)
                .map_err(|_| decode_err()),
            "history_range" => serde_json::from_value(value)
                .map(Self::HistoryRange)
                .map_err(|_| decode_err()),
            "history_channels" => serde_json::from_value(value)
                .map(Self::HistoryChannels)
                .map_err(|_| decode_err()),
            "history_points" | "watch_points" => serde_json::from_value(value)
                .map(Self::Series)
                .map_err(|_| decode_err()),
            "history_events" => serde_json::from_value(value)
                .map(Self::HistoryEvents)
                .map_err(|_| decode_err()),
            // No frame at the moment asked for is told as null.
            "history_frame" => serde_json::from_value(value)
                .map(Self::HistoryFrame)
                .map_err(|_| decode_err()),
            "history_table" => serde_json::from_value(value)
                .map(Self::HistoryTable)
                .map_err(|_| decode_err()),
            "watch_process" => serde_json::from_value(value)
                .map(Self::WatchProcess)
                .map_err(|_| decode_err()),
            "update_status" | "check_update" => serde_json::from_value(value)
                .map(Self::UpdateStatus)
                .map_err(|_| decode_err()),
            "delete_service" => serde_json::from_value(value)
                .map(Self::ServiceDeletion)
                .map_err(|_| decode_err()),
            "find_lockers" => serde_json::from_value(value)
                .map(Self::LockReport)
                .map_err(|_| decode_err()),
            "list_services" => serde_json::from_value(value)
                .map(Self::Services)
                .map_err(|_| decode_err()),
            "list_startup" => serde_json::from_value(value)
                .map(Self::Startup)
                .map_err(|_| decode_err()),
            "list_devices" => serde_json::from_value(value)
                .map(Self::Devices)
                .map_err(|_| decode_err()),
            "device_details" => serde_json::from_value(value)
                .map(Self::DeviceDetails)
                .map_err(|_| decode_err()),
            "list_volumes" => serde_json::from_value(value)
                .map(Self::Volumes)
                .map_err(|_| decode_err()),
            "scan_cleanup" => serde_json::from_value(value)
                .map(Self::CleanupScan)
                .map_err(|_| decode_err()),
            "apply_cleanup" => serde_json::from_value(value)
                .map(Self::CleanupResult)
                .map_err(|_| decode_err()),
            "list_installed_apps" => serde_json::from_value(value)
                .map(Self::InstalledApps)
                .map_err(|_| decode_err()),
            "set_device_state" | "remove_device" | "rescan_devices" | "install_driver"
            | "rollback_driver" | "set_wake_armed" => serde_json::from_value(value)
                .map(Self::DeviceOp)
                .map_err(|_| decode_err()),
            "list_driver_packages" => serde_json::from_value(value)
                .map(Self::DriverPackages)
                .map_err(|_| decode_err()),
            "search_driver_updates" => serde_json::from_value(value)
                .map(Self::DriverUpdates)
                .map_err(|_| decode_err()),
            "list_connections" => serde_json::from_value(value)
                .map(Self::Connections)
                .map_err(|_| decode_err()),
            "batch" => BatchReply::from_resolve(value).map(Self::Batch),
            "rule_stats" => serde_json::from_value(value)
                .map(Self::RuleStats)
                .map_err(|_| decode_err()),
            "history_usage" => serde_json::from_value(value)
                .map(Self::HistoryUsage)
                .map_err(|_| decode_err()),
            "portable_cleanup" => serde_json::from_value(value)
                .map(Self::PortableCleanup)
                .map_err(|_| decode_err()),
            // A command that answers nothing. One given a payload is either
            // misnamed in the step file or missing above.
            _ if value.is_null() => Ok(Self::Unit),
            _ => {
                log::warn!("resolve: {command} takes no payload");
                Err(decode_err())
            }
        }
    }
}

impl AppCommand {
    pub fn command_name(&self) -> &'static str {
        match self {
            Self::DesktopShell => "desktop_shell",
            Self::RestartExplorer { .. } => "restart_explorer",
            Self::RunTask(_) => "run_task",
            Self::OpenUserAccounts => "open_user_accounts",
            Self::SignOutUser { .. } => "sign_out_user",
            Self::TaskManagerStatus => "task_manager_status",
            Self::OpenNativeTaskManager => "open_native_task_manager",
            Self::ManageTaskManager { .. } => "manage_task_manager",
            Self::SetInterval { .. } => "set_interval",
            Self::SetPaused { .. } => "set_paused",
            Self::ProcessDetails { .. } => "process_details",
            Self::CheckSignature { .. } => "check_signature",
            Self::InspectProcess(_) => "inspect_process",
            Self::DiskDetails { .. } => "disk_details",
            Self::RunHardwareTest { .. } => "run_hardware_test",
            Self::KillProcess { .. } => "kill_process",
            Self::CreateDump { .. } => "create_dump",
            Self::RegisteredDebugger => "registered_debugger",
            Self::DebugProcess { .. } => "debug_process",
            Self::ControlProcessWindow { .. } => "control_process_window",
            Self::RevealInExplorer { .. } => "reveal_in_explorer",
            Self::GetSettings => "get_settings",
            Self::PrivilegedServiceStatus => "privileged_service_status",
            Self::ManagePrivilegedService { .. } => "manage_privileged_service",
            Self::SetLanguage { .. } => "set_language",
            Self::SetTheme { .. } => "set_theme",
            Self::AdministratorStatus => "administrator_status",
            Self::SetAdministratorMode { .. } => "set_administrator_mode",
            Self::ApplyAdministratorMode => "apply_administrator_mode",
            Self::CompleteOnboarding { .. } => "complete_onboarding",
            Self::SetWhatsNew { .. } => "set_whats_new",
            Self::SetUpdateNotify { .. } => "set_update_notify",
            Self::SetHardwareAcceleration { .. } => "set_hardware_acceleration",
            Self::SetGraphicsAdapter { .. } => "set_graphics_adapter",
            Self::NoteVersionSeen => "note_version_seen",
            Self::SetCloseToTray { .. } => "set_close_to_tray",
            Self::SetAiAccess { .. } => "set_ai_access",
            Self::AiAccessStatus => "ai_access_status",
            Self::TaskOverview => "task_overview",
            Self::TaskSeries { .. } => "task_series",
            Self::StartTask { .. } => "start_task",
            Self::AttachTask { .. } => "attach_task",
            Self::TaskPhase { .. } => "task_phase",
            Self::EndTask { .. } => "end_task",
            Self::RemoveTask { .. } => "remove_task",
            Self::SetTaskAutomation { .. } => "set_task_automation",
            Self::AddTaskProgram { .. } => "add_task_program",
            Self::RemoveTaskProgram { .. } => "remove_task_program",
            Self::SetTray(_) => "set_tray",
            Self::SetDesktopMonitor(_) => "set_desktop_monitor",
            Self::SetTaskbarMonitor(_) => "set_taskbar_monitor",
            Self::SetThresholds(_) => "set_thresholds",
            Self::SetBackgroundIntervals { .. } => "set_background_intervals",
            Self::SetHotkey { .. } => "set_hotkey",
            Self::SetHotkeyEnabled { .. } => "set_hotkey_enabled",
            Self::SuspendHotkey => "suspend_hotkey",
            Self::ResumeHotkey => "resume_hotkey",
            Self::SetAutostart { .. } => "set_autostart",
            Self::SetRules { .. } => "set_rules",
            Self::RuleStats => "rule_stats",
            Self::HistoryRange => "history_range",
            Self::HistoryPoints { .. } => "history_points",
            Self::HistoryEvents { .. } => "history_events",
            Self::HistoryChannels { .. } => "history_channels",
            Self::HistoryFrame { .. } => "history_frame",
            Self::HistoryTable { .. } => "history_table",
            Self::HistoryUsage => "history_usage",
            Self::WatchProcess { .. } => "watch_process",
            Self::WatchPoints { .. } => "watch_points",
            Self::SetHistoryEnabled { .. } => "set_history_enabled",
            Self::SetHistoryOptions { .. } => "set_history_options",
            Self::HistoryMove { .. } => "history_move",
            Self::HistoryResetDir { .. } => "history_reset_dir",
            Self::HistoryOpenDir => "history_open_dir",
            Self::SetKernelSensors { .. } => "set_kernel_sensors",
            Self::ClearHistory => "clear_history",
            Self::Quit => "quit",
            Self::UpdateStatus => "update_status",
            Self::CheckUpdate => "check_update",
            Self::InstallUpdate => "install_update",
            Self::SetUpdateSettings { .. } => "set_update_settings",
            Self::OpenReleasePage { .. } => "open_release_page",
            Self::OpenSensorDriverPage => "open_sensor_driver_page",
            Self::OpenHomepage => "open_homepage",
            Self::OpenRepository => "open_repository",
            Self::OpenDownloadPage => "open_download_page",
            Self::OpenProjectPage { .. } => "open_project_page",
            Self::OpenHelp { .. } => "open_help",
            Self::OpenLatestRelease => "open_latest_release",
            Self::OpenCommunity => "open_community",
            Self::OpenChannel => "open_channel",
            Self::OpenLogDir => "open_log_dir",
            Self::PortableCleanup { .. } => "portable_cleanup",
            Self::RevealPortableAndQuit => "reveal_portable_and_quit",
            Self::OpenWindowsAppsSettings => "open_windows_apps_settings",
            Self::ListServices => "list_services",
            Self::ControlService { .. } => "control_service",
            Self::SetServiceStartType { .. } => "set_service_start_type",
            Self::DeleteService { .. } => "delete_service",
            Self::SetServiceStartTypeRegistry { .. } => "set_service_start_type_registry",
            Self::OpenServicesConsole => "open_services_console",
            Self::ListStartup => "list_startup",
            Self::ListDevices { .. } => "list_devices",
            Self::DeviceDetails { .. } => "device_details",
            Self::ListVolumes => "list_volumes",
            Self::ScanCleanup => "scan_cleanup",
            Self::ApplyCleanup { .. } => "apply_cleanup",
            Self::ListInstalledApps => "list_installed_apps",
            Self::UninstallApp { .. } => "uninstall_app",
            Self::SetDeviceState { .. } => "set_device_state",
            Self::RemoveDevice { .. } => "remove_device",
            Self::RescanDevices { .. } => "rescan_devices",
            Self::ListDriverPackages => "list_driver_packages",
            Self::SearchDriverUpdates => "search_driver_updates",
            Self::InstallDriver { .. } => "install_driver",
            Self::RollbackDriver { .. } => "rollback_driver",
            Self::SetWakeArmed { .. } => "set_wake_armed",
            Self::OpenDeviceManager => "open_device_manager",
            Self::OpenAddHardwareWizard => "open_add_hardware_wizard",
            Self::PickDriverInf => "pick_driver_inf",
            Self::SetStartupEnabled { .. } => "set_startup_enabled",
            Self::DeleteStartupItem { .. } => "delete_startup_item",
            Self::ListConnections => "list_connections",
            Self::CloseConnection { .. } => "close_connection",
            Self::FindLockers { .. } => "find_lockers",
            Self::PickPath { .. } => "pick_path",
            Self::ExportConfig { .. } => "export_config",
            Self::ReadConfigImport { .. } => "read_config_import",
            Self::ApplyImportedSettings { .. } => "apply_imported_settings",
            Self::FinishConfigImport { .. } => "finish_config_import",
            Self::ProcessBatch(_) => "batch",
        }
    }

    pub fn is_main_thread(&self) -> bool {
        matches!(
            self,
            Self::GetSettings
                | Self::SetTheme { .. }
                | Self::SetLanguage { .. }
                | Self::SetInterval { .. }
                | Self::SetPaused { .. }
                | Self::SetHotkey { .. }
                | Self::SetHotkeyEnabled { .. }
                | Self::SuspendHotkey
                | Self::ResumeHotkey
                | Self::Quit
        )
    }

    pub fn is_setter(&self) -> bool {
        self.command_name().starts_with("set_")
    }
}

/// Cloneable UI action payloads carried inside menu items and buttons (`Action::Invoke`).
/// Intentionally excludes `RunTask` so `TaskOptions` stays strictly move-only.
#[derive(Debug, Clone)]
pub enum UiCommand {
    OpenServicesConsole,
    ControlService {
        name: String,
        action: ServiceAction,
        display: Option<String>,
    },
    SetServiceStartType {
        name: String,
        start_type: StartType,
        display: Option<String>,
        registry_start_type_allowed: bool,
    },
    SetStartupEnabled {
        id: String,
        enabled: bool,
        name: Option<String>,
    },
    RevealInExplorer {
        path: String,
    },
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
    ControlProcessWindow {
        pid: u32,
        create_time: i64,
        /// The handle of the window the menu showed: the action goes to that
        /// window only, never to another of the process's windows.
        window: isize,
        action: WindowAction,
        name: Option<String>,
    },
    OpenUserAccounts,
    SetTheme {
        theme: Theme,
    },
    SetTray(TrayPatch),
    SetDesktopMonitor(DesktopMonitorPatch),
    SetTaskbarMonitor(TaskbarMonitorPatch),
}

impl UiCommand {
    pub fn into_request(self) -> (AppCommand, RequestMeta) {
        match self {
            Self::OpenServicesConsole => (AppCommand::OpenServicesConsole, RequestMeta::default()),
            Self::ControlService {
                name,
                action,
                display,
            } => (
                AppCommand::ControlService {
                    name: name.clone(),
                    action,
                },
                RequestMeta {
                    target_name: Some(name),
                    display,
                    service_action: Some(action),
                    ..Default::default()
                },
            ),
            Self::SetServiceStartType {
                name,
                start_type,
                display,
                registry_start_type_allowed,
            } => (
                AppCommand::SetServiceStartType {
                    name: name.clone(),
                    start_type,
                },
                RequestMeta {
                    target_name: Some(name),
                    display,
                    registry_start_type_allowed,
                    ..Default::default()
                },
            ),
            Self::SetStartupEnabled { id, enabled, name } => {
                let meta = RequestMeta::startup(&id, name);
                (AppCommand::SetStartupEnabled { id, enabled }, meta)
            }
            Self::RevealInExplorer { path } => (
                AppCommand::RevealInExplorer { path },
                RequestMeta::default(),
            ),
            Self::CloseConnection {
                local_address,
                local_port,
                remote_address,
                remote_port,
            } => {
                let connection = Some((
                    endpoint(&local_address, local_port),
                    endpoint(&remote_address, remote_port),
                ));
                (
                    AppCommand::CloseConnection {
                        local_address,
                        local_port,
                        remote_address,
                        remote_port,
                    },
                    RequestMeta {
                        connection,
                        ..Default::default()
                    },
                )
            }
            Self::ControlProcessWindow {
                pid,
                create_time,
                window,
                action,
                name,
            } => (
                AppCommand::ControlProcessWindow {
                    pid,
                    create_time,
                    window: Some(window),
                    action,
                },
                RequestMeta {
                    target_name: name,
                    ..Default::default()
                },
            ),
            Self::OpenUserAccounts => (AppCommand::OpenUserAccounts, RequestMeta::default()),
            Self::SetTheme { theme } => (AppCommand::SetTheme { theme }, RequestMeta::default()),
            Self::SetTray(patch) => (AppCommand::SetTray(patch), RequestMeta::default()),
            Self::SetDesktopMonitor(patch) => {
                (AppCommand::SetDesktopMonitor(patch), RequestMeta::default())
            }
            Self::SetTaskbarMonitor(patch) => {
                (AppCommand::SetTaskbarMonitor(patch), RequestMeta::default())
            }
        }
    }
}

impl AppCommand {
    pub fn is_fixture_allowed(&self) -> bool {
        matches!(
            self,
            Self::GetSettings
                | Self::SetInterval { .. }
                | Self::SetPaused { .. }
                | Self::UpdateStatus
                | Self::SetTheme { .. }
                | Self::SetLanguage { .. }
                | Self::SetHardwareAcceleration { .. }
                | Self::SetGraphicsAdapter { .. }
                | Self::SetDesktopMonitor(_)
                | Self::SetTaskbarMonitor(_)
                | Self::SetThresholds(_)
        )
    }

    pub fn is_fixture_polled_skip(&self) -> bool {
        matches!(
            self,
            Self::DesktopShell
                | Self::RegisteredDebugger
                | Self::ListServices
                | Self::ListStartup
                | Self::ListDevices { .. }
                | Self::DeviceDetails { .. }
                | Self::ListDriverPackages
                | Self::SearchDriverUpdates
                | Self::ListVolumes
                | Self::ListConnections
                | Self::HistoryUsage
                | Self::TaskManagerStatus
                | Self::PrivilegedServiceStatus
                | Self::AiAccessStatus
                | Self::TaskOverview
                | Self::TaskSeries { .. }
                | Self::UpdateStatus
                | Self::RuleStats
        )
    }

    pub fn pending(&self) -> PendingCommand {
        match self {
            Self::KillProcess { pid, .. } => PendingCommand::Pid {
                command: "kill_process",
                pid: *pid,
            },
            Self::CreateDump { pid, create_time } => PendingCommand::CreateDump {
                pid: *pid,
                create_time: *create_time,
            },
            Self::DebugProcess { pid, .. } => PendingCommand::Pid {
                command: "debug_process",
                pid: *pid,
            },
            Self::ControlProcessWindow { pid, .. } => PendingCommand::Pid {
                command: "control_process_window",
                pid: *pid,
            },
            Self::WatchProcess { action } => PendingCommand::WatchProcess {
                op: match action {
                    WatchAction::Start { .. } => "start",
                    WatchAction::Stop => "stop",
                    WatchAction::SelectRun { .. } => "selectRun",
                    WatchAction::Page { .. } => "page",
                    WatchAction::Runs { .. } => "runs",
                    WatchAction::Status => "status",
                    WatchAction::Delete => "delete",
                },
            },
            Self::WatchPoints {
                pid,
                create_time,
                from,
                to,
                bucket,
                origin,
                keys,
            } => PendingCommand::WatchPoints {
                pid: *pid,
                create_time: *create_time,
                from: *from,
                to: *to,
                bucket: *bucket,
                origin: *origin,
                keys: keys.clone(),
            },
            Self::HistoryPoints {
                from,
                to,
                bucket,
                origin,
                keys,
            } => PendingCommand::HistoryPoints {
                from: *from,
                to: *to,
                bucket: *bucket,
                origin: *origin,
                keys: keys.clone(),
            },
            Self::HistoryFrame { ts } => PendingCommand::HistoryFrame { ts: *ts },
            Self::HistoryTable {
                from, to, trend, ..
            } => PendingCommand::HistoryTable {
                from: *from,
                to: *to,
                trend: trend.clone(),
            },
            Self::SetServiceStartType { name, start_type } => PendingCommand::ServiceStartType {
                name: name.clone(),
                start_type: *start_type,
            },
            other => PendingCommand::Unit(other.command_name()),
        }
    }

    pub fn skipped_args(&self, meta: &RequestMeta) -> Value {
        match self {
            Self::RunTask(opts) => json!({
                "options": {
                    "command": opts.command,
                    "identity": opts.identity,
                    "allPrivileges": opts.all_privileges,
                    "user": opts.user,
                    "hasPassword": !opts.password.is_empty(),
                    "otherElevated": opts.other_elevated,
                    "elevated": opts.elevated,
                }
            }),
            Self::ControlProcessWindow {
                pid,
                create_time,
                window,
                action,
            } => {
                let mut map = json!({
                    "pid": pid,
                    "createTime": create_time,
                    "action": action,
                });
                if let Some(window) = window {
                    map["window"] = json!(window);
                }
                if let Some(name) = &meta.target_name {
                    map["name"] = Value::String(name.clone());
                }
                map
            }
            Self::KillProcess {
                pid,
                create_time,
                force,
            } => json!({ "pid": pid, "createTime": create_time, "force": force }),
            Self::CreateDump { pid, create_time } => {
                json!({ "pid": pid, "createTime": create_time })
            }
            Self::DebugProcess { pid, create_time } => {
                json!({ "pid": pid, "createTime": create_time })
            }
            Self::RestartExplorer { pid, create_time } => {
                json!({ "pid": pid, "createTime": create_time })
            }
            Self::SignOutUser {
                user,
                domain,
                sessions,
            } => json!({ "user": user, "domain": domain, "sessions": sessions }),
            Self::CheckSignature { path } => json!({ "path": path }),
            Self::ManageTaskManager { action } => json!({ "action": action }),
            Self::ManagePrivilegedService { action } => json!({ "action": action }),
            Self::ProcessDetails {
                pid,
                create_time,
                path,
            } => match create_time {
                Some(create_time) => {
                    json!({ "pid": pid, "createTime": create_time, "path": path })
                }
                None => json!({ "pid": pid, "path": path }),
            },
            Self::InspectProcess(request) => json!({ "request": request }),
            Self::DiskDetails { index } => json!({ "index": index }),
            Self::RevealInExplorer { path } => json!({ "path": path }),
            Self::SetAdministratorMode {
                enabled,
                defer,
                repair,
            } => json!({ "enabled": enabled, "defer": defer, "repair": repair }),
            Self::CompleteOnboarding { version } => json!({ "version": version }),
            Self::SetWhatsNew { enabled }
            | Self::SetUpdateNotify { enabled }
            | Self::SetCloseToTray { enabled }
            | Self::SetAiAccess { enabled }
            | Self::SetHotkeyEnabled { enabled }
            | Self::SetAutostart { enabled }
            | Self::SetHistoryEnabled { enabled } => json!({ "enabled": enabled }),
            Self::SetKernelSensors { enabled, replace } => {
                json!({ "enabled": enabled, "replace": replace })
            }
            Self::SetTray(patch) => json!(patch),
            Self::SetBackgroundIntervals { minimized, tray } => {
                json!({ "minimized": minimized, "tray": tray })
            }
            Self::SetHotkey { hotkey } => json!({ "hotkey": hotkey }),
            Self::SetRules { rules } => json!({ "rules": rules }),
            Self::HistoryPoints {
                from,
                to,
                bucket,
                origin,
                keys,
            } => {
                json!({ "from": from, "to": to, "bucket": bucket, "origin": origin, "keys": keys })
            }
            Self::HistoryEvents { from, to } | Self::HistoryChannels { from, to } => {
                json!({ "from": from, "to": to })
            }
            Self::TaskSeries { start_ms, end_ms } => {
                json!({ "startMs": start_ms, "endMs": end_ms })
            }
            Self::HistoryFrame { ts } => json!({ "ts": ts }),
            Self::HistoryTable {
                from,
                to,
                trend,
                points,
            } => json!({ "from": from, "to": to, "trend": trend, "points": points }),
            Self::WatchProcess { action } => json!({ "action": action }),
            Self::WatchPoints {
                pid,
                create_time,
                from,
                to,
                bucket,
                origin,
                keys,
            } => {
                json!({ "pid": pid, "createTime": create_time, "from": from, "to": to, "bucket": bucket, "origin": origin, "keys": keys })
            }
            Self::SetHistoryOptions { .. } => Value::Object(Default::default()),
            Self::HistoryMove { dir, move_records } => {
                json!({ "dir": dir, "moveRecords": move_records })
            }
            Self::HistoryResetDir { move_records } => json!({ "moveRecords": move_records }),
            Self::SetUpdateSettings {
                check,
                channel,
                route,
                proxy,
            } => json!({ "check": check, "channel": channel, "route": route, "proxy": proxy }),
            Self::OpenReleasePage { version } => json!({ "version": version }),
            Self::OpenProjectPage { page } => json!({ "page": page }),
            Self::OpenHelp { help } => json!({ "help": help.name() }),
            Self::ControlService { name, action } => json!({ "name": name, "action": action }),
            Self::SetServiceStartType { name, start_type }
            | Self::SetServiceStartTypeRegistry { name, start_type } => {
                json!({ "name": name, "startType": start_type })
            }
            Self::DeleteService { name } => json!({ "name": name }),
            Self::SetStartupEnabled { id, enabled } => json!({ "id": id, "enabled": enabled }),
            Self::DeleteStartupItem { id } => json!({ "id": id }),
            Self::CloseConnection {
                local_address,
                local_port,
                remote_address,
                remote_port,
            } => json!({
                "localAddress": local_address,
                "localPort": local_port,
                "remoteAddress": remote_address,
                "remotePort": remote_port,
            }),
            Self::FindLockers { paths } => json!({ "paths": paths }),
            Self::PickPath { folder, task } => json!({ "folder": folder, "task": task }),
            Self::InstallDriver { inf_path } => json!({ "infPath": inf_path }),
            Self::RollbackDriver { instance_id } => json!({ "instanceId": instance_id }),
            Self::SetWakeArmed {
                instance_id,
                enable,
            } => json!({ "instanceId": instance_id, "enable": enable }),
            Self::PortableCleanup { delete_data } => json!({ "deleteData": delete_data }),
            _ => json!({}),
        }
    }

    /// ACL boundary deserializing `--test` `hold` / `resolve` JSON commands into typed `(AppCommand, RequestMeta)`.
    ///
    /// Only the commands a step file, a scenario or a script holds or
    /// resolves are here, not every command: a test that needs another adds
    /// its arm. A unit test reads the step files and refuses one that names a
    /// command this cannot build.
    pub fn from_test_control(
        command: &str,
        args: &Value,
    ) -> Result<(Self, RequestMeta), HostActionError> {
        fn arg<T: serde::de::DeserializeOwned>(
            args: &Value,
            key: &str,
        ) -> Result<T, HostActionError> {
            serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null))
                .map_err(|_| HostActionError::Message(argus_core::tr!("app.invalidRequest")))
        }
        fn arg_or_default<T: serde::de::DeserializeOwned + Default>(args: &Value, key: &str) -> T {
            args.get(key)
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default()
        }
        fn optional_i64_arg(args: &Value, keys: &[&str]) -> Result<Option<i64>, HostActionError> {
            let invalid = || HostActionError::Message(argus_core::tr!("app.invalidRequest"));
            for key in keys {
                let Some(value) = args.get(*key) else {
                    continue;
                };
                if value.is_null() {
                    return Ok(None);
                }
                return value.as_i64().map(Some).ok_or_else(invalid);
            }
            Ok(None)
        }
        let meta = RequestMeta::from_json(args);
        let cmd = match command {
            "inspect_process" => Self::InspectProcess(arg_or_default(args, "request")),
            "run_task" => Self::RunTask(arg_or_default(args, "options")),
            "sign_out_user" => Self::SignOutUser {
                user: arg_or_default(args, "user"),
                domain: arg_or_default(args, "domain"),
                sessions: arg_or_default(args, "sessions"),
            },
            "disk_details" => Self::DiskDetails {
                index: arg_or_default(args, "index"),
            },
            "run_hardware_test" => Self::RunHardwareTest {
                kind: arg_or_default(args, "kind"),
            },
            "kill_process" => Self::KillProcess {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                force: arg_or_default(args, "force"),
            },
            "create_dump" => Self::CreateDump {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
            },
            "registered_debugger" => Self::RegisteredDebugger,
            "control_process_window" => Self::ControlProcessWindow {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                // Left out: the process's front-most taskbar window. A value
                // that is not a handle is refused, not read as left out.
                window: arg(args, "window")?,
                action: args
                    .get("action")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(WindowAction::BringToFront),
            },
            "privileged_service_status" => Self::PrivilegedServiceStatus,
            "manage_privileged_service" => Self::ManagePrivilegedService {
                action: arg(args, "action")?,
            },
            "set_kernel_sensors" => Self::SetKernelSensors {
                enabled: arg_or_default(args, "enabled"),
                replace: arg_or_default(args, "replace"),
            },
            "watch_process" => Self::WatchProcess {
                action: arg(args, "action")?,
            },
            "task_overview" => Self::TaskOverview,
            "task_series" => Self::TaskSeries {
                start_ms: optional_i64_arg(args, &["startMs", "start_ms", "start"])?
                    .unwrap_or(i64::MIN),
                end_ms: optional_i64_arg(args, &["endMs", "end_ms", "end"])?.unwrap_or(i64::MAX),
            },
            "start_task" => Self::StartTask {
                title: arg_or_default(args, "title"),
                kind: arg_or_default(args, "kind"),
                roots: arg_or_default(args, "roots"),
            },
            "attach_task" => Self::AttachTask {
                task_id: arg(args, "taskId")?,
                process: arg(args, "process")?,
            },
            "task_phase" => Self::TaskPhase {
                task_id: arg(args, "taskId")?,
                name: arg_or_default(args, "name"),
            },
            "end_task" => Self::EndTask {
                task_id: arg(args, "taskId")?,
            },
            "remove_task" => Self::RemoveTask {
                task_id: arg(args, "taskId")?,
            },
            "set_task_automation" => Self::SetTaskAutomation {
                enabled: arg(args, "enabled")?,
            },
            "add_task_program" => Self::AddTaskProgram {
                rule: arg(args, "rule")?,
            },
            "remove_task_program" => Self::RemoveTaskProgram {
                rule: arg(args, "rule")?,
            },
            "delete_service" => Self::DeleteService {
                name: arg_or_default(args, "name"),
            },
            "set_startup_enabled" => Self::SetStartupEnabled {
                id: arg_or_default(args, "id"),
                enabled: arg_or_default(args, "enabled"),
            },
            "delete_startup_item" => Self::DeleteStartupItem {
                id: arg_or_default(args, "id"),
            },
            "find_lockers" => Self::FindLockers {
                paths: arg_or_default(args, "paths"),
            },
            "pick_path" => Self::PickPath {
                folder: arg_or_default(args, "folder"),
                task: arg_or_default(args, "task"),
            },
            "pick_driver_inf" => Self::PickDriverInf,
            "list_driver_packages" => Self::ListDriverPackages,
            "search_driver_updates" => Self::SearchDriverUpdates,
            "install_driver" => Self::InstallDriver {
                inf_path: arg_or_default(args, "infPath"),
            },
            "rollback_driver" => Self::RollbackDriver {
                instance_id: arg_or_default(args, "instanceId"),
            },
            "set_wake_armed" => Self::SetWakeArmed {
                instance_id: arg_or_default(args, "instanceId"),
                enable: arg_or_default(args, "enable"),
            },
            "open_device_manager" => Self::OpenDeviceManager,
            "open_add_hardware_wizard" => Self::OpenAddHardwareWizard,
            "batch" => Self::ProcessBatch(ProcessBatchRequest {
                kind: "end".into(),
                operation: BatchOperation::KillProcess { force: false },
                name: meta.target_name.clone().unwrap_or_default(),
                priority: None,
                on: None,
                picked: None,
                targets: Vec::new(),
            }),
            "portable_cleanup" => Self::PortableCleanup {
                delete_data: arg_or_default(args, "deleteData"),
            },
            _ => {
                return Err(HostActionError::Message(argus_core::tr!(
                    "app.invalidRequest"
                )));
            }
        };
        let meta = match &cmd {
            Self::SetStartupEnabled { id, .. } | Self::DeleteStartupItem { id } => {
                RequestMeta::startup(id, meta.target_name)
            }
            _ => meta,
        };
        Ok((cmd, meta))
    }
}

#[cfg(test)]
mod tests {
    use super::{AppCommand, AppReply, HostActionError};
    use serde_json::{Value, json};

    /// Every `hold` and `resolve` inside a step file: the command and its
    /// arguments.
    fn held(value: &Value, found: &mut Vec<(String, Value)>) {
        match value {
            Value::Array(items) => items.iter().for_each(|item| held(item, found)),
            Value::Object(fields) => {
                for key in ["hold", "resolve"] {
                    if let Some(command) = value[key]["command"].as_str() {
                        found.push((command.to_owned(), value[key]["args"].clone()));
                    }
                }
                fields.values().for_each(|inner| held(inner, found));
            }
            _ => {}
        }
    }

    #[test]
    fn task_series_args_default_to_the_full_i64_range_and_keep_json_i64() {
        let (command, _) = AppCommand::from_test_control("task_series", &json!({})).unwrap();
        match command {
            AppCommand::TaskSeries { start_ms, end_ms } => {
                assert_eq!((start_ms, end_ms), (i64::MIN, i64::MAX));
            }
            _ => panic!("expected task series"),
        }
        let (command, _) = AppCommand::from_test_control(
            "task_series",
            &json!({ "startMs": i64::MIN, "endMs": i64::MAX }),
        )
        .unwrap();
        let value = command.skipped_args(&Default::default());
        assert_eq!(value["startMs"], json!(i64::MIN));
        assert_eq!(value["endMs"], json!(i64::MAX));
        assert!(AppCommand::from_test_control("task_series", &json!({ "startMs": 1.5 })).is_err());
        assert!(
            AppCommand::from_test_control("task_series", &json!({ "startMs": "1000" })).is_err()
        );

        let mut reply = argus_app::tasks_timeline::TaskSeriesView::default();
        reply.tasks.insert(
            7,
            vec![argus_app::tasks_timeline::TaskResourceSample {
                at: 1000,
                ..Default::default()
            }],
        );
        reply.processes.insert(
            7,
            vec![argus_app::tasks_timeline::TaskProcessSeries {
                pid: 100,
                create_time: 500,
                samples: vec![argus_app::tasks_timeline::TaskResourceSample {
                    at: 1000,
                    ..Default::default()
                }],
            }],
        );
        let encoded = serde_json::to_value(&reply).unwrap();
        assert_eq!(encoded["tasks"]["7"][0]["at"], 1000);
        assert_eq!(encoded["processes"]["7"][0]["pid"], 100);
        let decoded = AppReply::from_resolve("task_series", encoded).unwrap();
        match decoded {
            AppReply::TaskSeries(view) => {
                assert_eq!(view.tasks[&7].len(), 1);
                assert_eq!(view.processes[&7][0].create_time, 500);
            }
            _ => panic!("expected task series reply"),
        }
    }

    #[test]
    fn a_startup_request_tells_a_scheduled_task_by_its_id_not_its_name() {
        use super::{RequestMeta, UiCommand};
        // Two entries of one name from different sources.
        for (id, task) in [
            (r"userTask|\Contoso\Updater", true),
            (r"systemTask|\Updater", true),
            ("hkcuRun|Updater", false),
            ("userFolder|Updater.lnk", false),
            ("package|Contoso.Updater_8wekyb3d8bbwe|Updater", false),
        ] {
            let (_, toggled) = UiCommand::SetStartupEnabled {
                id: id.into(),
                enabled: false,
                name: Some("Updater".into()),
            }
            .into_request();
            assert_eq!(toggled.scheduled_task, task, "{id}");
            assert_eq!(toggled.target_name.as_deref(), Some("Updater"));
            assert_eq!(RequestMeta::startup(id, None).scheduled_task, task, "{id}");
            for command in ["set_startup_enabled", "delete_startup_item"] {
                let (_, meta) = AppCommand::from_test_control(
                    command,
                    &json!({ "id": id, "name": "Updater", "enabled": false }),
                )
                .unwrap();
                assert_eq!(meta.scheduled_task, task, "{command} {id}");
            }
        }
        // Other requests name no startup entry.
        let (_, meta) =
            AppCommand::from_test_control("delete_service", &json!({ "name": "Updater" })).unwrap();
        assert!(!meta.scheduled_task);
    }

    #[test]
    fn every_command_a_step_file_holds_or_resolves_can_be_built() {
        let steps =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/window-probe/steps");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(&steps).expect("step files") {
            let path = entry.unwrap().path();
            if path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                let before = found.len();
                held(
                    &serde_json::from_str(&text).expect("a step file"),
                    &mut found,
                );
                for (command, args) in &found[before..] {
                    assert!(
                        AppCommand::from_test_control(command, args).is_ok(),
                        "{}: add `{command}` to AppCommand::from_test_control",
                        path.display()
                    );
                }
            }
        }
        assert!(!found.is_empty());
        // A command nothing holds is refused, not built from defaults.
        assert!(AppCommand::from_test_control("quit", &json!({})).is_err());
    }

    #[test]
    fn a_window_action_names_the_window_the_menu_showed() {
        use super::UiCommand;
        use argus_core::app_windows::WindowAction;
        let (command, meta) = UiCommand::ControlProcessWindow {
            pid: 300,
            create_time: 50,
            window: 0x0004_0a2e,
            action: WindowAction::Close,
            name: Some("Editor".into()),
        }
        .into_request();
        assert!(matches!(
            command,
            AppCommand::ControlProcessWindow {
                pid: 300,
                create_time: 50,
                window: Some(0x0004_0a2e),
                action: WindowAction::Close,
            }
        ));
        assert_eq!(command.skipped_args(&meta)["window"], json!(0x0004_0a2e));
        // A test control may leave the window out, to act on the process's
        // front-most taskbar window; a value that is not a handle is refused.
        let read = |args: Value| {
            AppCommand::from_test_control("control_process_window", &args).map(|(command, _)| {
                match command {
                    AppCommand::ControlProcessWindow { window, .. } => window,
                    _ => panic!("a window action"),
                }
            })
        };
        assert_eq!(read(json!({"pid": 300, "createTime": 50})).ok(), Some(None));
        assert_eq!(
            read(json!({"pid": 300, "createTime": 50, "window": 0x0004_0a2e})).ok(),
            Some(Some(0x0004_0a2e))
        );
        assert!(read(json!({"pid": 300, "createTime": 50, "window": "front"})).is_err());
    }

    #[test]
    fn a_replayed_failure_reads_back_the_host_s_own_errors() {
        for error in [
            HostActionError::ServiceOutdated,
            HostActionError::AccessDeniedPrivileged,
            HostActionError::Routing("unreachable".into()),
            HostActionError::guided("stopped".into(), Some(crate::help::Help::FolderWritable)),
        ] {
            let read = HostActionError::from_resolve("delete_service", error.to_value());
            assert_eq!(read.kind(), error.kind());
            assert_eq!(read.help(), error.help());
            assert!(!matches!(read, HostActionError::Message(_)));
        }
        // Without a section to open it is a plain message.
        assert!(matches!(
            HostActionError::guided("stopped".into(), None),
            HostActionError::Message(_)
        ));
        // Errors of the collection layer still come through as themselves.
        assert!(matches!(
            HostActionError::from_resolve("delete_service", json!({"kind": "accessDenied"})),
            HostActionError::Action(argus_core::actions::ActionError::AccessDenied)
        ));
        assert!(matches!(
            HostActionError::from_resolve(
                "delete_service",
                json!({"kind": "os", "message": {"code": 0x8007_0020u32}})
            ),
            HostActionError::Action(argus_core::actions::ActionError::Os { code: 0x8007_0020 })
        ));
    }

    #[test]
    fn only_a_cause_is_worded_after_the_name_of_what_failed() {
        use argus_core::actions::ActionError;
        // A code is shown with the system's words, whatever they are here.
        let os = HostActionError::Action(ActionError::Os { code: 0x8007_0020 });
        assert!(os.cause().is_some_and(|text| text.contains("0x80070020")));
        assert_eq!(
            HostActionError::Action(ActionError::Shell { code: 0x7C })
                .cause()
                .as_deref(),
            Some("SHFileOperation 0x7C")
        );
        assert!(HostActionError::Routing("x".into()).cause().is_some());
        // These have a text of their own for each action, or none.
        for error in [
            HostActionError::Action(ActionError::AccessDenied),
            HostActionError::Action(ActionError::WindowRejected),
            HostActionError::Action(ActionError::Failed),
            HostActionError::Message("x".into()),
            HostActionError::ServiceOutdated,
        ] {
            assert!(error.cause().is_none(), "{}", error.kind());
        }
    }

    #[test]
    fn optional_text_replies_read_a_text_and_none() {
        let present = AppReply::from_resolve("registered_debugger", json!("vsjitdebugger.exe"))
            .expect("debugger string");
        assert!(matches!(
            present,
            AppReply::OptionalText(Some(text)) if text == "vsjitdebugger.exe"
        ));

        let absent =
            AppReply::from_resolve("registered_debugger", Value::Null).expect("null debugger");
        assert!(matches!(absent, AppReply::OptionalText(None)));
    }

    #[test]
    fn a_replayed_reply_is_decoded_or_refused_never_dropped() {
        let administrator = serde_json::to_value(argus_service::admin::Status::default()).unwrap();
        for command in ["administrator_status", "set_administrator_mode"] {
            assert!(matches!(
                AppReply::from_resolve(command, administrator.clone()),
                Ok(AppReply::AdministratorStatus(_))
            ));
        }
        let task_manager = serde_json::to_value(argus_service::taskmgr::Status::default()).unwrap();
        for command in ["task_manager_status", "manage_task_manager"] {
            assert!(matches!(
                AppReply::from_resolve(command, task_manager.clone()),
                Ok(AppReply::TaskManagerStatus(_))
            ));
        }
        assert!(matches!(
            AppReply::from_resolve("history_range", json!([1, 2])),
            Ok(AppReply::HistoryRange(Some((1, 2))))
        ));
        assert!(matches!(
            AppReply::from_resolve("history_range", Value::Null),
            Ok(AppReply::HistoryRange(None))
        ));
        assert!(matches!(
            AppReply::from_resolve("history_channels", json!([])),
            Ok(AppReply::HistoryChannels(channels)) if channels.is_empty()
        ));
        assert!(matches!(
            AppReply::from_resolve("history_frame", Value::Null),
            Ok(AppReply::HistoryFrame(None))
        ));

        // What the rules did, what the history takes and a process's details,
        // as the fixtures give them: whatever is left out is the type's
        // default.
        assert!(matches!(
            AppReply::from_resolve("rule_stats", json!({"game.exe": {"applied": 2}})),
            Ok(AppReply::RuleStats(stats)) if stats["game.exe"].applied == 2 && stats["game.exe"].denied == 0
        ));
        assert!(matches!(
            AppReply::from_resolve("history_usage", json!({"bytes": 4096, "custom": true})),
            Ok(AppReply::HistoryUsage(view)) if view.usage.bytes == 4096 && view.custom
        ));
        assert!(matches!(
            AppReply::from_resolve(
                "process_details",
                json!({"pid": 7, "accessible": true, "integrity": "high"})
            ),
            Ok(AppReply::ProcessDetails(details))
                if details.pid == 7
                    && details.accessible
                    && details.integrity == Some(argus_core::details::Integrity::High)
                    && details.architecture.is_none()
        ));
        assert!(
            AppReply::from_resolve("process_details", json!({"integrity": "trusted"})).is_err()
        );
        for command in ["rule_stats", "history_usage", "process_details"] {
            assert!(
                AppReply::from_resolve(command, Value::Null).is_err(),
                "{command}"
            );
        }

        // What the history page asks about its window: read as told, with
        // whatever is left out the type's default; never without a payload,
        // and not with what the history does not tell.
        for command in ["history_points", "watch_points"] {
            let series = json!({"bucket": 1000, "ts": [1000], "series": {"cpu": {"mean": [2.5]}}});
            assert!(matches!(
                AppReply::from_resolve(command, series),
                Ok(AppReply::Series(series))
                    if series.ts == [1000] && series.series["cpu"].mean == [Some(2.5)]
            ));
        }
        let events = json!({"events": [{"kind": "gap", "from": 1, "to": 2, "reason": "sleep"}]});
        assert!(matches!(
            AppReply::from_resolve("history_events", events),
            Ok(AppReply::HistoryEvents(events)) if events.events.len() == 1 && !events.truncated
        ));
        let table = json!({"recorded": 60_000, "processes": [{"name": "a.exe", "pid": 4}]});
        assert!(matches!(
            AppReply::from_resolve("history_table", table),
            Ok(AppReply::HistoryTable(table))
                if table.recorded == 60_000 && table.processes[0].pid == 4
        ));
        assert!(matches!(
            AppReply::from_resolve("history_frame", json!({"ts": 5000, "span": 5000})),
            Ok(AppReply::HistoryFrame(Some(frame))) if frame.ts == 5000 && frame.processes.is_empty()
        ));
        for command in [
            "history_points",
            "watch_points",
            "history_events",
            "history_table",
        ] {
            assert!(
                AppReply::from_resolve(command, Value::Null).is_err(),
                "{command}"
            );
        }
        let gap = json!({"events": [{"kind": "gap", "from": 1, "to": 2, "reason": "asleep"}]});
        assert!(AppReply::from_resolve("history_events", gap).is_err());

        // A command that answers nothing takes no payload.
        assert!(matches!(
            AppReply::from_resolve("kill_process", Value::Null),
            Ok(AppReply::Unit)
        ));
        assert!(AppReply::from_resolve("kill_process", json!(true)).is_err());
        assert!(AppReply::from_resolve("not_a_command", json!({"x": 1})).is_err());
    }
}
