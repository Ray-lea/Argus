//! Strongly typed host command dispatch, request metadata, replies, and errors.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::commands;
use crate::explorer::RestartError;
use crate::hotkey::HotkeyError;
use crate::native_runtime::Host;
use crate::settings::{
    DesktopMonitorPatch, GraphicsAdapter, HistoryOptionsPatch, Language, SettingsView,
    TaskbarMonitorPatch, Theme, TrayIcon, TrayMenu, UpdateChannel, UpdateRoute,
};
use crate::tasks::{TaskError, TaskOptions};
use crate::updater::{InstallError, UpdateStatus};
use argus_core::actions::{ActionError, IoPriority, MemoryPriority, Priority, TreeKillReport};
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
    Message(String),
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

impl From<argus_app::commands::AppActionError> for HostActionError {
    fn from(error: argus_app::commands::AppActionError) -> Self {
        use argus_app::commands::AppActionError;
        match error {
            AppActionError::Action(error) => Self::Action(error),
            AppActionError::ServiceOutdated => Self::ServiceOutdated,
            AppActionError::AccessDeniedPrivileged => Self::AccessDeniedPrivileged,
            AppActionError::Task(error) => Self::Task(error),
            AppActionError::Restart(error) => Self::Restart(error),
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
            Self::Action(ActionError::Os(_)) => "os",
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
            Self::Install(_) | Self::Restart(_) | Self::Message(_) => "failed",
        }
    }

    pub fn localized_message(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Action(error) => {
                crate::errors::format_action_error(error).map(std::borrow::Cow::Owned)
            }
            Self::Install(error) => Some(std::borrow::Cow::Borrowed(error.message.as_str())),
            Self::Message(message) => Some(std::borrow::Cow::Borrowed(message.as_str())),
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
            Self::Message(message) => Value::String(message.clone()),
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
    pub generation: Option<u64>,
    pub history_tip: Option<(i64, i64)>,
    pub history_part: HistoryPart,
    pub history_incremental: bool,
}

impl RequestMeta {
    pub fn from_json(args: &Value) -> Self {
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
            generation: args.get("generation").and_then(Value::as_u64),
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
    TaskManagerReady,
    AppInfo,
    SetInterval {
        ms: u64,
    },
    SetPaused {
        paused: bool,
    },
    ProcessDetails {
        pid: u32,
        path: Option<String>,
    },
    DiskDetails {
        index: u32,
    },
    KillProcess {
        pid: u32,
        create_time: i64,
        force: bool,
    },
    KillProcessTree {
        pid: u32,
        create_time: i64,
    },
    SetPriority {
        pid: u32,
        create_time: i64,
        priority: Priority,
    },
    SetEfficiencyMode {
        pid: u32,
        create_time: i64,
        on: bool,
    },
    SetIoPriority {
        pid: u32,
        create_time: i64,
        priority: IoPriority,
    },
    SetMemoryPriority {
        pid: u32,
        create_time: i64,
        priority: MemoryPriority,
    },
    SetSuspended {
        pid: u32,
        create_time: i64,
        suspend: bool,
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
    SetTray {
        icon: Option<TrayIcon>,
        card: Option<bool>,
        menu: Option<TrayMenu>,
    },
    SetDesktopMonitor(DesktopMonitorPatch),
    SetTaskbarMonitor(TaskbarMonitorPatch),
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
    OpenLatestRelease,
    OpenCommunity,
    OpenChannel,
    OpenLogDir,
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
    AppInfo(commands::AppInfo),
    ProcessDetails(ProcessDetails),
    DiskDetails(Box<DiskDetails>),
    TreeKill(#[allow(dead_code)] TreeKillReport),
    Priority(#[allow(dead_code)] Priority),
    Text(String),
    OptionalText(Option<String>),
    Settings(SettingsView),
    PrivilegedServiceStatus(ServiceStatus),
    AdministratorStatus(argus_service::admin::Status),
    RuleStats(HashMap<String, RuleStats>),
    HistoryRange(Option<(i64, i64)>),
    Series(history::HistorySeries),
    HistoryEvents(history::HistoryEvents),
    HistoryChannels(Vec<history::HistoryChannel>),
    HistoryFrame(Option<history::HistoryFrame>),
    HistoryTable(history::HistoryTable),
    HistoryUsage(commands::HistoryUsageView),
    WatchProcess(Option<WatchView>),
    UpdateStatus(UpdateStatus),
    Services(Vec<ServiceInfo>),
    ServiceDeletion(commands::ServiceDeletion),
    Startup(Vec<StartupItem>),
    Connections(Vec<Connection>),
    LockReport(LockReport),
    Batch(BatchReply),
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
            Self::AppInfo(v) => serde_json::to_value(v).expect("serializable app info"),
            Self::ProcessDetails(v) => {
                serde_json::to_value(v).expect("serializable process details")
            }
            Self::DiskDetails(v) => serde_json::to_value(v).expect("serializable disk details"),
            Self::TreeKill(v) => serde_json::to_value(v).expect("serializable tree kill report"),
            Self::Priority(v) => serde_json::to_value(v).expect("serializable priority"),
            Self::Text(v) => Value::String(v),
            Self::OptionalText(v) => serde_json::to_value(v).expect("serializable optional text"),
            Self::Settings(v) => serde_json::to_value(v).expect("serializable settings view"),
            Self::PrivilegedServiceStatus(v) => {
                serde_json::to_value(v).expect("serializable service status")
            }
            Self::AdministratorStatus(v) => {
                serde_json::to_value(v).expect("serializable admin status")
            }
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
            Self::Connections(v) => serde_json::to_value(v).expect("serializable connections"),
            Self::LockReport(v) => serde_json::to_value(v).expect("serializable lock report"),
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

    /// Serializes variants that feed `Desktop::data` caches; returns `None` for uncached replies.
    pub fn cache_value(&self) -> Option<Value> {
        Some(match self {
            Self::DesktopShell(v) => serde_json::to_value(v).expect("serializable desktop shell"),
            Self::TaskManagerStatus(v) => {
                serde_json::to_value(v).expect("serializable taskmgr status")
            }
            Self::AppInfo(v) => serde_json::to_value(v).expect("serializable app info"),
            Self::ProcessDetails(v) => {
                serde_json::to_value(v).expect("serializable process details")
            }
            Self::DiskDetails(v) => serde_json::to_value(v).expect("serializable disk details"),
            Self::OptionalText(Some(v)) => Value::String(v.clone()),
            Self::OptionalText(None) => Value::Null,
            Self::Settings(v) => serde_json::to_value(v).expect("serializable settings view"),
            Self::PrivilegedServiceStatus(v) => {
                serde_json::to_value(v).expect("serializable service status")
            }
            Self::AdministratorStatus(v) => {
                serde_json::to_value(v).expect("serializable admin status")
            }
            Self::RuleStats(v) => serde_json::to_value(v).expect("serializable rule stats"),
            Self::HistoryUsage(v) => serde_json::to_value(v).expect("serializable history usage"),
            Self::WatchProcess(v) => serde_json::to_value(v).expect("serializable watch view"),
            Self::UpdateStatus(v) => serde_json::to_value(v).expect("serializable update status"),
            Self::Services(v) => serde_json::to_value(v).expect("serializable services"),
            Self::Startup(v) => serde_json::to_value(v).expect("serializable startup items"),
            Self::LockReport(v) => serde_json::to_value(v).expect("serializable lock report"),
            _ => return None,
        })
    }

    /// ACL boundary deserializing `--test` `resolve` JSON payloads into typed replies.
    pub fn from_resolve(command: &str, value: Value) -> Result<Self, HostActionError> {
        let decode_err = || HostActionError::Message(argus_core::tr!("app.invalidRequest"));
        match command {
            "desktop_shell" => serde_json::from_value(value)
                .map(Self::DesktopShell)
                .map_err(|_| decode_err()),
            "disk_details" => serde_json::from_value::<DiskDetails>(value)
                .map(|d| Self::DiskDetails(Box::new(d)))
                .map_err(|_| decode_err()),
            "kill_process_tree" => serde_json::from_value(value)
                .map(Self::TreeKill)
                .map_err(|_| decode_err()),
            "set_priority" => serde_json::from_value(value)
                .map(Self::Priority)
                .map_err(|_| decode_err()),
            "create_dump" => serde_json::from_value(value)
                .map(Self::Text)
                .map_err(|_| decode_err()),
            "registered_debugger" | "pick_path" => serde_json::from_value(value)
                .map(Self::OptionalText)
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
            | "set_tray"
            | "set_desktop_monitor"
            | "set_taskbar_monitor"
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
            "task_manager_status" | "manage_task_manager" => serde_json::from_value(value)
                .map(Self::TaskManagerStatus)
                .map_err(|_| decode_err()),
            "history_range" => serde_json::from_value(value)
                .map(Self::HistoryRange)
                .map_err(|_| decode_err()),
            "history_channels" => serde_json::from_value(value)
                .map(Self::HistoryChannels)
                .map_err(|_| decode_err()),
            "history_frame" if value.is_null() => Ok(Self::HistoryFrame(None)),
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
            "list_connections" => serde_json::from_value(value)
                .map(Self::Connections)
                .map_err(|_| decode_err()),
            "batch" => BatchReply::from_resolve(value).map(Self::Batch),
            // Replies whose types only serialize: there is nothing to read
            // one back with. Refused, where the payload would be dropped and
            // the command complete as if it had answered nothing.
            "app_info" | "process_details" | "rule_stats" | "history_points" | "watch_points"
            | "history_events" | "history_frame" | "history_table" | "history_usage" => {
                log::warn!("resolve: the reply of {command} cannot be read from JSON");
                Err(decode_err())
            }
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
            Self::TaskManagerReady => "task_manager_ready",
            Self::AppInfo => "app_info",
            Self::SetInterval { .. } => "set_interval",
            Self::SetPaused { .. } => "set_paused",
            Self::ProcessDetails { .. } => "process_details",
            Self::DiskDetails { .. } => "disk_details",
            Self::KillProcess { .. } => "kill_process",
            Self::KillProcessTree { .. } => "kill_process_tree",
            Self::SetPriority { .. } => "set_priority",
            Self::SetEfficiencyMode { .. } => "set_efficiency_mode",
            Self::SetIoPriority { .. } => "set_io_priority",
            Self::SetMemoryPriority { .. } => "set_memory_priority",
            Self::SetSuspended { .. } => "set_suspended",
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
            Self::SetTray { .. } => "set_tray",
            Self::SetDesktopMonitor(_) => "set_desktop_monitor",
            Self::SetTaskbarMonitor(_) => "set_taskbar_monitor",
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
            Self::OpenLatestRelease => "open_latest_release",
            Self::OpenCommunity => "open_community",
            Self::OpenChannel => "open_channel",
            Self::OpenLogDir => "open_log_dir",
            Self::ListServices => "list_services",
            Self::ControlService { .. } => "control_service",
            Self::SetServiceStartType { .. } => "set_service_start_type",
            Self::DeleteService { .. } => "delete_service",
            Self::SetServiceStartTypeRegistry { .. } => "set_service_start_type_registry",
            Self::OpenServicesConsole => "open_services_console",
            Self::ListStartup => "list_startup",
            Self::SetStartupEnabled { .. } => "set_startup_enabled",
            Self::DeleteStartupItem { .. } => "delete_startup_item",
            Self::ListConnections => "list_connections",
            Self::CloseConnection { .. } => "close_connection",
            Self::FindLockers { .. } => "find_lockers",
            Self::PickPath { .. } => "pick_path",
            Self::ProcessBatch(_) => "batch",
        }
    }

    pub fn is_main_thread(&self) -> bool {
        matches!(
            self,
            Self::GetSettings
                | Self::AppInfo
                | Self::SetTheme { .. }
                | Self::SetLanguage { .. }
                | Self::SetInterval { .. }
                | Self::SetPaused { .. }
                | Self::SetHotkey { .. }
                | Self::SetHotkeyEnabled { .. }
                | Self::SuspendHotkey
                | Self::ResumeHotkey
                | Self::Quit
                | Self::TaskManagerReady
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
        action: WindowAction,
        name: Option<String>,
    },
    OpenUserAccounts,
    SetTheme {
        theme: Theme,
    },
    SetTray {
        icon: Option<TrayIcon>,
        card: Option<bool>,
        menu: Option<TrayMenu>,
    },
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
                AppCommand::ControlService { name, action },
                RequestMeta {
                    display,
                    ..Default::default()
                },
            ),
            Self::SetServiceStartType {
                name,
                start_type,
                display,
                registry_start_type_allowed,
            } => (
                AppCommand::SetServiceStartType { name, start_type },
                RequestMeta {
                    display,
                    registry_start_type_allowed,
                    ..Default::default()
                },
            ),
            Self::SetStartupEnabled { id, enabled, name } => (
                AppCommand::SetStartupEnabled { id, enabled },
                RequestMeta {
                    target_name: name,
                    ..Default::default()
                },
            ),
            Self::RevealInExplorer { path } => (
                AppCommand::RevealInExplorer { path },
                RequestMeta::default(),
            ),
            Self::CloseConnection {
                local_address,
                local_port,
                remote_address,
                remote_port,
            } => (
                AppCommand::CloseConnection {
                    local_address,
                    local_port,
                    remote_address,
                    remote_port,
                },
                RequestMeta::default(),
            ),
            Self::ControlProcessWindow {
                pid,
                create_time,
                action,
                name,
            } => (
                AppCommand::ControlProcessWindow {
                    pid,
                    create_time,
                    action,
                },
                RequestMeta {
                    target_name: name,
                    ..Default::default()
                },
            ),
            Self::OpenUserAccounts => (AppCommand::OpenUserAccounts, RequestMeta::default()),
            Self::SetTheme { theme } => (AppCommand::SetTheme { theme }, RequestMeta::default()),
            Self::SetTray { icon, card, menu } => (
                AppCommand::SetTray { icon, card, menu },
                RequestMeta::default(),
            ),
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
                | Self::AppInfo
                | Self::SetInterval { .. }
                | Self::SetPaused { .. }
                | Self::UpdateStatus
                | Self::SetTheme { .. }
                | Self::SetLanguage { .. }
                | Self::SetHardwareAcceleration { .. }
                | Self::SetGraphicsAdapter { .. }
                | Self::SetDesktopMonitor(_)
                | Self::SetTaskbarMonitor(_)
        )
    }

    pub fn is_fixture_polled_skip(&self) -> bool {
        matches!(
            self,
            Self::DesktopShell
                | Self::RegisteredDebugger
                | Self::ListServices
                | Self::ListStartup
                | Self::ListConnections
                | Self::HistoryUsage
                | Self::TaskManagerStatus
                | Self::PrivilegedServiceStatus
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
            Self::KillProcessTree { pid, .. } => PendingCommand::Pid {
                command: "kill_process_tree",
                pid: *pid,
            },
            Self::SetPriority { pid, .. } => PendingCommand::Pid {
                command: "set_priority",
                pid: *pid,
            },
            Self::SetEfficiencyMode { pid, .. } => PendingCommand::Pid {
                command: "set_efficiency_mode",
                pid: *pid,
            },
            Self::SetIoPriority { pid, .. } => PendingCommand::Pid {
                command: "set_io_priority",
                pid: *pid,
            },
            Self::SetMemoryPriority { pid, .. } => PendingCommand::Pid {
                command: "set_memory_priority",
                pid: *pid,
            },
            Self::SetSuspended { pid, .. } => PendingCommand::Pid {
                command: "set_suspended",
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
                action,
            } => {
                let mut map = json!({
                    "pid": pid,
                    "createTime": create_time,
                    "action": action,
                });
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
            Self::KillProcessTree { pid, create_time } => {
                json!({ "pid": pid, "createTime": create_time })
            }
            Self::SetPriority {
                pid,
                create_time,
                priority,
            } => json!({ "pid": pid, "createTime": create_time, "priority": priority }),
            Self::SetEfficiencyMode {
                pid,
                create_time,
                on,
            } => json!({ "pid": pid, "createTime": create_time, "on": on }),
            Self::SetIoPriority {
                pid,
                create_time,
                priority,
            } => json!({ "pid": pid, "createTime": create_time, "priority": priority }),
            Self::SetMemoryPriority {
                pid,
                create_time,
                priority,
            } => json!({ "pid": pid, "createTime": create_time, "priority": priority }),
            Self::SetSuspended {
                pid,
                create_time,
                suspend,
            } => json!({ "pid": pid, "createTime": create_time, "suspend": suspend }),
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
            Self::ManageTaskManager { action } => json!({ "action": action }),
            Self::ManagePrivilegedService { action } => json!({ "action": action }),
            Self::ProcessDetails { pid, path } => json!({ "pid": pid, "path": path }),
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
            | Self::SetHotkeyEnabled { enabled }
            | Self::SetAutostart { enabled }
            | Self::SetHistoryEnabled { enabled }
            | Self::SetKernelSensors { enabled } => json!({ "enabled": enabled }),
            Self::SetTray { icon, card, menu } => {
                json!({ "icon": icon, "card": card, "menu": menu })
            }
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
            _ => json!({}),
        }
    }

    /// ACL boundary deserializing `--test` `hold` / `resolve` JSON commands into typed `(AppCommand, RequestMeta)`.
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
        let meta = RequestMeta::from_json(args);
        let cmd = match command {
            "desktop_shell" => Self::DesktopShell,
            "restart_explorer" => Self::RestartExplorer {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
            },
            "run_task" => Self::RunTask(arg_or_default(args, "options")),
            "open_user_accounts" => Self::OpenUserAccounts,
            "sign_out_user" => Self::SignOutUser {
                user: arg_or_default(args, "user"),
                domain: arg_or_default(args, "domain"),
                sessions: arg_or_default(args, "sessions"),
            },
            "task_manager_status" => Self::TaskManagerStatus,
            "open_native_task_manager" => Self::OpenNativeTaskManager,
            "manage_task_manager" => Self::ManageTaskManager {
                action: arg(args, "action")?,
            },
            "task_manager_ready" => Self::TaskManagerReady,
            "app_info" => Self::AppInfo,
            "set_interval" => Self::SetInterval {
                ms: arg(args, "ms")?,
            },
            "set_paused" => Self::SetPaused {
                paused: arg(args, "paused")?,
            },
            "process_details" => Self::ProcessDetails {
                pid: arg_or_default(args, "pid"),
                path: arg_or_default(args, "path"),
            },
            "disk_details" => Self::DiskDetails {
                index: arg_or_default(args, "index"),
            },
            "kill_process" => Self::KillProcess {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                force: arg_or_default(args, "force"),
            },
            "kill_process_tree" => Self::KillProcessTree {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
            },
            "set_priority" => Self::SetPriority {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                priority: args
                    .get("priority")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(Priority::Normal),
            },
            "set_efficiency_mode" => Self::SetEfficiencyMode {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                on: arg_or_default(args, "on"),
            },
            "set_io_priority" => Self::SetIoPriority {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                priority: args
                    .get("priority")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(IoPriority::Normal),
            },
            "set_memory_priority" => Self::SetMemoryPriority {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                priority: args
                    .get("priority")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(MemoryPriority::Normal),
            },
            "set_suspended" => Self::SetSuspended {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                suspend: arg_or_default(args, "suspend"),
            },
            "create_dump" => Self::CreateDump {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
            },
            "registered_debugger" => Self::RegisteredDebugger,
            "debug_process" => Self::DebugProcess {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
            },
            "control_process_window" => Self::ControlProcessWindow {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                action: args
                    .get("action")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(WindowAction::BringToFront),
            },
            "reveal_in_explorer" => Self::RevealInExplorer {
                path: arg(args, "path")?,
            },
            "get_settings" => Self::GetSettings,
            "privileged_service_status" => Self::PrivilegedServiceStatus,
            "manage_privileged_service" => Self::ManagePrivilegedService {
                action: arg(args, "action")?,
            },
            "set_language" => Self::SetLanguage {
                language: arg(args, "language")?,
            },
            "set_theme" => Self::SetTheme {
                theme: arg(args, "theme")?,
            },
            "administrator_status" => Self::AdministratorStatus,
            "set_administrator_mode" => Self::SetAdministratorMode {
                enabled: arg(args, "enabled")?,
                defer: arg(args, "defer")?,
                repair: arg_or_default(args, "repair"),
            },
            "apply_administrator_mode" => Self::ApplyAdministratorMode,
            "complete_onboarding" => Self::CompleteOnboarding {
                version: arg(args, "version")?,
            },
            "set_whats_new" => Self::SetWhatsNew {
                enabled: arg(args, "enabled")?,
            },
            "set_update_notify" => Self::SetUpdateNotify {
                enabled: arg(args, "enabled")?,
            },
            "set_hardware_acceleration" => Self::SetHardwareAcceleration {
                enabled: arg(args, "enabled")?,
            },
            "set_graphics_adapter" => Self::SetGraphicsAdapter {
                adapter: arg(args, "adapter")?,
            },
            "note_version_seen" => Self::NoteVersionSeen,
            "set_close_to_tray" => Self::SetCloseToTray {
                enabled: arg(args, "enabled")?,
            },
            "set_tray" => Self::SetTray {
                icon: arg_or_default(args, "icon"),
                card: arg_or_default(args, "card"),
                menu: arg_or_default(args, "menu"),
            },
            "set_desktop_monitor" => Self::SetDesktopMonitor(
                serde_json::from_value(args.clone())
                    .map_err(|_| HostActionError::Message(argus_core::tr!("app.invalidRequest")))?,
            ),
            "set_taskbar_monitor" => Self::SetTaskbarMonitor(
                serde_json::from_value(args.clone())
                    .map_err(|_| HostActionError::Message(argus_core::tr!("app.invalidRequest")))?,
            ),
            "set_background_intervals" => Self::SetBackgroundIntervals {
                minimized: arg(args, "minimized")?,
                tray: arg(args, "tray")?,
            },
            "set_hotkey" => Self::SetHotkey {
                hotkey: arg(args, "hotkey")?,
            },
            "set_hotkey_enabled" => Self::SetHotkeyEnabled {
                enabled: arg(args, "enabled")?,
            },
            "suspend_hotkey" => Self::SuspendHotkey,
            "resume_hotkey" => Self::ResumeHotkey,
            "set_autostart" => Self::SetAutostart {
                enabled: arg(args, "enabled")?,
            },
            "set_rules" => Self::SetRules {
                rules: arg(args, "rules")?,
            },
            "rule_stats" => Self::RuleStats,
            "history_range" => Self::HistoryRange,
            "history_points" => Self::HistoryPoints {
                from: arg(args, "from")?,
                to: arg(args, "to")?,
                bucket: arg(args, "bucket")?,
                origin: arg(args, "origin")?,
                keys: arg(args, "keys")?,
            },
            "history_events" => Self::HistoryEvents {
                from: arg(args, "from")?,
                to: arg(args, "to")?,
            },
            "history_channels" => Self::HistoryChannels {
                from: arg(args, "from")?,
                to: arg(args, "to")?,
            },
            "history_frame" => Self::HistoryFrame {
                ts: arg(args, "ts")?,
            },
            "history_table" => Self::HistoryTable {
                from: arg(args, "from")?,
                to: arg(args, "to")?,
                trend: arg(args, "trend")?,
                points: arg(args, "points")?,
            },
            "history_usage" => Self::HistoryUsage,
            "watch_process" => Self::WatchProcess {
                action: arg(args, "action")?,
            },
            "watch_points" => Self::WatchPoints {
                pid: arg_or_default(args, "pid"),
                create_time: arg_or_default(args, "createTime"),
                from: arg(args, "from")?,
                to: arg(args, "to")?,
                bucket: arg(args, "bucket")?,
                origin: arg(args, "origin")?,
                keys: arg(args, "keys")?,
            },
            "set_history_enabled" => Self::SetHistoryEnabled {
                enabled: arg(args, "enabled")?,
            },
            "set_history_options" => Self::SetHistoryOptions {
                options: arg(args, "options")?,
            },
            "history_move" => Self::HistoryMove {
                dir: arg(args, "dir")?,
                move_records: arg(args, "moveRecords")?,
            },
            "history_reset_dir" => Self::HistoryResetDir {
                move_records: arg(args, "moveRecords")?,
            },
            "history_open_dir" => Self::HistoryOpenDir,
            "set_kernel_sensors" => Self::SetKernelSensors {
                enabled: arg(args, "enabled")?,
            },
            "clear_history" => Self::ClearHistory,
            "quit" => Self::Quit,
            "update_status" => Self::UpdateStatus,
            "check_update" => Self::CheckUpdate,
            "install_update" => Self::InstallUpdate,
            "set_update_settings" => Self::SetUpdateSettings {
                check: arg(args, "check")?,
                channel: arg(args, "channel")?,
                route: arg(args, "route")?,
                proxy: arg(args, "proxy")?,
            },
            "open_release_page" => Self::OpenReleasePage {
                version: arg(args, "version")?,
            },
            "open_sensor_driver_page" => Self::OpenSensorDriverPage,
            "open_homepage" => Self::OpenHomepage,
            "open_repository" => Self::OpenRepository,
            "open_download_page" => Self::OpenDownloadPage,
            "open_project_page" => Self::OpenProjectPage {
                page: arg(args, "page")?,
            },
            "open_latest_release" => Self::OpenLatestRelease,
            "open_community" => Self::OpenCommunity,
            "open_channel" => Self::OpenChannel,
            "open_log_dir" => Self::OpenLogDir,
            "list_services" => Self::ListServices,
            "control_service" => Self::ControlService {
                name: arg_or_default(args, "name"),
                action: arg(args, "action")?,
            },
            "set_service_start_type" => Self::SetServiceStartType {
                name: arg_or_default(args, "name"),
                start_type: args
                    .get("startType")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(StartType::Manual),
            },
            "delete_service" => Self::DeleteService {
                name: arg_or_default(args, "name"),
            },
            "set_service_start_type_registry" => Self::SetServiceStartTypeRegistry {
                name: arg_or_default(args, "name"),
                start_type: args
                    .get("startType")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or(StartType::Manual),
            },
            "open_services_console" => Self::OpenServicesConsole,
            "list_startup" => Self::ListStartup,
            "set_startup_enabled" => Self::SetStartupEnabled {
                id: arg_or_default(args, "id"),
                enabled: arg_or_default(args, "enabled"),
            },
            "delete_startup_item" => Self::DeleteStartupItem {
                id: arg_or_default(args, "id"),
            },
            "list_connections" => Self::ListConnections,
            "close_connection" => Self::CloseConnection {
                local_address: arg_or_default(args, "localAddress"),
                local_port: arg_or_default(args, "localPort"),
                remote_address: arg_or_default(args, "remoteAddress"),
                remote_port: arg_or_default(args, "remotePort"),
            },
            "find_lockers" => Self::FindLockers {
                paths: arg_or_default(args, "paths"),
            },
            "pick_path" => Self::PickPath {
                folder: arg_or_default(args, "folder"),
                task: arg_or_default(args, "task"),
            },
            "batch" => Self::ProcessBatch(ProcessBatchRequest {
                kind: "end".into(),
                operation: BatchOperation::KillProcess { force: false },
                name: meta.target_name.clone().unwrap_or_default(),
                priority: None,
                on: None,
                picked: None,
                targets: Vec::new(),
            }),
            _ => {
                return Err(HostActionError::Message(argus_core::tr!(
                    "app.invalidRequest"
                )));
            }
        };
        Ok((cmd, meta))
    }
}

pub fn execute(host: &Host, command: AppCommand) -> Result<AppReply, HostActionError> {
    let app = host.app();
    let dir = host.history_dir();
    match command {
        AppCommand::DesktopShell => Ok(AppReply::DesktopShell(commands::desktop_shell())),
        AppCommand::RestartExplorer { pid, create_time } => {
            commands::restart_explorer(pid, create_time)?;
            Ok(AppReply::Unit)
        }
        AppCommand::RunTask(options) => {
            commands::run_task(host, options)?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenUserAccounts => {
            commands::open_user_accounts(host)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SignOutUser {
            user,
            domain,
            sessions,
        } => {
            commands::sign_out_user(app, user, domain, sessions)?;
            Ok(AppReply::Unit)
        }
        AppCommand::TaskManagerStatus => {
            Ok(AppReply::TaskManagerStatus(commands::task_manager_status()?))
        }
        AppCommand::OpenNativeTaskManager => {
            commands::open_native_task_manager()?;
            Ok(AppReply::Unit)
        }
        AppCommand::ManageTaskManager { action } => Ok(AppReply::TaskManagerStatus(
            commands::manage_task_manager(action)?,
        )),
        AppCommand::TaskManagerReady => {
            commands::task_manager_ready(host);
            Ok(AppReply::Unit)
        }
        AppCommand::AppInfo => Ok(AppReply::AppInfo(commands::app_info(host))),
        AppCommand::SetInterval { ms } => {
            commands::set_interval(app, ms);
            Ok(AppReply::Unit)
        }
        AppCommand::SetPaused { paused } => {
            commands::set_paused(app, paused);
            Ok(AppReply::Unit)
        }
        AppCommand::ProcessDetails { pid, path } => Ok(AppReply::ProcessDetails(
            commands::process_details(pid, path),
        )),
        AppCommand::DiskDetails { index } => Ok(AppReply::DiskDetails(Box::new(
            commands::disk_details(index),
        ))),
        AppCommand::KillProcess {
            pid,
            create_time,
            force,
        } => {
            commands::kill_process(app, pid, create_time, force)?;
            Ok(AppReply::Unit)
        }
        AppCommand::KillProcessTree { pid, create_time } => Ok(AppReply::TreeKill(
            commands::kill_process_tree(app, pid, create_time)?,
        )),
        AppCommand::SetPriority {
            pid,
            create_time,
            priority,
        } => Ok(AppReply::Priority(commands::set_priority(
            app,
            pid,
            create_time,
            priority,
        )?)),
        AppCommand::SetEfficiencyMode {
            pid,
            create_time,
            on,
        } => {
            commands::set_efficiency_mode(app, pid, create_time, on)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetIoPriority {
            pid,
            create_time,
            priority,
        } => {
            commands::set_io_priority(app, pid, create_time, priority)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetMemoryPriority {
            pid,
            create_time,
            priority,
        } => {
            commands::set_memory_priority(app, pid, create_time, priority)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetSuspended {
            pid,
            create_time,
            suspend,
        } => {
            commands::set_suspended(app, pid, create_time, suspend)?;
            Ok(AppReply::Unit)
        }
        AppCommand::CreateDump { pid, create_time } => Ok(AppReply::Text(commands::create_dump(
            app,
            pid,
            create_time,
        )?)),
        AppCommand::RegisteredDebugger => {
            Ok(AppReply::OptionalText(commands::registered_debugger()))
        }
        AppCommand::DebugProcess { pid, create_time } => {
            commands::debug_process(app, pid, create_time)?;
            Ok(AppReply::Unit)
        }
        AppCommand::ControlProcessWindow {
            pid,
            create_time,
            action,
        } => {
            commands::control_process_window(app, pid, create_time, action)?;
            Ok(AppReply::Unit)
        }
        AppCommand::RevealInExplorer { path } => {
            commands::reveal_in_explorer(path)?;
            Ok(AppReply::Unit)
        }
        AppCommand::GetSettings => Ok(AppReply::Settings(commands::get_settings(host))),
        AppCommand::PrivilegedServiceStatus => Ok(AppReply::PrivilegedServiceStatus(
            commands::privileged_service_status()?,
        )),
        AppCommand::ManagePrivilegedService { action } => Ok(AppReply::PrivilegedServiceStatus(
            commands::manage_privileged_service(app, action)?,
        )),
        AppCommand::SetLanguage { language } => {
            Ok(AppReply::Settings(commands::set_language(host, language)?))
        }
        AppCommand::SetTheme { theme } => Ok(AppReply::Settings(commands::set_theme(host, theme)?)),
        AppCommand::AdministratorStatus => Ok(AppReply::AdministratorStatus(
            commands::administrator_status(host),
        )),
        AppCommand::SetAdministratorMode {
            enabled,
            defer,
            repair,
        } => Ok(AppReply::AdministratorStatus(
            commands::set_administrator_mode(host, enabled, defer, repair)?,
        )),
        AppCommand::ApplyAdministratorMode => {
            commands::apply_administrator_mode(host)?;
            Ok(AppReply::Unit)
        }
        AppCommand::CompleteOnboarding { version } => Ok(AppReply::Settings(
            commands::complete_onboarding(host, version)?,
        )),
        AppCommand::SetWhatsNew { enabled } => {
            Ok(AppReply::Settings(commands::set_whats_new(host, enabled)?))
        }
        AppCommand::SetUpdateNotify { enabled } => Ok(AppReply::Settings(
            commands::set_update_notify(host, enabled)?,
        )),
        AppCommand::SetHardwareAcceleration { enabled } => Ok(AppReply::Settings(
            commands::set_hardware_acceleration(host, enabled)?,
        )),
        AppCommand::SetGraphicsAdapter { adapter } => Ok(AppReply::Settings(
            commands::set_graphics_adapter(host, adapter)?,
        )),
        AppCommand::NoteVersionSeen => Ok(AppReply::Settings(commands::note_version_seen(host)?)),
        AppCommand::SetCloseToTray { enabled } => Ok(AppReply::Settings(
            commands::set_close_to_tray(host, enabled)?,
        )),
        AppCommand::SetTray { icon, card, menu } => Ok(AppReply::Settings(commands::set_tray(
            host, icon, card, menu,
        )?)),
        AppCommand::SetDesktopMonitor(patch) => Ok(AppReply::Settings(
            commands::set_desktop_monitor(host, patch)?,
        )),
        AppCommand::SetTaskbarMonitor(patch) => Ok(AppReply::Settings(
            commands::set_taskbar_monitor(host, patch)?,
        )),
        AppCommand::SetBackgroundIntervals { minimized, tray } => Ok(AppReply::Settings(
            commands::set_background_intervals(host, minimized, tray)?,
        )),
        AppCommand::SetHotkey { hotkey } => {
            Ok(AppReply::Settings(commands::set_hotkey(host, hotkey)?))
        }
        AppCommand::SetHotkeyEnabled { enabled } => Ok(AppReply::Settings(
            commands::set_hotkey_enabled(host, enabled)?,
        )),
        AppCommand::SuspendHotkey => {
            commands::suspend_hotkey(host);
            Ok(AppReply::Unit)
        }
        AppCommand::ResumeHotkey => Ok(AppReply::Settings(commands::resume_hotkey(host))),
        AppCommand::SetAutostart { enabled } => {
            Ok(AppReply::Settings(commands::set_autostart(host, enabled)?))
        }
        AppCommand::SetRules { rules } => Ok(AppReply::Settings(commands::set_rules(host, rules)?)),
        AppCommand::RuleStats => Ok(AppReply::RuleStats(commands::rule_stats(app))),
        AppCommand::HistoryRange => Ok(AppReply::HistoryRange(commands::history_range(dir))),
        AppCommand::HistoryPoints {
            from,
            to,
            bucket,
            origin,
            keys,
        } => Ok(AppReply::Series(commands::history_points(
            dir, from, to, bucket, origin, keys,
        ))),
        AppCommand::HistoryEvents { from, to } => Ok(AppReply::HistoryEvents(
            commands::history_events(dir, from, to)?,
        )),
        AppCommand::HistoryChannels { from, to } => Ok(AppReply::HistoryChannels(
            commands::history_channels(dir, from, to),
        )),
        AppCommand::HistoryFrame { ts } => {
            Ok(AppReply::HistoryFrame(commands::history_frame(dir, ts)))
        }
        AppCommand::HistoryTable {
            from,
            to,
            trend,
            points,
        } => Ok(AppReply::HistoryTable(commands::history_table(
            dir, from, to, trend, points,
        )?)),
        AppCommand::HistoryUsage => Ok(AppReply::HistoryUsage(commands::history_usage(host))),
        AppCommand::WatchProcess { action } => Ok(AppReply::WatchProcess(commands::watch_process(
            host, action,
        )?)),
        AppCommand::WatchPoints {
            pid,
            create_time,
            from,
            to,
            bucket,
            origin,
            keys,
        } => Ok(AppReply::Series(commands::watch_points(
            dir,
            pid,
            create_time,
            from,
            to,
            bucket,
            origin,
            keys,
        )?)),
        AppCommand::SetHistoryEnabled { enabled } => Ok(AppReply::Settings(
            commands::set_history_enabled(host, enabled)?,
        )),
        AppCommand::SetHistoryOptions { options } => Ok(AppReply::Settings(
            commands::set_history_options(host, options)?,
        )),
        AppCommand::HistoryMove { dir, move_records } => Ok(AppReply::Settings(
            commands::history_move(host, dir, move_records)?,
        )),
        AppCommand::HistoryResetDir { move_records } => Ok(AppReply::Settings(
            commands::history_reset_dir(host, move_records)?,
        )),
        AppCommand::HistoryOpenDir => {
            commands::history_open_dir(dir)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetKernelSensors { enabled } => Ok(AppReply::Settings(
            commands::set_kernel_sensors(host, enabled)?,
        )),
        AppCommand::ClearHistory => {
            commands::clear_history(host)?;
            Ok(AppReply::Unit)
        }
        AppCommand::Quit => {
            commands::quit(host);
            Ok(AppReply::Unit)
        }
        AppCommand::UpdateStatus => Ok(AppReply::UpdateStatus(commands::update_status(host))),
        AppCommand::CheckUpdate => Ok(AppReply::UpdateStatus(commands::check_update(host))),
        AppCommand::InstallUpdate => {
            commands::install_update(host)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetUpdateSettings {
            check,
            channel,
            route,
            proxy,
        } => Ok(AppReply::Settings(commands::set_update_settings(
            host, check, channel, route, proxy,
        )?)),
        AppCommand::OpenReleasePage { version } => {
            commands::open_release_page(version)?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenSensorDriverPage => {
            commands::open_sensor_driver_page()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenHomepage => {
            commands::open_homepage()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenRepository => {
            commands::open_repository()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenDownloadPage => {
            commands::open_download_page()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenProjectPage { page } => {
            commands::open_project_page(page)?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenLatestRelease => {
            commands::open_latest_release()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenCommunity => {
            commands::open_community()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenChannel => {
            commands::open_channel()?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenLogDir => {
            commands::open_log_dir(host)?;
            Ok(AppReply::Unit)
        }
        AppCommand::ListServices => Ok(AppReply::Services(commands::list_services(app)?)),
        AppCommand::ControlService { name, action } => {
            commands::control_service(app, name, action)?;
            Ok(AppReply::Unit)
        }
        AppCommand::SetServiceStartType { name, start_type } => {
            commands::set_service_start_type(app, name, start_type)?;
            Ok(AppReply::Unit)
        }
        AppCommand::DeleteService { name } => Ok(AppReply::ServiceDeletion(
            commands::delete_service(app, name)?,
        )),
        AppCommand::SetServiceStartTypeRegistry { name, start_type } => {
            commands::set_service_start_type_registry(app, name, start_type)?;
            Ok(AppReply::Unit)
        }
        AppCommand::OpenServicesConsole => {
            commands::open_services_console()?;
            Ok(AppReply::Unit)
        }
        AppCommand::ListStartup => Ok(AppReply::Startup(commands::list_startup(app))),
        AppCommand::SetStartupEnabled { id, enabled } => {
            commands::set_startup_enabled(id, enabled)?;
            Ok(AppReply::Unit)
        }
        AppCommand::DeleteStartupItem { id } => {
            commands::delete_startup_item(id)?;
            Ok(AppReply::Unit)
        }
        AppCommand::ListConnections => Ok(AppReply::Connections(commands::list_connections())),
        AppCommand::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => {
            commands::close_connection(
                app,
                local_address,
                local_port,
                remote_address,
                remote_port,
            )?;
            Ok(AppReply::Unit)
        }
        AppCommand::FindLockers { paths } => {
            Ok(AppReply::LockReport(commands::find_lockers(paths)?))
        }
        AppCommand::PickPath { folder, task } => Ok(AppReply::OptionalText(commands::pick_path(
            host, folder, task,
        ))),
        AppCommand::ProcessBatch(batch) => {
            let command_name = batch.operation.command_name().to_owned();
            let results = batch
                .targets
                .into_iter()
                .map(|target| {
                    let result = match &batch.operation {
                        BatchOperation::KillProcess { force } => {
                            commands::kill_process(app, target.pid, target.create_time, *force)
                                .map(|()| BatchItemValue::Done)
                        }
                        BatchOperation::KillProcessTree => {
                            commands::kill_process_tree(app, target.pid, target.create_time)
                                .map(BatchItemValue::TreeKill)
                        }
                        BatchOperation::SetPriority(priority) => {
                            commands::set_priority(app, target.pid, target.create_time, *priority)
                                .map(BatchItemValue::Priority)
                        }
                        BatchOperation::SetEfficiencyMode(on) => {
                            commands::set_efficiency_mode(app, target.pid, target.create_time, *on)
                                .map(|()| BatchItemValue::Done)
                        }
                        BatchOperation::SetIoPriority(priority) => commands::set_io_priority(
                            app,
                            target.pid,
                            target.create_time,
                            *priority,
                        )
                        .map(|()| BatchItemValue::Done),
                        BatchOperation::SetMemoryPriority(priority) => {
                            commands::set_memory_priority(
                                app,
                                target.pid,
                                target.create_time,
                                *priority,
                            )
                            .map(|()| BatchItemValue::Done)
                        }
                        BatchOperation::SetSuspended(suspend) => {
                            commands::set_suspended(app, target.pid, target.create_time, *suspend)
                                .map(|()| BatchItemValue::Done)
                        }
                    };
                    BatchItemResult {
                        pid: target.pid,
                        result,
                    }
                })
                .collect();
            Ok(AppReply::Batch(BatchReply {
                kind: batch.kind,
                command: command_name,
                name: batch.name,
                priority: batch.priority,
                on: batch.on,
                picked: batch.picked,
                results,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppReply, HostActionError};
    use serde_json::{Value, json};

    #[test]
    fn a_replayed_failure_reads_back_the_host_s_own_errors() {
        for error in [
            HostActionError::ServiceOutdated,
            HostActionError::AccessDeniedPrivileged,
        ] {
            let read = HostActionError::from_resolve("delete_service", error.to_value());
            assert_eq!(read.kind(), error.kind());
            assert!(!matches!(read, HostActionError::Message(_)));
        }
        // Errors of the collection layer still come through as themselves.
        assert!(matches!(
            HostActionError::from_resolve("delete_service", json!({"kind": "accessDenied"})),
            HostActionError::Action(argus_core::actions::ActionError::AccessDenied)
        ));
    }

    #[test]
    fn optional_text_replies_populate_cache_for_some_and_none() {
        let present = AppReply::from_resolve("registered_debugger", json!("vsjitdebugger.exe"))
            .expect("debugger string");
        assert_eq!(
            present.cache_value(),
            Some(Value::String("vsjitdebugger.exe".into()))
        );

        let absent =
            AppReply::from_resolve("registered_debugger", Value::Null).expect("null debugger");
        assert_eq!(absent.cache_value(), Some(Value::Null));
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

        // A reply that cannot be read back, with a payload or without.
        for command in [
            "app_info",
            "process_details",
            "rule_stats",
            "history_points",
            "watch_points",
            "history_events",
            "history_table",
            "history_usage",
        ] {
            assert!(
                AppReply::from_resolve(command, json!({})).is_err(),
                "{command}"
            );
            assert!(
                AppReply::from_resolve(command, Value::Null).is_err(),
                "{command}"
            );
        }
        assert!(AppReply::from_resolve("history_frame", json!({})).is_err());

        // A command that answers nothing takes no payload.
        assert!(matches!(
            AppReply::from_resolve("kill_process", Value::Null),
            Ok(AppReply::Unit)
        ));
        assert!(AppReply::from_resolve("kill_process", json!(true)).is_err());
        assert!(AppReply::from_resolve("not_a_command", json!({"x": 1})).is_err());
    }
}
