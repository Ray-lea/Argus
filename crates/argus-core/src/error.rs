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
    /// Windows failed the call: its HRESULT. No text crosses with it; the
    /// side that shows it asks the system for the message.
    Os { code: u32 },
    /// `SHFileOperationW` failed with a code of its own (`DE_*`), which is no
    /// Win32 error and has no system message.
    Shell { code: u32 },
    /// The window took no part of the operation and gave no error code; also
    /// when Windows kept another application in front instead of the window.
    WindowRejected,
    /// The desktop's own shell process is restarted, never ended as a process.
    DesktopShell,
    /// The privileged service answered with a reply of another kind.
    UnexpectedReply,
    /// Failed where it ran, for a cause that side has logged and no other
    /// variant describes.
    Failed,
}

/// `HRESULT_FROM_WIN32`: a Win32 error code as the HRESULT `Os` carries.
#[cfg(windows)]
const fn hresult(win32: u32) -> u32 {
    if win32 & 0x8000_0000 != 0 {
        win32
    } else {
        (win32 & 0xFFFF) | 0x8007_0000
    }
}

#[cfg(windows)]
impl From<windows::core::Error> for ActionError {
    fn from(e: windows::core::Error) -> Self {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            ActionError::AccessDenied
        } else if e.code() == ERROR_INVALID_PARAMETER.to_hresult() {
            ActionError::NotFound
        } else {
            ActionError::Os {
                code: e.code().0 as u32,
            }
        }
    }
}

#[cfg(windows)]
impl ActionError {
    /// A failed call by its Win32 error code. A call that failed without
    /// setting one has only `Failed` to say.
    pub fn win32(code: u32) -> Self {
        match code {
            0 => Self::Failed,
            code => Self::Os {
                code: hresult(code),
            },
        }
    }

    /// An I/O failure by the code Windows gave for it.
    pub fn io(error: &std::io::Error) -> Self {
        match error.raw_os_error() {
            Some(code) if code > 0 => Self::win32(code as u32),
            _ => Self::Failed,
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
            // A Win32 error by its own number, which is what the log names.
            Self::Os { code } if code >> 16 == 0x8007 => {
                crate::diagnostics::code(code & 0xFFFF).into()
            }
            Self::Os { code } => crate::diagnostics::code(*code).into(),
            Self::Shell { code } => format!("SHFileOperation {code:#x}").into(),
            Self::WindowRejected => "window operation rejected".into(),
            Self::DesktopShell => "desktop shell is not ended as a process".into(),
            Self::UnexpectedReply => "unexpected privileged service reply".into(),
            Self::Failed => "failed where it ran".into(),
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

#[cfg(all(test, windows))]
mod tests {
    use super::ActionError;

    #[test]
    fn a_win32_code_crosses_as_its_hresult_and_none_as_a_plain_failure() {
        assert_eq!(
            ActionError::win32(32),
            ActionError::Os { code: 0x8007_0020 }
        );
        // An HRESULT handed in stays as it is.
        assert_eq!(
            ActionError::win32(0x8000_4005),
            ActionError::Os { code: 0x8000_4005 }
        );
        assert_eq!(ActionError::win32(0), ActionError::Failed);
        assert_eq!(
            ActionError::io(&std::io::Error::from_raw_os_error(32)),
            ActionError::Os { code: 0x8007_0020 }
        );
        assert_eq!(
            ActionError::io(&std::io::Error::other("no code")),
            ActionError::Failed
        );
    }

    #[test]
    fn the_log_names_a_win32_error_by_its_own_number() {
        let text = ActionError::Os { code: 0x8007_0005 }.diagnostic();
        assert!(
            text.contains("access denied") && text.contains("code=5"),
            "{text}"
        );
        let text = ActionError::Os { code: 0x8000_4005 }.diagnostic();
        assert!(text.contains("0x80004005"), "{text}");
        assert_eq!(
            ActionError::Shell { code: 0x7C }.diagnostic(),
            "SHFileOperation 0x7c"
        );
    }
}
