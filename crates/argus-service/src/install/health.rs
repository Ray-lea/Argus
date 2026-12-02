use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Services::*;
use windows::Win32::UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use super::scm::{Machine, binary, marked_for_deletion, open, orphaned, query, registration, scm};
use super::tx::{new_protected_file, remove_file};
use crate::security;
use crate::util::{Handle, ORPHANED, Result, ServiceIssue, io, issue, win};

pub(super) const OWNER_FILE: &str = "owner.sid";

/// Authorization record operations required by service installation and updates.
pub(super) trait OwnerStore {
    fn record(&mut self) -> Record;
    /// Writes the authorization record for `sid`, in place of any other.
    fn authorize(&mut self, sid: &str) -> Result<()>;
    fn forget(&mut self) -> Result<()>;
}

impl OwnerStore for Machine<'_> {
    fn record(&mut self) -> Record {
        record(self.dir, &|path| security::protect_present(path, self.dir))
    }

    fn authorize(&mut self, sid: &str) -> Result<()> {
        use std::io::Write;
        let path = self.dir.join(OWNER_FILE);
        remove_file(&path)?;
        let mut file = new_protected_file(&path)?;
        file.write_all(sid.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(io)
    }

    fn forget(&mut self) -> Result<()> {
        remove_file(&self.dir.join(OWNER_FILE))
    }
}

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

impl fmt::Display for ServiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RepairAction {
    Update,
    Repair,
}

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceStatus {
    pub state: ServiceState,
    pub authorized: bool,
    pub version: Option<String>,
    #[serde(deserialize_with = "deserialize_optional_issue")]
    pub error: Option<ServiceIssue>,
    /// The running service speaks another protocol (`error` says so too):
    /// updating it is what reconnects, unlike a failure that may pass.
    pub incompatible: bool,
    /// What a `broken` installation lacks.
    pub damage: Option<Damage>,
    /// The action that brings a `broken` installation back, where this
    /// account may run one: `update` when the authorization record still
    /// names it, `repair` when the record has to be written anew, which is
    /// confirmed as an installation is. None when the record names another
    /// account: only removing is left.
    pub repair: Option<RepairAction>,
    /// The authorization record was read and names another account.
    #[serde(skip)]
    pub(crate) other_owner: bool,
}

impl ServiceStatus {
    pub(crate) fn new(state: ServiceState) -> Self {
        Self {
            state,
            authorized: false,
            version: None,
            error: None,
            incompatible: false,
            damage: None,
            repair: None,
            other_owner: false,
        }
    }

    fn failed(state: ServiceState, code: u32, install_dir: Option<&Path>) -> Self {
        Self {
            error: Some(issue(code, install_dir)),
            ..Self::new(state)
        }
    }

    /// Whether the service is another account's. False where nothing says
    /// whose it is (a missing folder or record), which `damage` reports.
    pub fn other_owner(&self) -> bool {
        self.other_owner
    }
}

/// What a registered service lacks of its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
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

pub(crate) fn directory() -> Result<PathBuf> {
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) }
        .map_err(win)?;
    let base = unsafe { raw.to_string() }.map_err(|_| 87u32);
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Ok(PathBuf::from(base?).join(if cfg!(debug_assertions) {
        "Argus Privileged Dev"
    } else {
        "Argus Privileged"
    }))
}

pub(crate) fn owner(dir: &Path) -> Result<String> {
    let path = dir.join(OWNER_FILE);
    let _guard = security::protect_directory(&path, dir)?;
    read_owner(&path)
}

fn read_owner(path: &Path) -> Result<String> {
    if fs::metadata(path).map_err(io)?.len() > 184 {
        return Err(87);
    }
    let sid = fs::read_to_string(path).map_err(io)?;
    security::validate_sid(&sid)?;
    Ok(sid)
}

/// Opens a path of the installation for a check, as
/// `security::protect_present` does. The tests examine folders of their own,
/// which that refuses.
pub(super) type Pin<'a> = &'a dyn Fn(&Path) -> Result<Handle>;

/// The authorization record, `owner.sid`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Record {
    /// The account it authorizes.
    Account(String),
    /// Absent, or not an account's SID; the code says which. A crash or a
    /// removal that was cut short leaves this behind.
    Unusable(u32),
    /// Its own owner, permissions or link are not safe: it is not read, and
    /// nothing here replaces it.
    Unsafe(u32),
}

pub(super) fn record(dir: &Path, pin: Pin) -> Record {
    let path = dir.join(OWNER_FILE);
    let _guard = match pin(&path) {
        Ok(guard) => guard,
        Err(code @ (2 | 3)) => return Record::Unusable(code),
        Err(code) => return Record::Unsafe(code),
    };
    match read_owner(&path) {
        Ok(sid) => Record::Account(sid),
        Err(code) => Record::Unusable(code),
    }
}

/// The code with which the registered image is not there, if it is not.
pub(super) fn image_missing(image: &Path) -> Option<u32> {
    match fs::symlink_metadata(image).map_err(io) {
        Err(code @ (2 | 3)) => Some(code),
        _ => None,
    }
}

/// What a registered service has of its files.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Health {
    /// All of them; the account the record authorizes.
    Whole(String),
    /// The folder or the record cannot be trusted (owner, permissions, link)
    /// or examined: nothing in it is read. Removing stays possible.
    Unsafe(u32),
    Damaged(Finding),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Finding {
    pub(super) damage: Damage,
    /// The code of the check that found it.
    pub(super) code: u32,
    /// The account the record authorizes, where the record is intact.
    pub(super) owner: Option<String>,
}

/// Examines the folder, the record and the registered image. The handles pin
/// the folder for as long as the caller keeps them.
pub(super) fn examine(dir: &Path, image: &Path, pin: Pin) -> (Option<(Handle, Handle)>, Health) {
    let Some(parent) = dir.parent() else {
        return (None, Health::Unsafe(87));
    };
    let parent = match pin(parent) {
        Ok(parent) => parent,
        Err(code) => return (None, Health::Unsafe(code)),
    };
    let folder = match pin(dir) {
        Ok(folder) => folder,
        Err(code @ (2 | 3)) => {
            let finding = Finding {
                damage: Damage::Directory,
                code,
                owner: None,
            };
            return (None, Health::Damaged(finding));
        }
        Err(code) => return (None, Health::Unsafe(code)),
    };
    let health = match (record(dir, pin), image_missing(image)) {
        (Record::Unsafe(code), _) => Health::Unsafe(code),
        (Record::Account(owner), None) => Health::Whole(owner),
        (Record::Account(owner), Some(code)) => Health::Damaged(Finding {
            damage: Damage::Image,
            code,
            owner: Some(owner),
        }),
        (Record::Unusable(code), image) => Health::Damaged(Finding {
            damage: if image.is_some() {
                Damage::OwnerAndImage
            } else {
                Damage::Owner
            },
            code,
            owner: None,
        }),
    };
    (Some((parent, folder)), health)
}

pub fn status() -> std::result::Result<ServiceStatus, ServiceIssue> {
    let dir = directory().ok();
    crate::util::stage("privileged service status", inspect())
        .map_err(|code| issue(code, dir.as_deref()))
}

/// Whether a service of this name is registered and stays so, whatever it
/// has left of its files: one marked for deletion is on its way out, and so
/// is one whose registration another program deleted (`orphaned`).
pub(crate) fn is_registered() -> bool {
    scm(SC_MANAGER_CONNECT)
        .and_then(|manager| open(&manager, SERVICE_QUERY_STATUS))
        .is_ok_and(|service| service.is_some())
        && !orphaned()
        && !marked_for_deletion(HKEY_LOCAL_MACHINE, &registration())
}

pub(super) fn inspect() -> Result<ServiceStatus> {
    let manager = scm(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)? else {
        return Ok(ServiceStatus::new(ServiceState::NotInstalled));
    };
    let dir = directory()?;
    let image = match binary(&service, &dir) {
        Ok(image) => image,
        // What the SCM keeps of a registration another program deleted
        // cannot start, and goes when Windows next starts: as after that, the
        // service is not installed. Installing or removing deletes it now.
        Err(ORPHANED) => {
            argus_core::diagnostics::warn(
                "privileged service registration orphaned",
                "registry key deleted by another program; the SCM keeps the service until Windows restarts",
            );
            return Ok(ServiceStatus::new(ServiceState::NotInstalled));
        }
        // Another program's service of this name, or a registration that no
        // longer reads as this one: nothing of it is Argus's to manage.
        Err(code) => {
            return Ok(ServiceStatus::failed(
                ServiceState::Unavailable,
                code,
                Some(&dir),
            ));
        }
    };
    // A removal deletes the files once the deletion is on disk, while another
    // program's handle may still keep the registration: that is no damage.
    if marked_for_deletion(HKEY_LOCAL_MACHINE, &registration()) {
        return Ok(ServiceStatus::new(ServiceState::DeletePending));
    }
    let (_pins, health) = examine(&dir, &image, &|path| security::protect_present(path, &dir));
    if let Health::Damaged(finding) = &health {
        let lacking = match finding.damage {
            Damage::Directory => dir.clone(),
            Damage::Image => image.clone(),
            Damage::Owner | Damage::OwnerAndImage => dir.join(OWNER_FILE),
        };
        argus_core::diagnostics::warn(
            "privileged service installation damaged",
            format!(
                "{}; {}; path={}",
                finding.damage.log(),
                argus_core::diagnostics::code(finding.code),
                crate::util::log_path(&lacking)
            ),
        );
    }
    let s = query(&service)?;
    Ok(describe(
        health,
        &s,
        &security::current_sid()?,
        Some(&dir),
        |pid| crate::pipe::request(crate::PIPE_NAME, pid, crate::Operation::Ping),
    ))
}

/// The status of a registered service of ours for `account`, from what
/// `examine` found and the SCM reports. `ping` asks the running service of
/// this account for its version.
pub(super) fn describe(
    health: Health,
    s: &SERVICE_STATUS_PROCESS,
    account: &str,
    install_dir: Option<&Path>,
    ping: impl FnOnce(u32) -> Result<crate::Reply>,
) -> ServiceStatus {
    let owner = match health {
        Health::Whole(owner) => owner,
        Health::Unsafe(code) => {
            return ServiceStatus::failed(ServiceState::Unavailable, code, install_dir);
        }
        Health::Damaged(finding) => return broken(finding, account),
    };
    let authorized = owner == account;
    let mut status = ServiceStatus {
        authorized,
        other_owner: !authorized,
        ..ServiceStatus::new(match s.dwCurrentState {
            SERVICE_RUNNING => ServiceState::Running,
            SERVICE_STOPPED => ServiceState::Stopped,
            SERVICE_START_PENDING => ServiceState::StartPending,
            SERVICE_STOP_PENDING => ServiceState::StopPending,
            _ => ServiceState::Unavailable,
        })
    };
    if s.dwCurrentState == SERVICE_RUNNING && authorized {
        note_ping(&mut status, install_dir, ping(s.dwProcessId));
    } else if !authorized {
        status.error = Some(ServiceIssue::OtherOwner);
    } else if s.dwCurrentState == SERVICE_STOPPED && !matches!(s.dwWin32ExitCode, 0 | 1077) {
        status.error = Some(issue(s.dwWin32ExitCode, install_dir));
    }
    status
}

/// A registered service that lacks part of its files. It cannot start, or
/// cannot be shown to be this account's, whatever the SCM says of it.
fn broken(finding: Finding, account: &str) -> ServiceStatus {
    let authorized = finding.owner.as_deref() == Some(account);
    let other_owner = finding.owner.is_some() && !authorized;
    ServiceStatus {
        authorized,
        other_owner,
        damage: Some(finding.damage),
        repair: match finding.owner {
            Some(_) if authorized => Some(RepairAction::Update),
            Some(_) => None,
            None => Some(RepairAction::Repair),
        },
        error: Some(ServiceIssue::Damaged {
            damage: finding.damage,
            other_owner,
            code: Some(finding.code),
        }),
        ..ServiceStatus::new(ServiceState::Broken)
    }
}

/// Records what a Ping of the running service of this account answered.
pub(super) fn note_ping(
    status: &mut ServiceStatus,
    install_dir: Option<&Path>,
    ping: Result<crate::Reply>,
) {
    let code = match ping {
        Ok(crate::Reply::Pong { version, .. }) => {
            status.version = Some(version);
            return;
        }
        // Only a service of another protocol answers a Ping otherwise.
        Ok(_) => crate::util::INCOMPATIBLE,
        Err(e) => e,
    };
    status.incompatible = code == crate::util::INCOMPATIBLE;
    status.error = Some(issue(code, install_dir));
}

pub(crate) fn running_pid() -> Result<Option<u32>> {
    let manager = scm(SC_MANAGER_CONNECT)?;
    let Some(service) = open(&manager, SERVICE_QUERY_STATUS | SERVICE_QUERY_CONFIG)? else {
        return Ok(None);
    };
    let s = query(&service)?;
    if s.dwCurrentState != SERVICE_RUNNING {
        return Ok(None);
    }
    let dir = directory()?;
    let _parent = security::protect_directory(dir.parent().ok_or(87u32)?, &dir)?;
    let _guard = security::protect_directory(&dir, &dir)?;
    match binary(&service, &dir) {
        // Not installed, as `status` says: nothing tells it is this
        // account's, or even Argus's.
        Err(ORPHANED) => return Ok(None),
        result => result?,
    };
    match record(&dir, &|path| security::protect_present(path, &dir)) {
        Record::Account(owner) => Ok((owner == security::current_sid()?).then_some(s.dwProcessId)),
        // A service whose record is gone cannot be shown to be this
        // account's: as absent as another account's. `status` reports it.
        Record::Unusable(_) => Ok(None),
        Record::Unsafe(code) => Err(code),
    }
}
