//! What an operation on a process, a service, a startup entry, a connection
//! or a handle scan fails with. In a module of its own: the operations and
//! the handle scan both name these types, and each names something of the
//! other. They are reached as `actions::ActionError` and
//! `handles::HandleScanIssue`.

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum ActionError {
    /// Needs administrator rights (or the target is protected).
    AccessDenied,
    /// The process has already exited (or its PID was reused).
    NotFound,
    /// Terminating it would crash the system; requires explicit confirmation.
    Critical,
    /// The safety check failed; this never permits termination, including force.
    CriticalityUnknown,
    /// Refused: the System process, Idle, or Argus itself.
    Refused,
    /// Resuming could not be confirmed: every thread is still suspended
    /// (another tool suspended the process more than once, so it needs
    /// another resume), or the thread states could not be read.
    StillSuspended,
    /// Operation is not supported on this platform.
    UnsupportedPlatform,
    /// Closing a TCP connection only supports IPv4.
    Ipv4Only,
    /// No AeDebug debugger is registered.
    DebuggerUnregistered,
    /// The service did not reach the stopped state within 20 seconds.
    ServiceStopTimeout,
    /// The packaged startup task is managed by the application.
    StartupManaged,
    /// The packaged startup task state cannot be confirmed.
    StartupUnavailable,
    /// The packaged startup task state changed before verification completed.
    StartupChanged,
    /// Handle scan / target path validation failure.
    HandleScan(HandleScanIssue),
    Os(String),
}

#[cfg(windows)]
impl From<windows::core::Error> for ActionError {
    fn from(e: windows::core::Error) -> Self {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            ActionError::AccessDenied
        } else if e.code() == ERROR_INVALID_PARAMETER.to_hresult() {
            ActionError::NotFound
        } else {
            ActionError::Os(e.to_string())
        }
    }
}

impl ActionError {
    pub fn diagnostic(&self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::AccessDenied => "access denied".into(),
            Self::NotFound => "target exited or identity changed".into(),
            Self::Critical => "critical process requires confirmation".into(),
            Self::CriticalityUnknown => "process criticality could not be checked".into(),
            Self::Refused => "operation refused by policy".into(),
            Self::StillSuspended => "threads remain suspended or unreadable after resume".into(),
            Self::UnsupportedPlatform => "unsupported platform".into(),
            Self::Ipv4Only => "IPv4 TCP connections only".into(),
            Self::DebuggerUnregistered => "no debugger registered".into(),
            Self::ServiceStopTimeout => "service did not stop within 20s".into(),
            Self::StartupManaged => "startup task managed by app".into(),
            Self::StartupUnavailable => "startup task state unavailable".into(),
            Self::StartupChanged => "startup task state changed".into(),
            Self::HandleScan(issue) => issue.diagnostic(),
            Self::Os(message) => crate::diagnostics::failure(message),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandleScanIssue {
    TooManyPaths,
    LocalPathsOnly,
    ReparsePoint,
    NtStatus(u32),
    LocalDisksOnly,
    UnresolvedName,
    UnknownTable,
    UnknownFileType,
}

impl HandleScanIssue {
    pub fn diagnostic(&self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::TooManyPaths => "too many handle paths".into(),
            Self::LocalPathsOnly => "local disk paths only".into(),
            Self::ReparsePoint => "reparse point target refused".into(),
            Self::NtStatus(status) => format!("NTSTATUS 0x{status:08X}").into(),
            Self::LocalDisksOnly => "local fixed disks only".into(),
            Self::UnresolvedName => "target object name unresolved".into(),
            Self::UnknownTable => "unrecognized system handle table".into(),
            Self::UnknownFileType => "unrecognized file object type".into(),
        }
    }
}
