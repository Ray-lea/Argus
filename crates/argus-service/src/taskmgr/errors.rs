use std::borrow::Cow;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::registry;
use super::status::Cause;
use crate::util::ServiceIssue;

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

impl fmt::Display for TaskmgrState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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

pub(super) fn deserialize_taskmgr_detail<'de, D>(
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TaskmgrError {
    InvalidDirectory,
    LauncherKept,
    RestoreNeedsAdmin,
    DevBuild,
    EnableNeedsAdmin,
    OwnerMismatch,
    Conflict,
    PrepareFailed {
        error: Box<TaskmgrError>,
    },
    UiStartFailed {
        error: Box<TaskmgrError>,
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
        error: Box<TaskmgrError>,
    },
    DetachFailed {
        error: Box<TaskmgrError>,
    },
    ProbeTimeout,
    SelfTestFailed {
        error: Box<TaskmgrError>,
    },
    ProbeNameTaken,
    ProbeFilesFailed {
        error: Box<TaskmgrError>,
    },
    ProbeUnexpectedExit,
    ProbeFallbackFailed,
    ProbeStartFailed {
        error: Box<TaskmgrError>,
    },
    ProbeLeftoverFailed {
        error: Box<TaskmgrError>,
    },
    ProbeCleanupFailed {
        error: Box<TaskmgrError>,
    },
    ProbeRecordInvalid,
    ProbeKept {
        error: Box<TaskmgrError>,
        cleanup: Box<TaskmgrError>,
    },
    ValueTooLong,
    Modified,
    RecordTooLong,
    RecordCorrupt,
    RecordMismatch,
    EntryChangeFailed {
        error: Box<TaskmgrError>,
    },
    RegistryCallFailed {
        api: registry::Call,
        code: u32,
    },
    RefusedWithCause {
        error: Box<TaskmgrError>,
        cause: Cause,
    },
    AlreadyReplaced,
    ChangedBeforeEnable,
    RestoreIncomplete {
        error: Box<TaskmgrError>,
        recovery: Box<TaskmgrError>,
    },
    ChangedAfterWrite,
    CommitFailed {
        error: Box<TaskmgrError>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovery: Option<Box<TaskmgrError>>,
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

impl TaskmgrError {
    pub(super) fn service_code(code: u32, install_dir: Option<&Path>) -> Self {
        Self::Service {
            issue: crate::util::issue(code, install_dir),
        }
    }

    pub(super) fn io(error: std::io::Error) -> Self {
        Self::Io {
            code: error.raw_os_error().map(|code| code as u32),
            message: error.to_string(),
        }
    }

    pub(super) fn os_code(&self) -> Option<u32> {
        match self {
            Self::Service {
                issue: ServiceIssue::Os { code },
            } => Some(*code),
            Self::Io { code, .. } => *code,
            _ => None,
        }
    }

    pub(super) fn win(error: windows::core::Error) -> Self {
        let code = error.code().0 as u32;
        if code & 0xFFFF_0000 == 0x8007_0000 {
            Self::Service {
                issue: ServiceIssue::Os {
                    code: code & 0xFFFF,
                },
            }
        } else {
            Self::Hresult {
                code: error.code().0,
                message: error.to_string(),
            }
        }
    }

    /// Fixed English classification for `taskmgr.log` and `Failure::log`.
    /// Never includes user paths, registry values, or arbitrary text.
    pub fn diagnostic(&self) -> Cow<'static, str> {
        match self {
            Self::InvalidDirectory => "invalid directory".into(),
            Self::LauncherKept => "launcher kept because recovery record missing".into(),
            Self::RestoreNeedsAdmin => "elevation required for restore".into(),
            Self::DevBuild => "task manager replacement unavailable in development build".into(),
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
            Self::ProgramBusy { error } => format!("program busy: {}", error.diagnostic()).into(),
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

impl From<std::io::Error> for TaskmgrError {
    fn from(error: std::io::Error) -> Self {
        Self::io(error)
    }
}

impl From<windows::core::Error> for TaskmgrError {
    fn from(error: windows::core::Error) -> Self {
        Self::win(error)
    }
}

impl From<registry::Error> for TaskmgrError {
    fn from(error: registry::Error) -> Self {
        match error {
            registry::Error::Os(os) => Self::RegistryCallFailed {
                api: os.call,
                code: os.code,
            },
            registry::Error::ValueTooLong => Self::ValueTooLong,
            registry::Error::Modified => Self::Modified,
        }
    }
}
