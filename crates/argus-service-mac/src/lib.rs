//! The Windows privileged service, as macOS sees it: nothing is installed
//! and no operation can succeed.
//!
//! This crate exists so the shared host and interface compile and run on
//! macOS without carrying the Win32 service implementation. Its data types
//! mirror the Windows service's wire types (`crates/argus-service`) so the
//! shared interface reads them unchanged; every operation reports that the
//! service is not available, and nothing here pretends to have succeeded.
use std::borrow::Cow;

use argus_core::actions::{ActionError, IoPriority, MemoryPriority, Priority};
use argus_core::services::{ServiceAction, StartType};
use argus_core::{BirthTime, ProcessBirthMs};
use serde::{Deserialize, Serialize};

pub const SERVICE_NAME: &str = if cfg!(debug_assertions) {
    "ArgusPrivilegedDev"
} else {
    "ArgusPrivileged"
};

pub use admin::AdminError;
pub use driver::{DriverError, ForeignDriverReason};

pub fn is_own_service(_name: &str) -> bool {
    false
}

pub fn run_mode() -> Option<i32> {
    None
}

pub fn find_handle_lockers(_paths: Vec<String>) -> argus_core::handles::HandleReport {
    argus_core::handles::HandleReport::default()
}

/// The details page reports that no service can answer, rather than an empty
/// set of readings that would read as a successful query.
pub fn disk_details(index: u32) -> argus_core::hardware::disk_details::DiskDetails {
    use argus_core::hardware::disk_details::{
        DiskDetails, DiskQuery, DiskQueryState, DiskQueryStatus,
    };
    let queried_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    DiskDetails {
        index,
        queried_at,
        queries: vec![DiskQueryStatus {
            query: DiskQuery::Open,
            state: DiskQueryState::ServiceUnavailable,
            win32_error: None,
        }],
        ..DiskDetails::default()
    }
}

// ---- Service installation state -------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceState {
    #[default]
    NotInstalled,
    Running,
    Stopped,
    StartPending,
    StopPending,
    Broken,
    DeletePending,
    Unavailable,
}

impl ServiceState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotInstalled => "notInstalled",
            Self::Running => "running",
            Self::Stopped => "stopped",
            Self::StartPending => "startPending",
            Self::StopPending => "stopPending",
            Self::Broken => "broken",
            Self::DeletePending => "deletePending",
            Self::Unavailable => "unavailable",
        }
    }
}

impl std::fmt::Display for ServiceState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairAction {
    Update,
    Repair,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceStatus {
    pub state: ServiceState,
    pub authorized: bool,
    pub version: Option<String>,
    #[serde(deserialize_with = "deserialize_optional_issue")]
    pub error: Option<ServiceIssue>,
    pub incompatible: bool,
    pub damage: Option<Damage>,
    pub repair: Option<RepairAction>,
    #[serde(skip)]
    pub(crate) other_owner: bool,
}

impl ServiceStatus {
    /// Whether the service is another account's; false where nothing says
    /// whose it is.
    pub fn other_owner(&self) -> bool {
        self.other_owner
    }
}

/// What a registered service lacks of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Damage {
    Directory,
    Owner,
    Image,
    OwnerAndImage,
}

impl Damage {
    pub fn log(self) -> &'static str {
        match self {
            Self::Directory => "service folder missing",
            Self::Owner => "authorization record missing or unreadable",
            Self::Image => "registered image missing",
            Self::OwnerAndImage => "registered image and authorization record missing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManageServiceAction {
    Install,
    Update,
    Start,
    Uninstall,
    Repair,
}

impl ManageServiceAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Update => "update",
            Self::Start => "start",
            Self::Uninstall => "uninstall",
            Self::Repair => "repair",
        }
    }

    pub fn parse(action: &str) -> Option<Self> {
        match action {
            "install" => Some(Self::Install),
            "update" => Some(Self::Update),
            "start" => Some(Self::Start),
            "uninstall" => Some(Self::Uninstall),
            "repair" => Some(Self::Repair),
            _ => None,
        }
    }
}

// ---- Structured issues ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsafeReason {
    Writable,
    Owner,
    ReparsePoint,
    Permissions,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServiceIssue {
    Busy,
    UnsafePath {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<UnsafeReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<u32>,
    },
    OtherOwner,
    Incompatible,
    ForeignService,
    TaskManagerActive,
    TaskManagerConflict,
    TaskManagerFollow,
    AdminOutdated,
    DamagedOwner,
    TaskRejected,
    Canceled,
    Timeout,
    StartDenied {
        path: String,
    },
    Damaged {
        damage: Damage,
        other_owner: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<u32>,
    },
    Os {
        code: u32,
    },
    Text {
        message: String,
    },
}

impl ServiceIssue {
    pub fn diagnostic(&self) -> Cow<'static, str> {
        match self {
            Self::Busy => "service management already in progress".into(),
            Self::UnsafePath {
                code: Some(code), ..
            } => argus_core::diagnostics::code(*code).into(),
            Self::UnsafePath { .. } => argus_core::diagnostics::code(UNSAFE_PATH).into(),
            Self::OtherOwner => argus_core::diagnostics::code(0x2000_0002).into(),
            Self::Incompatible => "incompatible protocol".into(),
            Self::ForeignService => argus_core::diagnostics::code(0x2000_0004).into(),
            Self::TaskManagerActive => argus_core::diagnostics::code(0x2000_0005).into(),
            Self::TaskManagerConflict => argus_core::diagnostics::code(0x2000_0006).into(),
            Self::TaskManagerFollow => argus_core::diagnostics::code(0x2000_0007).into(),
            Self::AdminOutdated => argus_core::diagnostics::code(0x2000_0008).into(),
            Self::DamagedOwner => argus_core::diagnostics::code(0x2000_0009).into(),
            Self::TaskRejected => argus_core::diagnostics::code(0x2000_000A).into(),
            Self::Canceled => argus_core::diagnostics::code(1223).into(),
            Self::Timeout => "timeout".into(),
            Self::StartDenied { .. } => argus_core::diagnostics::code(0x2000_000C).into(),
            Self::Damaged {
                code: Some(code), ..
            } => argus_core::diagnostics::code(*code).into(),
            Self::Damaged { damage, .. } => damage.log().into(),
            Self::Os { code } => argus_core::diagnostics::code(*code).into(),
            Self::Text { message } => argus_core::diagnostics::failure(message),
        }
    }
}

const UNSAFE_PATH: u32 = 0x2000_0001;

fn deserialize_optional_issue<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<ServiceIssue>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum WireIssue {
        Text(String),
        Structured(ServiceIssue),
    }
    Ok(
        Option::<WireIssue>::deserialize(deserializer)?.map(|wire| match wire {
            WireIssue::Text(message) => ServiceIssue::Text { message },
            WireIssue::Structured(issue) => issue,
        }),
    )
}

pub fn issue_for_path(code: u32, path: Option<String>) -> ServiceIssue {
    match path {
        Some(path) => ServiceIssue::UnsafePath {
            reason: None,
            item: None,
            path: Some(path),
            code: Some(code),
        },
        None => ServiceIssue::Os { code },
    }
}

pub fn status_issue(status: &ServiceStatus) -> Option<Cow<'static, str>> {
    match status.error.as_ref()? {
        ServiceIssue::OtherOwner => None,
        issue => Some(issue.diagnostic()),
    }
}

/// No service is installed for this account.
pub fn status() -> Result<ServiceStatus, ServiceIssue> {
    Ok(ServiceStatus::default())
}

pub fn manage(_action: ManageServiceAction) -> Result<ServiceStatus, ServiceIssue> {
    Err(ServiceIssue::Text {
        message: "the privileged service is not available on macOS".into(),
    })
}

// ---- Privileged operations ------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum Operation {
    Ping,
    RestoreTaskManager,
    NetworkSnapshot,
    SensorSnapshot {},
    DiskSnapshot {},
    DiskDetails {
        index: u32,
    },
    FindHandles {
        paths: Vec<String>,
    },
    ApplyRule {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Option<Priority>,
        efficiency: Option<bool>,
    },
    Terminate {
        pid: u32,
        create_time: ProcessBirthMs,
    },
    Priority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: Priority,
    },
    Efficiency {
        pid: u32,
        create_time: ProcessBirthMs,
        on: bool,
    },
    IoPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: IoPriority,
    },
    MemoryPriority {
        pid: u32,
        create_time: ProcessBirthMs,
        priority: MemoryPriority,
    },
    Suspend {
        pid: u32,
        create_time: ProcessBirthMs,
        suspend: bool,
    },
    ControlService {
        name: String,
        action: ServiceAction,
    },
    ServiceStartType {
        name: String,
        start_type: StartType,
    },
    DeleteService {
        name: String,
    },
    ServiceStartTypeRegistry {
        name: String,
        start_type: StartType,
    },
    CloseConnection {
        local_address: String,
        local_port: u16,
        remote_address: String,
        remote_port: u16,
    },
}

impl Operation {
    pub fn validate(&self) -> Result<(), ActionError> {
        match self {
            Self::DiskDetails { index } => {
                if *index > 4095 {
                    return Err(ActionError::Refused);
                }
            }
            Self::FindHandles { .. } => {} // handle scans are not available here
            Self::ApplyRule {
                pid, create_time, ..
            }
            | Self::Terminate { pid, create_time }
            | Self::Priority {
                pid, create_time, ..
            }
            | Self::Efficiency {
                pid, create_time, ..
            }
            | Self::MemoryPriority {
                pid, create_time, ..
            }
            | Self::Suspend {
                pid, create_time, ..
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                {
                    return Err(ActionError::Refused);
                }
            }
            Self::IoPriority {
                pid,
                create_time,
                priority,
            } => {
                if *pid <= 4
                    || *pid == std::process::id()
                    || !matches!(create_time.birth(), BirthTime::Verified(_))
                    || !priority.settable()
                {
                    return Err(ActionError::Refused);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum Reply {
    Done,
    Priority(Priority),
    Error(ActionError),
}

/// How the privileged service took an operation of the host.
pub enum Routed {
    Absent,
    Outdated,
    Replied(Box<Reply>),
}

/// No service runs, so the host acts with its own rights.
pub fn route(_operation: Operation) -> Result<Routed, ServiceIssue> {
    Ok(Routed::Absent)
}

// ---- Administrator start (not a macOS concept) ----------------------------

pub mod admin {
    use std::borrow::Cow;
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Serialize};

    use super::ServiceIssue;

    pub const FALLBACK: &str = "--argus-admin-fallback";
    pub const STANDARD_ONCE: &str = "--argus-standard-once";
    pub const STARTED: &str = "--argus-admin-started";
    pub const HANDOFF: &str = "--argus-admin-handoff";

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum AdminError {
        Development,
        Busy,
        Outdated,
        StandardAccount,
        Fallback,
        RevokedRestartFailed,
        Service { issue: ServiceIssue },
        Text { message: String },
    }

    impl AdminError {
        pub fn diagnostic(&self) -> Cow<'static, str> {
            match self {
                Self::Development => {
                    "administrator authorization unavailable in development build".into()
                }
                Self::Busy => "administrator authorization already in progress".into(),
                Self::Outdated => argus_core::diagnostics::code(0x2000_0008).into(),
                Self::StandardAccount => "administrator account required".into(),
                Self::Fallback => "administrator launch fell back to standard token".into(),
                Self::RevokedRestartFailed => {
                    "administrator authorization revoked; standard restart failed".into()
                }
                Self::Service { issue } => issue.diagnostic(),
                Self::Text { .. } => "external error".into(),
            }
        }
    }

    #[derive(Debug, Clone, Default, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub struct Status {
        pub supported: bool,
        pub enabled: bool,
        pub ready: bool,
        pub elevated: bool,
        pub eligible: bool,
        pub error: Option<AdminError>,
    }

    pub struct Prepared;

    impl Prepared {
        pub fn commit(self) -> Result<(), ServiceIssue> {
            Err(ServiceIssue::Text {
                message: "the administrator start is not available on macOS".into(),
            })
        }
    }

    pub fn configure_support(_release: bool) {}

    pub fn supported() -> bool {
        false
    }

    pub fn is_copy(_path: &Path, _id: &str) -> bool {
        false
    }

    pub fn source(_id: &str) -> Option<PathBuf> {
        None
    }

    pub fn launcher(_id: &str) -> Option<PathBuf> {
        None
    }

    pub fn launcher_arguments(_id: &str) -> String {
        String::new()
    }

    pub fn enabled(_id: &str) -> bool {
        false
    }

    pub fn eligible() -> bool {
        false
    }

    pub fn can_drop_elevation() -> Result<bool, ServiceIssue> {
        Ok(false)
    }

    pub fn status(_id: &str) -> Status {
        Status::default()
    }

    pub fn follow_layout(_id: &str) {}

    pub fn launcher_mode() -> Option<i32> {
        None
    }

    pub fn manage(_id: &str, _enable: bool) -> Result<Status, AdminError> {
        Err(AdminError::Text {
            message: "the administrator start is not available on macOS".into(),
        })
    }

    pub fn run_mode(_id: &str) -> Option<i32> {
        None
    }

    pub fn window_relaunch(_id: &str, _window: usize) {}

    pub fn acknowledge(_args: &[String]) {}

    pub fn handoff_args(_args: &[String]) -> Option<Vec<String>> {
        None
    }

    pub fn trusted_handoff(_id: &str, _args: &[String]) -> bool {
        false
    }

    pub fn prepare(_id: &str, _args: &[String], _enable: bool) -> Result<Prepared, ServiceIssue> {
        Err(ServiceIssue::Text {
            message: "the administrator start is not available on macOS".into(),
        })
    }
}

// ---- Task Manager replacement (Windows only) ------------------------------

pub mod taskmgr {
    use std::borrow::Cow;

    use serde::{Deserialize, Serialize};

    use super::ServiceIssue;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum TaskmgrState {
        #[default]
        Disabled,
        Enabled,
        RecoveryNeeded,
        Conflict,
        Revoked,
    }

    impl TaskmgrState {
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::Disabled => "disabled",
                Self::Enabled => "enabled",
                Self::RecoveryNeeded => "recoveryNeeded",
                Self::Conflict => "conflict",
                Self::Revoked => "revoked",
            }
        }
    }

    impl std::fmt::Display for TaskmgrState {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.as_str())
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum ManageTaskmgrAction {
        Enable,
        Restore,
    }

    impl ManageTaskmgrAction {
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::Enable => "enable",
                Self::Restore => "restore",
            }
        }

        pub fn parse(action: &str) -> Option<Self> {
            match action {
                "enable" => Some(Self::Enable),
                "restore" => Some(Self::Restore),
                _ => None,
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum ConflictKind {
        Conflict,
        Modified,
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum ConflictDebugger {
        Empty,
        Value { value: String },
        NonText,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ConflictFound {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub debugger: Option<ConflictDebugger>,
        pub use_filter: bool,
        pub subkey_count: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub subkeys: Vec<String>,
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum TaskmgrDetail {
        #[default]
        Native,
        Revoked,
        NeedsService,
        ServiceDamaged,
        ServiceRemoved,
        Enabled,
        EnabledOlder {
            version: String,
        },
        Interrupted,
        RecordMissing,
        UnsafeRecovery,
        DevBuild,
        OtherAccount,
        Conflict {
            reason: ConflictKind,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            found: Option<ConflictFound>,
        },
        Service {
            issue: ServiceIssue,
        },
        Text {
            message: String,
        },
    }

    /// A failed registry call, from the Windows service's own vocabulary.
    pub mod registry {
        use serde::{Deserialize, Serialize};

        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub enum Call {
            Open(u32),
            Create(u32),
            QueryValue,
            Enumerate,
            QueryInfo,
            SetValue,
            DeleteValue,
            Flush,
            DeleteKey,
            ReadSecurity,
        }

        impl Call {
            pub fn name(self) -> &'static str {
                match self {
                    Self::Open(_) => "RegOpenKeyExW",
                    Self::Create(_) => "RegCreateKeyExW",
                    Self::QueryValue => "RegQueryValueExW",
                    Self::Enumerate => "RegEnumKeyExW",
                    Self::QueryInfo => "RegQueryInfoKeyW",
                    Self::SetValue => "RegSetValueExW",
                    Self::DeleteValue => "RegDeleteValueW",
                    Self::Flush => "RegFlushKey",
                    Self::DeleteKey => "RegDeleteKeyW",
                    Self::ReadSecurity => "RegGetKeySecurity",
                }
            }
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum Error {
        InvalidDirectory,
        LauncherKept,
        RestoreNeedsAdmin,
        DevBuild,
        EnableNeedsAdmin,
        OwnerMismatch,
        Conflict,
        PrepareFailed {
            error: Box<Error>,
        },
        UiStartFailed {
            error: Box<Error>,
        },
        UiNotReady,
        UiExited {
            code: u32,
        },
        UiTimeout,
        UiNoResponse,
        WrongAccount,
        NotAllowed,
        HelperNotStarted,
        HelperBusy,
        HelperExited {
            code: u32,
        },
        InvalidCaller,
        InvalidInstance,
        NoLauncher,
        RecordMissing,
        NotActive,
        NoSystemDirectory,
        CallerExited,
        CallerAccount,
        CallerSession,
        NoStandardToken,
        NoShell,
        ProgramBusy {
            error: Box<Error>,
        },
        DetachFailed {
            error: Box<Error>,
        },
        ProbeTimeout,
        SelfTestFailed {
            error: Box<Error>,
        },
        ProbeNameTaken,
        ProbeFilesFailed {
            error: Box<Error>,
        },
        ProbeUnexpectedExit,
        ProbeFallbackFailed,
        ProbeStartFailed {
            error: Box<Error>,
        },
        ProbeLeftoverFailed {
            error: Box<Error>,
        },
        ProbeCleanupFailed {
            error: Box<Error>,
        },
        ProbeRecordInvalid,
        ProbeKept {
            error: Box<Error>,
            cleanup: Box<Error>,
        },
        ValueTooLong,
        Modified,
        RecordTooLong,
        RecordCorrupt,
        RecordMismatch,
        EntryChangeFailed {
            error: Box<Error>,
        },
        RegistryCallFailed {
            api: registry::Call,
            code: u32,
        },
        RefusedWithCause {
            error: Box<Error>,
            cause: Cause,
        },
        AlreadyReplaced,
        ChangedBeforeEnable,
        RestoreIncomplete {
            error: Box<Error>,
            recovery: Box<Error>,
        },
        ChangedAfterWrite,
        CommitFailed {
            error: Box<Error>,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            recovery: Option<Box<Error>>,
        },
        ChangedBeforeRestore,
        VerifyFailed,
        Service {
            issue: ServiceIssue,
        },
        Io {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            code: Option<u32>,
            message: String,
        },
        Hresult {
            code: i32,
            message: String,
        },
        Text {
            message: String,
        },
    }

    impl Error {
        /// Fixed English classification for the diagnostic log.
        pub fn diagnostic(&self) -> Cow<'static, str> {
            match self {
                Self::InvalidDirectory => "invalid directory".into(),
                Self::LauncherKept => "launcher kept because recovery record missing".into(),
                Self::RestoreNeedsAdmin => "elevation required for restore".into(),
                Self::DevBuild => {
                    "task manager replacement unavailable in development build".into()
                }
                Self::EnableNeedsAdmin => "elevation required for enable".into(),
                Self::OwnerMismatch => "service authorization account mismatch".into(),
                Self::Conflict => "conflicting IFEO configuration".into(),
                Self::PrepareFailed { error } => {
                    format!("prepare failed: {}", error.diagnostic()).into()
                }
                Self::UiStartFailed { error } => {
                    format!("UI start failed: {}", error.diagnostic()).into()
                }
                Self::UiNotReady => "UI readiness check failed".into(),
                Self::UiExited { code } => format!("UI exited before ready (0x{code:08x})").into(),
                Self::UiTimeout => "UI readiness timed out".into(),
                Self::UiNoResponse => "UI did not acknowledge show request".into(),
                Self::WrongAccount => "unexpected account for standard UI launch".into(),
                Self::NotAllowed => "action not allowed in current state".into(),
                Self::HelperNotStarted => "maintenance helper failed to start".into(),
                Self::HelperBusy => "maintenance helper timed out".into(),
                Self::HelperExited { code } => {
                    format!("maintenance helper exited with code 0x{code:08X}").into()
                }
                Self::InvalidCaller => "invalid caller PID".into(),
                Self::InvalidInstance => "invalid caller instance timestamp".into(),
                Self::NoLauncher => "standalone launcher assets unavailable".into(),
                Self::RecordMissing => "recovery record missing".into(),
                Self::NotActive => "replacement is not active".into(),
                Self::NoSystemDirectory => "system directory unavailable".into(),
                Self::CallerExited => "caller process exited".into(),
                Self::CallerAccount => "caller account mismatch".into(),
                Self::CallerSession => "caller session mismatch".into(),
                Self::NoStandardToken => "standard desktop shell token unavailable".into(),
                Self::NoShell => "desktop shell window unavailable".into(),
                Self::ProgramBusy { error } => {
                    format!("program busy: {}", error.diagnostic()).into()
                }
                Self::DetachFailed { error } => {
                    format!("debug detach failed: {}", error.diagnostic()).into()
                }
                Self::ProbeTimeout => "probe timed out".into(),
                Self::SelfTestFailed { error } => {
                    format!("self-test failed: {}", error.diagnostic()).into()
                }
                Self::ProbeNameTaken => "probe IFEO entry already exists".into(),
                Self::ProbeFilesFailed { error } => {
                    format!("probe file preparation failed: {}", error.diagnostic()).into()
                }
                Self::ProbeUnexpectedExit => "probe normal start exited non-zero".into(),
                Self::ProbeFallbackFailed => "probe fallback start exited non-zero".into(),
                Self::ProbeStartFailed { error } => {
                    format!("probe start failed: {}", error.diagnostic()).into()
                }
                Self::ProbeLeftoverFailed { error } => {
                    format!("probe leftover cleanup failed: {}", error.diagnostic()).into()
                }
                Self::ProbeCleanupFailed { error } => {
                    format!("probe cleanup failed: {}", error.diagnostic()).into()
                }
                Self::ProbeRecordInvalid => "probe recovery record invalid".into(),
                Self::ProbeKept { error, .. } => error.diagnostic(),
                Self::ValueTooLong => "registry value too long".into(),
                Self::Modified => "IFEO configuration modified externally".into(),
                Self::RecordTooLong => "recovery record too long".into(),
                Self::RecordCorrupt => "recovery record corrupt".into(),
                Self::RecordMismatch => "recovery record does not match installation".into(),
                Self::EntryChangeFailed { error } => error.diagnostic(),
                Self::RegistryCallFailed { code, .. } => {
                    format!("({})", argus_core::diagnostics::code(*code)).into()
                }
                Self::RefusedWithCause { error, .. } => error.diagnostic(),
                Self::AlreadyReplaced => "IFEO already has another replacement".into(),
                Self::ChangedBeforeEnable => "IFEO changed before write".into(),
                Self::RestoreIncomplete { error, recovery } => {
                    format!("{}; restore: {}", error.diagnostic(), recovery.diagnostic()).into()
                }
                Self::ChangedAfterWrite => "IFEO changed after write".into(),
                Self::CommitFailed { error, recovery } => match recovery {
                    Some(recovery) => format!(
                        "{}; recovery: {}",
                        error.diagnostic(),
                        recovery.diagnostic()
                    )
                    .into(),
                    None => format!("{}; restored original", error.diagnostic()).into(),
                },
                Self::ChangedBeforeRestore => "IFEO changed before restore".into(),
                Self::VerifyFailed => "post-restore verification failed".into(),
                Self::Service { issue } => format!("({})", issue.diagnostic()).into(),
                Self::Io {
                    code: Some(code), ..
                } => format!("({})", argus_core::diagnostics::code(*code)).into(),
                Self::Io { code: None, .. } => "I/O error".into(),
                Self::Hresult { code, .. } => format!("HRESULT 0x{code:08X}").into(),
                Self::Text { .. } => "external error".into(),
            }
        }
    }

    /// Where an enable or restore stopped; fixed names for the log.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum Step {
        Check,
        Prepare,
        ProbeLeftover,
        ProbeFiles,
        ProbeStart,
        ProbeBypass,
        ProbeCleanup,
        Interface,
        Commit,
        Restore,
        Helper,
    }

    impl Step {
        fn name(self) -> &'static str {
            match self {
                Self::Check => "check",
                Self::Prepare => "file preparation",
                Self::ProbeLeftover => "earlier self-test cleanup",
                Self::ProbeFiles => "self-test files",
                Self::ProbeStart => "self-test normal start",
                Self::ProbeBypass => "self-test debug start",
                Self::ProbeCleanup => "self-test cleanup",
                Self::Interface => "interface check",
                Self::Commit => "taskmgr.exe entry",
                Self::Restore => "restore",
                Self::Helper => "maintenance helper",
            }
        }
    }

    /// What the DACL check establishes after an administrator's IFEO call fails.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum Cause {
        Blocked,
        Permissions,
    }

    impl Cause {
        fn log(self) -> &'static str {
            match self {
                Self::Blocked => {
                    "; the key DACL permits the checked access; refusal reason undetermined"
                }
                Self::Permissions => "; the key DACL does not permit the checked access",
            }
        }
    }

    /// A failed enable or restore. The maintenance helper hands it to the
    /// window; the window renders `error`.
    #[derive(Debug, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct Failure {
        pub step: Step,
        pub error: Error,
        cause: Option<Cause>,
        registry: Option<registry::Call>,
        kept: Option<Box<Error>>,
        kept_registry: Option<registry::Call>,
        kept_cause: Option<Cause>,
        exit_code: Option<u32>,
    }

    impl Failure {
        pub fn log(&self) -> String {
            let mut line = format!("at {}: {}", self.step.name(), self.error.diagnostic());
            if let Some(cause) = self.cause {
                line += cause.log();
            }
            if let Some(code) = self.exit_code {
                line += &format!("; helper_exit=0x{code:08X}");
            }
            if let Some(kept) = &self.kept {
                line += &format!("; self-test artifacts kept ({})", kept.diagnostic());
                if let Some(cause) = self.kept_cause {
                    line += cause.log();
                }
                line += ")";
            }
            let _ = self.registry;
            let _ = self.kept_registry;
            line
        }
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    pub struct Status {
        pub state: TaskmgrState,
        pub can_enable: bool,
        pub can_restore: bool,
        pub recovery_path: String,
        #[serde(deserialize_with = "deserialize_taskmgr_detail")]
        pub detail: TaskmgrDetail,
        #[serde(skip)]
        found: Option<String>,
        #[serde(skip)]
        leftovers: bool,
        #[serde(skip)]
        older: Option<String>,
    }

    impl Status {
        /// For the diagnostic log: never the detail, which can hold paths.
        pub fn summary(&self) -> String {
            let mut text = self.state.to_string();
            if let Some(found) = &self.found {
                text += &format!(" ({found})");
            }
            if let Some(version) = &self.older {
                text += &format!("; the interface copy is version {version}");
            }
            if self.leftovers {
                text += "; self-test leftovers present";
            }
            text
        }
    }

    fn deserialize_taskmgr_detail<'de, D>(
        deserializer: D,
    ) -> std::result::Result<TaskmgrDetail, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum WireDetail {
            Text(String),
            Structured(TaskmgrDetail),
        }
        Ok(match WireDetail::deserialize(deserializer)? {
            WireDetail::Text(message) => TaskmgrDetail::Text { message },
            WireDetail::Structured(detail) => detail,
        })
    }

    /// The native Task Manager is the one this platform has.
    pub fn status() -> Result<Status, Error> {
        Ok(Status::default())
    }

    pub fn manage(_action: ManageTaskmgrAction) -> Result<Status, Box<Failure>> {
        Err(Box::new(Failure {
            step: Step::Check,
            error: Error::Text {
                message: "the Task Manager replacement is not available on macOS".into(),
            },
            cause: None,
            registry: None,
            kept: None,
            kept_registry: None,
            kept_cause: None,
            exit_code: None,
        }))
    }

    pub fn open_native() -> Result<(), Error> {
        Err(Error::Text {
            message: "the native Task Manager is not a program on macOS".into(),
        })
    }

    pub fn run_mode(_assets: Option<super::Assets>) -> Option<i32> {
        None
    }

    pub fn is_interface_copy(_path: &std::path::Path) -> bool {
        false
    }

    pub fn is_interface_name(_name: &str) -> bool {
        false
    }

    pub mod ready {
        pub struct Completion;

        impl Completion {
            pub fn should_show(&self) -> bool {
                false
            }

            pub fn acknowledge(self) {}
        }

        pub fn queue(_args: &[String]) -> bool {
            false
        }

        pub fn complete() -> Vec<Completion> {
            Vec::new()
        }

        pub fn handover_failed() {}
    }
}

pub type Assets = (&'static [u8], &'static [u8]);

// ---- Client stubs the sampler and host mention ----------------------------

pub struct RuleRunner;

impl RuleRunner {
    pub fn spawn(_elevated: bool) -> Self {
        Self
    }

    pub fn inactive() -> Self {
        Self
    }

    pub fn set_rules(&self, _rules: Vec<argus_core::rules::ProcessRule>) {}

    pub fn stats(&self) -> std::collections::HashMap<String, argus_core::rules::RuleStats> {
        std::collections::HashMap::new()
    }

    pub fn observe(&self, _processes: &[argus_core::process::ProcessRow]) {}
}

pub mod driver {
    use std::borrow::Cow;

    use serde::{Deserialize, Serialize};

    pub const SUPPORTED: bool = false;
    pub const MANAGE_ARG: &str = "--argus-sensor-driver";

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum ForeignDriverReason {
        ServiceType,
        DriverPath,
        ThirdPartyLocation,
        VersionIdentity,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum DriverError {
        Unsupported,
        ServiceRequired,
        Download,
        PackageInvalid,
        SignatureInvalid,
        ForeignDriver {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            reason: Option<ForeignDriverReason>,
        },
        NotReady,
        UnsafeDriverPath,
        WritableDriverStore,
        UnsafeSetupPath,
        LegacyLayout,
        DeviceDisabled,
        Cancelled,
        StartTimeout,
        DriverInUse {
            code: u32,
        },
        Reboot {
            code: Option<u32>,
        },
        Service {
            issue: super::ServiceIssue,
        },
        Text {
            message: String,
        },
    }

    impl DriverError {
        pub fn diagnostic(&self) -> Cow<'static, str> {
            match self {
                Self::Unsupported => "kernel sensor driver unsupported on this platform".into(),
                Self::ServiceRequired => {
                    "privileged service required for kernel sensor driver".into()
                }
                Self::Text { .. } => "external error".into(),
                _ => "kernel sensor driver unavailable".into(),
            }
        }
    }

    pub fn ensure_ready() -> Result<(), DriverError> {
        Err(DriverError::Unsupported)
    }

    pub fn diagnostic_status() -> String {
        "unsupported".into()
    }

    pub fn run_helper() -> i32 {
        1
    }
}

/// The Windows service's client pipes have no macOS counterpart.
pub mod user_pipe {
    pub fn ensure_installed() -> bool {
        false
    }
}

pub const MAX_SENSOR_POLL: u32 = 0;

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::filelock::LockReport;
    use argus_core::hardware::disk_details::{DiskQuery, DiskQueryState};

    #[test]
    fn disk_details_report_that_no_service_can_answer() {
        let details = disk_details(3);
        assert_eq!(details.index, 3);
        assert!(details.identity.is_none() && details.nvme_health.is_none());
        assert!(
            details
                .queries
                .iter()
                .any(|status| status.query == DiskQuery::Open
                    && status.state == DiskQueryState::ServiceUnavailable)
        );
    }

    #[test]
    fn a_locker_search_fails_instead_of_reporting_no_lockers() {
        let handles = find_handle_lockers(vec!["/tmp/a".into()]);
        assert!(!handles.summary.available);
        assert!(matches!(
            LockReport::combine(Err(ActionError::UnsupportedPlatform), handles),
            Err(ActionError::UnsupportedPlatform)
        ));
    }
}
