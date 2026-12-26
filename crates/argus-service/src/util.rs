use std::borrow::Cow;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{CloseHandle, HANDLE};

pub type Result<T> = std::result::Result<T, u32>;
pub const UNSAFE_PATH: u32 = 0x2000_0001;
pub const OTHER_OWNER: u32 = 0x2000_0002;
pub const INCOMPATIBLE: u32 = 0x2000_0003;
pub const FOREIGN_SERVICE: u32 = 0x2000_0004;
/// The task manager replacement held up a service update or removal: Argus's
/// own value is not restored yet.
pub const TASK_MANAGER_ACTIVE: u32 = 0x2000_0005;
/// The same, because another program's configuration holds taskmgr.exe's
/// entry and Argus does not overwrite it.
pub const TASK_MANAGER_CONFLICT: u32 = 0x2000_0006;
/// An enabled replacement could not be brought to the new build, so the
/// service update stopped before changing the service.
pub const TASK_MANAGER_FOLLOW: u32 = 0x2000_0007;
pub const ADMIN_OUTDATED: u32 = 0x2000_0008;
/// The service is registered, but its authorization record is gone or
/// unreadable: nothing says whose it is, so an update cannot bring it back.
pub const DAMAGED: u32 = 0x2000_0009;
/// Task Scheduler refused to register the administrator startup task; the
/// log keeps the code it returned.
pub const TASK_REJECTED: u32 = 0x2000_000A;
/// The SCM still holds a service of this name, but its registration is gone
/// from the registry: another program deleted its key. Windows drops it when
/// it next starts; until then its configuration cannot be read nor the
/// service started (both fail with 2), and no service of the name created.
pub const ORPHANED: u32 = 0x2000_000B;
/// Windows kept refusing to start the service's program (ERROR_ACCESS_DENIED
/// from StartServiceW, with every access to the service in hand) for as long
/// as a start waits: security software blocking it, as a report with
/// Kaspersky showed from the first installation on.
pub const START_DENIED: u32 = 0x2000_000C;
const UNSAFE_PATH_BASE: u32 = 0x2000_0020;

/// Where Argus 0.5 and earlier kept administrator startup, beside the
/// service's folder in Program Files (`layout`). Here because the issue for
/// an unsafe path names it, and the folders' module is built on this one.
pub(crate) const LEGACY_RUNTIME: &str = "Argus Runtime";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsafeTarget {
    ProgramFiles,
    ProtectedDir,
    ProtectedItem,
    LegacyRuntimeDir,
    LegacyRuntimeItem,
}

impl UnsafeTarget {
    pub(crate) const ALL: [Self; 5] = [
        Self::ProgramFiles,
        Self::ProtectedDir,
        Self::ProtectedItem,
        Self::LegacyRuntimeDir,
        Self::LegacyRuntimeItem,
    ];

    fn index(self) -> u32 {
        match self {
            Self::ProgramFiles => 0,
            Self::ProtectedDir => 1,
            Self::ProtectedItem => 2,
            Self::LegacyRuntimeDir => 3,
            Self::LegacyRuntimeItem => 4,
        }
    }

    fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    fn path(self, install_dir: &Path) -> Result<PathBuf> {
        match self {
            Self::ProgramFiles => install_dir.parent().ok_or(87).map(Path::to_path_buf),
            Self::ProtectedDir | Self::ProtectedItem => Ok(install_dir.to_path_buf()),
            Self::LegacyRuntimeDir | Self::LegacyRuntimeItem => install_dir
                .parent()
                .ok_or(87)
                .map(|parent| parent.join(LEGACY_RUNTIME)),
        }
    }

    fn is_item(self) -> bool {
        matches!(self, Self::ProtectedItem | Self::LegacyRuntimeItem)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnsafeReason {
    Writable,
    Owner,
    ReparsePoint,
    Permissions,
}

impl UnsafeReason {
    pub(crate) const ALL: [Self; 4] = [
        Self::Writable,
        Self::Owner,
        Self::ReparsePoint,
        Self::Permissions,
    ];

    pub(crate) fn index(self) -> u32 {
        match self {
            Self::Writable => 0,
            Self::Owner => 1,
            Self::ReparsePoint => 2,
            Self::Permissions => 3,
        }
    }

    pub(crate) fn from_index(index: u32) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
}

pub(crate) fn unsafe_path_code(target: UnsafeTarget, reason: UnsafeReason) -> u32 {
    UNSAFE_PATH_BASE + target.index() * 4 + reason.index()
}

pub(crate) fn decode_unsafe_path(code: u32) -> Option<(UnsafeTarget, UnsafeReason)> {
    let offset = code.checked_sub(UNSAFE_PATH_BASE)?;
    Some((
        UnsafeTarget::from_index(offset / 4)?,
        UnsafeReason::from_index(offset % 4)?,
    ))
}

pub fn is_unsafe_path(code: u32) -> bool {
    code == UNSAFE_PATH || decode_unsafe_path(code).is_some()
}

/// What a registered service lacks of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Damage {
    /// The service folder.
    Directory,
    /// The authorization record: absent, or not an account's SID.
    Owner,
    /// The executable the registration names.
    Image,
    OwnerAndImage,
}

impl Damage {
    /// For the diagnostic log, in fixed words.
    pub fn log(self) -> &'static str {
        match self {
            Self::Directory => "service folder missing",
            Self::Owner => "authorization record missing or unreadable",
            Self::Image => "registered image missing",
            Self::OwnerAndImage => "registered image and authorization record missing",
        }
    }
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
            Self::OtherOwner => argus_core::diagnostics::code(OTHER_OWNER).into(),
            Self::Incompatible => "incompatible protocol".into(),
            Self::ForeignService => argus_core::diagnostics::code(FOREIGN_SERVICE).into(),
            Self::TaskManagerActive => argus_core::diagnostics::code(TASK_MANAGER_ACTIVE).into(),
            Self::TaskManagerConflict => {
                argus_core::diagnostics::code(TASK_MANAGER_CONFLICT).into()
            }
            Self::TaskManagerFollow => argus_core::diagnostics::code(TASK_MANAGER_FOLLOW).into(),
            Self::AdminOutdated => argus_core::diagnostics::code(ADMIN_OUTDATED).into(),
            Self::DamagedOwner => argus_core::diagnostics::code(DAMAGED).into(),
            Self::TaskRejected => argus_core::diagnostics::code(TASK_REJECTED).into(),
            Self::Canceled => argus_core::diagnostics::code(1223).into(),
            Self::Timeout => "timeout".into(),
            Self::StartDenied { .. } => argus_core::diagnostics::code(START_DENIED).into(),
            Self::Damaged {
                code: Some(code), ..
            } => argus_core::diagnostics::code(*code).into(),
            Self::Damaged { damage, .. } => damage.log().into(),
            Self::Os { code } => argus_core::diagnostics::code(*code).into(),
            Self::Text { message } => argus_core::diagnostics::failure(message),
        }
    }
}

pub(crate) fn error_path(code: u32, install_dir: Option<&Path>) -> Option<String> {
    let dir = install_dir?;
    if let Some((target, _)) = decode_unsafe_path(code) {
        return target.path(dir).ok().map(|path| path.display().to_string());
    }
    (code == START_DENIED).then(|| dir.display().to_string())
}

pub fn issue_for_path(code: u32, path: Option<String>) -> ServiceIssue {
    if let Some((target, reason)) = decode_unsafe_path(code) {
        return ServiceIssue::UnsafePath {
            reason: Some(reason),
            item: Some(target.is_item()),
            path,
            code: Some(code),
        };
    }
    match code {
        START_DENIED => match path {
            Some(path) => ServiceIssue::StartDenied { path },
            None => ServiceIssue::Os { code: 5 },
        },
        UNSAFE_PATH => ServiceIssue::UnsafePath {
            reason: None,
            item: None,
            path,
            code: Some(UNSAFE_PATH),
        },
        OTHER_OWNER => ServiceIssue::OtherOwner,
        INCOMPATIBLE => ServiceIssue::Incompatible,
        FOREIGN_SERVICE => ServiceIssue::ForeignService,
        TASK_MANAGER_ACTIVE => ServiceIssue::TaskManagerActive,
        TASK_MANAGER_CONFLICT => ServiceIssue::TaskManagerConflict,
        TASK_MANAGER_FOLLOW => ServiceIssue::TaskManagerFollow,
        ADMIN_OUTDATED => ServiceIssue::AdminOutdated,
        DAMAGED => ServiceIssue::DamagedOwner,
        TASK_REJECTED => ServiceIssue::TaskRejected,
        ORPHANED => ServiceIssue::Os { code: 1060 },
        1223 => ServiceIssue::Canceled,
        1460 => ServiceIssue::Timeout,
        code => ServiceIssue::Os { code },
    }
}

pub(crate) fn issue(code: u32, install_dir: Option<&Path>) -> ServiceIssue {
    let path = error_path(code, install_dir);
    issue_for_path(code, path)
}

pub fn win(e: windows::core::Error) -> u32 {
    let code = e.code().0 as u32;
    if code >> 16 == 0x8007 {
        code & 0xffff
    } else {
        code
    }
}

#[track_caller]
pub fn stage<T>(name: &'static str, result: Result<T>) -> Result<T> {
    if let Err(code) = &result {
        argus_core::diagnostics::warn(name, argus_core::diagnostics::code(*code));
    }
    result
}

#[track_caller]
pub fn file_stage<T>(name: &'static str, path: &std::path::Path, result: Result<T>) -> Result<T> {
    if let Err(code) = &result {
        argus_core::diagnostics::warn(
            name,
            format!(
                "{}; path={}",
                argus_core::diagnostics::code(*code),
                log_path(path)
            ),
        );
    }
    result
}

/// `diagnostics::path` with every account SID folder replaced by `<SID>`:
/// administrator runtime directories are named after the account's SID, and
/// the log is attached to public bug reports.
pub fn log_path(path: &std::path::Path) -> String {
    use std::path::{Component, PathBuf};
    let sid = |name: &std::ffi::OsStr| {
        name.to_str().is_some_and(|name| {
            name.get(..4)
                .is_some_and(|p| p.eq_ignore_ascii_case("S-1-"))
                && name[4..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
        })
    };
    let redacted: PathBuf = path
        .components()
        .map(|part| match part {
            Component::Normal(name) if sid(name) => std::ffi::OsStr::new("<SID>"),
            part => part.as_os_str(),
        })
        .collect();
    argus_core::diagnostics::path(&redacted)
}

pub fn io(e: std::io::Error) -> u32 {
    e.raw_os_error().unwrap_or(31) as u32
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// A GUID as `CoCreateGuid` names files and folders here, without braces.
pub fn valid_guid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn non_win32_hresult_is_not_misreported_as_access_denied() {
        for (hresult, expected) in [
            (0x80070005u32, 5),
            (0x80070715, 1813),
            (0x80004005, 0x80004005),
            (0xc0000022, 0xc0000022),
        ] {
            assert_eq!(
                win(windows::core::Error::from_hresult(windows::core::HRESULT(
                    hresult as i32
                ))),
                expected
            );
        }
    }

    #[test]
    fn a_refused_start_names_the_folder_to_trust() {
        let dir = crate::layout::root().unwrap();
        let folder = dir.display().to_string();
        assert_eq!(
            issue(START_DENIED, Some(&dir)),
            ServiceIssue::StartDenied { path: folder }
        );
        assert_ne!(issue(START_DENIED, Some(&dir)), issue(5, Some(&dir)));
    }

    #[test]
    fn unsafe_path_codes_round_trip_and_name_their_directory_and_cause() {
        let dir = crate::layout::root().unwrap();
        assert!(is_unsafe_path(UNSAFE_PATH));
        assert!(!is_unsafe_path(5));
        assert_eq!(decode_unsafe_path(UNSAFE_PATH), None);
        for target in UnsafeTarget::ALL {
            let expected_path = target.path(&dir).unwrap().display().to_string();
            let mut seen = std::collections::HashSet::new();
            for reason in UnsafeReason::ALL {
                let code = unsafe_path_code(target, reason);
                assert!(is_unsafe_path(code));
                assert_eq!(decode_unsafe_path(code), Some((target, reason)));
                assert!(
                    argus_core::diagnostics::code(code).starts_with("unsafe "),
                    "missing diagnostic label for 0x{code:08x}"
                );
                let parsed = issue(code, Some(&dir));
                match &parsed {
                    ServiceIssue::UnsafePath {
                        reason: Some(r),
                        item: Some(item),
                        path: Some(path),
                        code: Some(c),
                    } => {
                        assert_eq!(*r, reason);
                        assert_eq!(*item, target.is_item());
                        assert_eq!(path, &expected_path);
                        assert_eq!(*c, code);
                        assert!(seen.insert((*item, *r)));
                    }
                    other => panic!("unexpected unsafe path issue: {other:?}"),
                }
            }
        }
        for reason in UnsafeReason::ALL {
            assert_ne!(
                issue(
                    unsafe_path_code(UnsafeTarget::ProtectedDir, reason),
                    Some(&dir)
                ),
                issue(
                    unsafe_path_code(UnsafeTarget::ProtectedItem, reason),
                    Some(&dir)
                )
            );
        }
    }
}
