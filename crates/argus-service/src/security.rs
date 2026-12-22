use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Security::{LookupAccountNameW, SID_NAME_USE, SidTypeDomain, SidTypeUser};

use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    ConvertStringSidToSidW, GetSecurityInfo, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SetSecurityInfo,
};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    GetSecurityDescriptorDacl, GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation,
    IsTokenRestricted, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, RevertToSelf,
    SECURITY_ATTRIBUTES, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel,
    TokenIsAppContainer, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle, OPEN_EXISTING,
};
use windows::Win32::System::Pipes::{GetNamedPipeClientProcessId, ImpersonateNamedPipeClient};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcess, OpenProcessToken, OpenThreadToken,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::core::{PCWSTR, PWSTR};

use crate::util::{Handle, Result, UNSAFE_PATH, UnsafeReason, UnsafeTarget, wide, win};

// Windows Resource Protection uses this fixed service SID on every machine.
// Trust the identity directly: name lookup can fail under a restricted token.
const TRUSTED_INSTALLER_SID: &str =
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

pub struct Descriptor(pub PSECURITY_DESCRIPTOR);
impl Descriptor {
    pub fn new(sddl: &str) -> Result<Self> {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let s = wide(sddl);
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(s.as_ptr()),
                1,
                &mut sd,
                None,
            )
        }
        .map_err(win)?;
        Ok(Self(sd))
    }

    pub fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0.0)));
        }
    }
}

fn sid_string(sid: PSID) -> Result<String> {
    let mut p = PWSTR::null();
    unsafe { ConvertSidToStringSidW(sid, &mut p) }.map_err(win)?;
    let text = unsafe { p.to_string() }.map_err(|_| 87u32);
    unsafe {
        let _ = LocalFree(Some(HLOCAL(p.0.cast())));
    }
    text
}

pub fn validate_sid(sid: &str) -> Result<()> {
    if sid.len() > 184 || sid.contains('\0') {
        return Err(87);
    }
    let mut p = PSID::default();
    unsafe { ConvertStringSidToSidW(PCWSTR(wide(sid).as_ptr()), &mut p) }.map_err(win)?;
    let canonical = sid_string(p);
    unsafe {
        let _ = LocalFree(Some(HLOCAL(p.0)));
    }
    if canonical? != sid {
        return Err(87);
    }
    // Only a person's account may be authorized: local and domain accounts
    // (S-1-5-21-…) and Microsoft Entra accounts (S-1-12-1-…). Never a group
    // or well-known SID such as Everyone, Anonymous or SYSTEM.
    if !(sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-")) {
        return Err(87);
    }
    Ok(())
}

pub(crate) fn token_user(token: HANDLE) -> Result<String> {
    let mut size = 0;
    unsafe {
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
    }
    if size == 0 || size > 4096 {
        return Err(87);
    }
    let mut data = vec![0u64; (size as usize).div_ceil(8)];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(data.as_mut_ptr().cast()),
            size,
            &mut size,
        )
    }
    .map_err(win)?;
    sid_string(unsafe { (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

pub fn current_sid() -> Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.map_err(win)?;
    token_user(Handle(token).0)
}

/// Task Scheduler may normalize a principal SID to its local account name.
pub(crate) fn account_sid(name: &str) -> Result<String> {
    if validate_sid(name).is_ok() {
        return Ok(name.into());
    }
    let (sid, domain, kind) = lookup_account(name)?;
    if kind == SidTypeUser {
        return Ok(sid);
    }
    // A bare user name matching the computer can resolve to its domain SID.
    // Qualify only that ambiguity, and still require a user account result.
    if kind == SidTypeDomain && !domain.is_empty() && !name.contains(['\\', '@']) {
        let (sid, _, kind) = lookup_account(&format!("{domain}\\{name}"))?;
        if kind == SidTypeUser {
            return Ok(sid);
        }
    }
    Err(13)
}

fn lookup_account(name: &str) -> Result<(String, String, SID_NAME_USE)> {
    let mut bytes = [0u64; 32];
    let mut size = size_of_val(&bytes) as u32;
    let mut domain = [0u16; 256];
    let mut domain_size = domain.len() as u32;
    let mut kind = SID_NAME_USE::default();
    let sid = PSID(bytes.as_mut_ptr().cast());
    unsafe {
        LookupAccountNameW(
            None,
            PCWSTR(wide(name).as_ptr()),
            Some(sid),
            &mut size,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_size,
            &mut kind,
        )
    }
    .map_err(win)?;
    let end = domain.iter().position(|c| *c == 0).unwrap_or(domain.len());
    let domain = String::from_utf16(&domain[..end]).map_err(|_| 13u32)?;
    Ok((sid_string(sid)?, domain, kind))
}

/// A sandboxed process of the owner (restricted or AppContainer token) runs
/// with less than the owner's rights and must not borrow them from the service.
pub(crate) fn sandboxed(token: HANDLE) -> Result<bool> {
    // The bindings map the BOOL to a Result: Ok means restricted.
    if unsafe { IsTokenRestricted(token) }.is_ok() {
        return Ok(true);
    }
    let mut app_container = 0u32;
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token,
            TokenIsAppContainer,
            Some((&raw mut app_container).cast()),
            size_of::<u32>() as u32,
            &mut size,
        )
    }
    .map_err(win)?;
    Ok(app_container != 0)
}

/// The token's integrity level as its RID: 0x2000 is medium, 0x3000 high;
/// 0 when the label has none.
fn integrity(token: HANDLE) -> Result<u32> {
    let mut data = [0u64; 64];
    let mut size = 0;
    unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(data.as_mut_ptr().cast()),
            std::mem::size_of_val(&data) as u32,
            &mut size,
        )
    }
    .map_err(win)?;
    let sid = unsafe { (*data.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid };
    let count = unsafe { *GetSidSubAuthorityCount(sid) };
    Ok(if count == 0 {
        0
    } else {
        unsafe { *GetSidSubAuthority(sid, u32::from(count) - 1) }
    })
}

/// Whether a token is the owner's, not sandboxed, at medium integrity or
/// above: a process the owner's own pipes deal with, on either end.
pub(crate) fn owners_peer(token: HANDLE, owner: &str) -> Result<bool> {
    Ok(token_user(token)? == owner && unconfined(token)?)
}

/// What `owners_peer` asks beyond the account: not sandboxed, at medium
/// integrity or above.
fn unconfined(token: HANDLE) -> Result<bool> {
    Ok(!sandboxed(token)? && integrity(token)? >= 0x2000)
}

/// Whether to take the connection at the client end of `pipe` to a worker: no
/// when the client process's own token, read as the connection arrives, is
/// sandboxed or below medium integrity. Such a process may open the pipe for
/// reading, though never for writing a request, and would hold a worker until
/// the read timed out. What cannot be read (the client gone, or its process or
/// token kept from the service) is taken: `authenticate` still decides, by the
/// token the request comes with, as before this check.
///
/// This is not that decision. The process's token is not always the one its
/// connecting thread impersonates: a confined process holding an unconfined
/// token could connect as it and pass `authenticate`, and is turned away here.
/// Argus's own clients connect as their process.
pub(crate) fn may_connect(pipe: HANDLE) -> bool {
    let confined = || -> Result<bool> {
        let mut pid = 0;
        unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.map_err(win)?;
        let process = Handle(
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(win)?,
        );
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) }.map_err(win)?;
        Ok(!unconfined(Handle(token).0)?)
    };
    !confined().unwrap_or(false)
}

/// Identification-only impersonation is enough to read the token. Always
/// revert before executing an operation, including every error path.
pub fn authenticate(pipe: HANDLE, owner: &str) -> Result<u32> {
    unsafe { ImpersonateNamedPipeClient(pipe) }.map_err(win)?;
    let result = (|| {
        let mut token = HANDLE::default();
        unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token) }
            .map_err(win)?;
        let token = Handle(token);
        if !owners_peer(token.0, owner)? {
            return Err(5);
        }
        let mut pid = 0;
        unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.map_err(win)?;
        Ok(pid)
    })();
    // Continuing under an unknown impersonation token is never safe.
    if unsafe { RevertToSelf() }.is_err() {
        std::process::abort();
    }
    result
}

pub fn pipe_descriptor(owner: &str) -> Result<Descriptor> {
    validate_sid(owner)?;
    // FILE_WRITE_DATA, not GENERIC_WRITE (which grants CREATE_PIPE_INSTANCE).
    Descriptor::new(&format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00100083;;;{owner})S:(ML;;NW;;;ME)"
    ))
}

pub fn directory_descriptor() -> Result<Descriptor> {
    Descriptor::new("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)")
}

/// An installation folder outside Program Files: what Program Files hands
/// down, without TrustedInstaller. Packaged apps (the Start menu among them)
/// read program icons as they can in Program Files.
pub(crate) fn installation_descriptor() -> Result<Descriptor> {
    Descriptor::new(
        "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)(A;OICI;FRFX;;;AC)(A;OICI;FRFX;;;S-1-15-2-2)",
    )
}

/// The standard-permission client pins the SCM-reported process while checking
/// the pipe PID. Grant only query/synchronize on this process, never injection
/// or termination rights.
pub fn allow_process_query(owner: &str) -> Result<()> {
    validate_sid(owner)?;
    let sd = Descriptor::new(&format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x00101000;;;{owner})"
    ))?;
    let mut present = false.into();
    let mut defaulted = false.into();
    let mut dacl = std::ptr::null_mut();
    unsafe { GetSecurityDescriptorDacl(sd.0, &mut present, &mut dacl, &mut defaulted) }
        .map_err(win)?;
    unsafe {
        SetSecurityInfo(
            GetCurrentProcess(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(dacl),
            None,
        )
    }
    .ok()
    .map_err(win)
}

/// Pin the directory against renaming, reject reparse points, and refuse any
/// owner/allow ACE that could let an unprivileged account replace service code.
pub fn protect_directory(path: &Path, install_dir: &Path) -> Result<Handle> {
    protect(path, install_dir, || true)
}

/// `protect_directory` for a path whose absence (2, 3) is the caller's to
/// report: only the refusal of something that is there is logged as rejected.
pub fn protect_present(path: &Path, install_dir: &Path) -> Result<Handle> {
    protect(path, install_dir, || false)
}

/// `protect_directory` for an optional path whose absence (2, 3) is normal:
/// its absence is logged as rejected only when `report_absent` says it was
/// expected, while every other failure is logged either way.
pub fn protect_optional(
    path: &Path,
    install_dir: &Path,
    report_absent: impl FnOnce() -> bool,
) -> Result<Handle> {
    protect(path, install_dir, report_absent)
}

fn protect(
    path: &Path,
    install_dir: &Path,
    report_absent: impl FnOnce() -> bool,
) -> Result<Handle> {
    let mut trace = PathInspection::default();
    inspect_path_with(path, &mut trace).map_err(|error| {
        let code = error.code_for(path, install_dir);
        if should_report(error, report_absent) {
            argus_core::diagnostics::warn(
                "protected path rejected",
                format!(
                    "{}; path={}; check={trace:?}",
                    argus_core::diagnostics::code(code),
                    crate::util::log_path(path)
                ),
            );
        }
        code
    })
}

/// Whether a failed check is logged as rejected: any failure other than the
/// path's absence, or an absence the caller reports as unexpected.
fn should_report(error: PathError, report_absent: impl FnOnce() -> bool) -> bool {
    !matches!(error, PathError::Os(2 | 3)) || report_absent()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathError {
    Os(u32),
    ReparsePoint,
    Owner,
    Permissions,
    Writable,
}

/// Facts from the handle/ACE that actually failed; never account names or
/// arbitrary security-descriptor text. Callers supply the affected path.
#[derive(Debug, Default)]
pub(crate) struct PathInspection {
    pub stage: &'static str,
    pub reason: Option<PathError>,
    pub owner: &'static str,
    pub attributes: Option<u32>,
    pub ace_index: Option<u16>,
    pub ace_type: Option<u8>,
    pub ace_flags: Option<u8>,
    pub access_mask: Option<u32>,
    pub trustee: &'static str,
}

fn principal_name(sid: &str) -> &'static str {
    match sid {
        "S-1-5-18" => "SYSTEM",
        "S-1-5-32-544" => "Administrators",
        "S-1-5-32-545" => "Users",
        "S-1-1-0" => "Everyone",
        "S-1-5-11" => "Authenticated Users",
        "S-1-5-13" => "Terminal Server User",
        "S-1-3-0" => "Creator Owner",
        "S-1-15-2-1" => "All Application Packages",
        "S-1-15-2-2" => "All Restricted Application Packages",
        TRUSTED_INSTALLER_SID => "TrustedInstaller",
        _ => "other account or group",
    }
}

impl PathError {
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Os(code) => code,
            _ => UNSAFE_PATH,
        }
    }

    pub(crate) fn unsafe_reason(self) -> std::result::Result<UnsafeReason, u32> {
        match self {
            Self::Os(code) => Err(code),
            Self::Writable => Ok(UnsafeReason::Writable),
            Self::Owner => Ok(UnsafeReason::Owner),
            Self::ReparsePoint => Ok(UnsafeReason::ReparsePoint),
            Self::Permissions => Ok(UnsafeReason::Permissions),
        }
    }

    pub(crate) fn code_for(self, path: &Path, install_dir: &Path) -> u32 {
        let reason = match self.unsafe_reason() {
            Ok(reason) => reason,
            Err(code) => return code,
        };
        match classify_protected_path(path, install_dir) {
            Some(target) => crate::util::unsafe_path_code(target, reason),
            None => UNSAFE_PATH,
        }
    }
}

fn classify_protected_path(path: &Path, install_dir: &Path) -> Option<UnsafeTarget> {
    let legacy = install_dir
        .parent()
        .map(|parent| parent.join(crate::util::LEGACY_RUNTIME));
    classify_protected_path_in(path, install_dir, legacy.as_deref())
}

fn classify_protected_path_in(
    path: &Path,
    root: &Path,
    legacy: Option<&Path>,
) -> Option<UnsafeTarget> {
    match path_relation(path, root) {
        Some(false) => return Some(UnsafeTarget::ProtectedDir),
        Some(true) => return Some(UnsafeTarget::ProtectedItem),
        None => {}
    }
    if let Some(legacy) = legacy {
        match path_relation(path, legacy) {
            Some(false) => return Some(UnsafeTarget::LegacyRuntimeDir),
            Some(true) => return Some(UnsafeTarget::LegacyRuntimeItem),
            None => {}
        }
    }
    if let Some(programs) = root.parent()
        && path_relation(path, programs) == Some(false)
    {
        return Some(UnsafeTarget::ProgramFiles);
    }
    None
}

pub(crate) fn path_relation(path: &Path, base: &Path) -> Option<bool> {
    let mut parts = path.components();
    for expected in base.components() {
        let actual = parts.next()?;
        if !same_component(actual, expected) {
            return None;
        }
    }
    Some(parts.next().is_some())
}

fn same_component(a: std::path::Component<'_>, b: std::path::Component<'_>) -> bool {
    use std::path::{Component, Prefix};
    match (a, b) {
        (Component::Prefix(a), Component::Prefix(b)) => match (a.kind(), b.kind()) {
            (Prefix::Disk(a), Prefix::Disk(b))
            | (Prefix::VerbatimDisk(a), Prefix::VerbatimDisk(b)) => a.eq_ignore_ascii_case(&b),
            _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
        },
        (Component::RootDir, Component::RootDir) => true,
        (Component::Normal(a), Component::Normal(b)) => {
            a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        }
        _ => a == b,
    }
}

impl From<u32> for PathError {
    fn from(code: u32) -> Self {
        Self::Os(code)
    }
}

pub(crate) fn inspect_path_with(
    path: &Path,
    trace: &mut PathInspection,
) -> std::result::Result<Handle, PathError> {
    inspect_held(path, Hold::Content, trace)
}

/// What only SYSTEM, Administrators and TrustedInstaller may do to a folder
/// or file, beyond owning it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hold {
    /// A volume root: delete or rename what is in it (FILE_DELETE_CHILD), or
    /// change its permissions or owner. Creating folders in it stays open.
    Root,
    /// A folder above the protected one: the same, and rename it (DELETE).
    Parent,
    /// The protected folder or a file in it: write to it in any way.
    Content,
}

impl Hold {
    fn mask(self) -> u32 {
        // GENERIC_ALL and MAXIMUM_ALLOWED grant all of the specific rights.
        const ANY: u32 = 0x1000_0000 | 0x0200_0000;
        const DELETE_CHILD_DAC_OWNER: u32 = 0x40 | 0x4_0000 | 0x8_0000;
        match self {
            Self::Root => ANY | DELETE_CHILD_DAC_OWNER,
            Self::Parent => ANY | DELETE_CHILD_DAC_OWNER | 0x1_0000,
            Self::Content => 0x520d_0156,
        }
    }
}

/// `inspect_path_with` for what `hold` keeps from other accounts.
pub(crate) fn inspect_held(
    path: &Path,
    hold: Hold,
    trace: &mut PathInspection,
) -> std::result::Result<Handle, PathError> {
    let result = inspect_path_inner(path, hold.mask(), trace);
    trace.reason = result.as_ref().err().copied();
    result
}

fn inspect_path_inner(
    path: &Path,
    write_mask: u32,
    trace: &mut PathInspection,
) -> std::result::Result<Handle, PathError> {
    let path = wide(&path.to_string_lossy());
    trace.stage = "CreateFileW (READ_CONTROL | FILE_READ_ATTRIBUTES, open reparse point)";
    let h = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0x20000 | FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(win)?;
    let handle = Handle(h);
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    trace.stage = "GetFileInformationByHandle";
    unsafe { GetFileInformationByHandle(h, &mut info) }.map_err(win)?;
    trace.attributes = Some(info.dwFileAttributes);
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(PathError::ReparsePoint);
    }
    let mut owner = PSID::default();
    let mut dacl = std::ptr::null_mut::<ACL>();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    trace.stage = "GetSecurityInfo (owner and DACL)";
    unsafe {
        GetSecurityInfo(
            h,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            Some(&mut sd),
        )
    }
    .ok()
    .map_err(win)?;
    let _sd = Descriptor(sd);
    check_acl_with(owner, dacl, write_mask, trace)?;
    Ok(handle)
}

pub(crate) fn inspect_registry_key(
    key: windows::Win32::System::Registry::HKEY,
    trace: &mut PathInspection,
) -> std::result::Result<(), PathError> {
    let mut owner = PSID::default();
    let mut dacl = std::ptr::null_mut::<ACL>();
    let mut sd = PSECURITY_DESCRIPTOR::default();
    trace.stage = "GetSecurityInfo (registry owner and DACL)";
    unsafe {
        GetSecurityInfo(
            HANDLE(key.0),
            windows::Win32::Security::Authorization::SE_REGISTRY_KEY,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            Some(&mut dacl),
            None,
            Some(&mut sd),
        )
    }
    .ok()
    .map_err(win)?;
    let _sd = Descriptor(sd);
    // Registry writes are SET_VALUE/CREATE_SUB_KEY, not file write bits.
    let result = check_acl_with(owner, dacl, 0x520d_0006, trace);
    trace.reason = result.as_ref().err().copied();
    result
}

fn check_acl_with(
    owner: PSID,
    dacl: *mut ACL,
    write_mask: u32,
    trace: &mut PathInspection,
) -> std::result::Result<(), PathError> {
    trace.stage = "owner SID validation";
    let owner = sid_string(owner)?;
    trace.owner = principal_name(&owner);
    if !trusted(&owner) {
        return Err(PathError::Owner);
    }
    trace.stage = "DACL presence";
    if dacl.is_null() {
        return Err(PathError::Permissions);
    }
    for index in 0..unsafe { (*dacl).AceCount } {
        trace.stage = "GetAce";
        trace.ace_index = Some(index);
        let mut ace: *mut c_void = std::ptr::null_mut();
        unsafe { GetAce(dacl, u32::from(index), &mut ace) }.map_err(win)?;
        let header = unsafe { &*ace.cast::<ACE_HEADER>() };
        trace.ace_type = Some(header.AceType);
        trace.ace_flags = Some(header.AceFlags);
        trace.access_mask = None;
        trace.trustee = "";
        // Inherit-only entries do not apply to this object. Service files are
        // created with their own protected DACL, not the parent's template.
        if header.AceFlags & 0x08 != 0 {
            continue;
        }
        if header.AceType == 1 {
            continue;
        } // Deny ACEs cannot grant write access.
        if header.AceType != 0 {
            trace.stage = "unsupported ACE type";
            return Err(PathError::Permissions);
        }
        let allow = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        let sid = PSID((&allow.SidStart as *const u32).cast_mut().cast());
        trace.stage = "allow ACE write permissions";
        trace.access_mask = Some(allow.Mask);
        if allow.Mask & write_mask != 0 {
            let sid = sid_string(sid)?;
            trace.trustee = principal_name(&sid);
            if !trusted(&sid) {
                return Err(PathError::Writable);
            }
        }
    }
    Ok(())
}

fn trusted(sid: &str) -> bool {
    matches!(sid, "S-1-5-18" | "S-1-5-32-544" | TRUSTED_INSTALLER_SID)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A copy of this process's token at low integrity, as a browser sandbox
    /// or another low-integrity program of the account runs with. Starting a
    /// process with it needs no privilege.
    pub(crate) fn low_integrity_token() -> Handle {
        use windows::Win32::Security::{
            DuplicateTokenEx, GetLengthSid, SID_AND_ATTRIBUTES, SecurityImpersonation,
            SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
            TokenPrimary,
        };
        use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
        let access = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
        let mut own = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut own) }.unwrap();
        let own = Handle(own);
        let mut low = HANDLE::default();
        unsafe {
            DuplicateTokenEx(
                own.0,
                access,
                None,
                SecurityImpersonation,
                TokenPrimary,
                &mut low,
            )
        }
        .unwrap();
        let low = Handle(low);
        let mut sid = PSID::default();
        unsafe { ConvertStringSidToSidW(PCWSTR(wide("S-1-16-4096").as_ptr()), &mut sid) }.unwrap();
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid,
                Attributes: SE_GROUP_INTEGRITY as u32,
            },
        };
        let lowered = unsafe {
            SetTokenInformation(
                low.0,
                TokenIntegrityLevel,
                (&raw const label).cast(),
                size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid),
            )
        };
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sid.0)));
        }
        lowered.unwrap();
        low
    }

    #[test]
    fn only_clients_known_to_be_confined_are_turned_away() {
        let mut own = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut own) }.unwrap();
        let own = Handle(own);
        assert!(unconfined(own.0).unwrap());
        assert!(!unconfined(low_integrity_token().0).unwrap());
        // A client that cannot be asked about is left to `authenticate`.
        assert!(may_connect(HANDLE::default()));
    }

    fn inspect_acl(sddl: &str) -> std::result::Result<(), PathError> {
        inspect_acl_mask(sddl, 0x520d_0156)
    }

    fn inspect_acl_mask(sddl: &str, mask: u32) -> std::result::Result<(), PathError> {
        inspect_acl_details(sddl, mask, &mut PathInspection::default())
    }

    fn inspect_acl_details(
        sddl: &str,
        mask: u32,
        trace: &mut PathInspection,
    ) -> std::result::Result<(), PathError> {
        let descriptor = Descriptor::new(sddl).unwrap();
        let mut owner = PSID::default();
        let mut defaulted = false.into();
        let mut present = false.into();
        let mut dacl = std::ptr::null_mut();
        unsafe {
            windows::Win32::Security::GetSecurityDescriptorOwner(
                descriptor.0,
                &mut owner,
                &mut defaulted,
            )
        }
        .unwrap();
        unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted) }
            .unwrap();
        check_acl_with(owner, dacl, mask, trace)
    }

    #[test]
    fn unsafe_acl_diagnostics_identify_the_exact_owner_or_grant() {
        let mut trace = PathInspection::default();
        assert_eq!(
            inspect_acl_details(
                "O:BAG:BAD:(A;;FA;;;SY)(A;OICIID;FA;;;WD)",
                0x520d_0156,
                &mut trace
            ),
            Err(PathError::Writable)
        );
        assert_eq!(trace.owner, "Administrators");
        assert_eq!(trace.trustee, "Everyone");
        assert_eq!(trace.ace_index, Some(1));
        assert_eq!(trace.access_mask, Some(0x1f01ff));
        assert_eq!(trace.ace_flags, Some(0x13));
        let mut trace = PathInspection::default();
        assert_eq!(
            inspect_acl_details("O:BUG:BUD:(A;;FR;;;BU)", 0x520d_0156, &mut trace),
            Err(PathError::Owner)
        );
        assert_eq!(trace.owner, "Users");
        assert_eq!(trace.stage, "owner SID validation");
    }

    #[test]
    fn inherited_program_files_access_and_explicit_modify_grant() {
        let inherited = "O:BAG:BAD:AI(A;OICIID;FA;;;BA)(A;OICIID;FA;;;SY)(A;OICIID;FRFX;;;BU)";
        let writable = "O:BAG:BAD:AI(A;OICI;0x1301bf;;;BU)(A;OICIID;FA;;;BA)(A;OICIID;FA;;;SY)(A;OICIID;FRFX;;;BU)";
        for hold in [Hold::Parent, Hold::Content] {
            assert_eq!(inspect_acl_mask(inherited, hold.mask()), Ok(()));
            assert_eq!(
                inspect_acl_mask(writable, hold.mask()),
                Err(PathError::Writable)
            );
        }
    }

    #[test]
    fn folders_above_an_installation_may_let_others_add_but_not_replace() {
        let mask = |hold: Hold| hold.mask();
        // A volume Windows formats: Authenticated Users may modify the root
        // and create folders in it, but not delete or rename others' folders.
        let root = "O:SYG:SYD:(A;;FA;;;BA)(A;OICIIO;FA;;;BA)(A;;FA;;;SY)(A;;0x1301bf;;;AU)(A;OICIIO;0x1301bf;;;AU)(A;;0x1200a9;;;BU)";
        assert_eq!(inspect_acl_mask(root, mask(Hold::Root)), Ok(()));
        // The same rights on a folder below the root let them rename it.
        let below = "O:BAG:BAD:AI(A;OICIID;FA;;;BA)(A;OICIID;FA;;;SY)(A;OICIID;0x1301bf;;;AU)";
        assert_eq!(
            inspect_acl_mask(below, mask(Hold::Parent)),
            Err(PathError::Writable)
        );
        // C:\ only lets them create folders.
        let system_root = "O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464G:SYD:(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;BU)(A;OICIIO;SDGXGWGR;;;AU)(A;;0x4;;;AU)";
        for hold in [Hold::Root, Hold::Parent] {
            assert_eq!(inspect_acl_mask(system_root, mask(hold)), Ok(()));
        }
        for (hold, rights) in [
            (Hold::Root, "0x40"),
            (Hold::Root, "WD"),
            (Hold::Root, "WO"),
            (Hold::Root, "GA"),
            (Hold::Parent, "SD"),
        ] {
            let sddl = format!("O:SYG:SYD:(A;;FA;;;SY)(A;;{rights};;;AU)");
            assert_eq!(
                inspect_acl_mask(&sddl, mask(hold)),
                Err(PathError::Writable),
                "{hold:?} {rights}"
            );
        }
        // Owning a folder above is as good as being allowed to re-permit it.
        assert_eq!(
            inspect_acl_mask("O:AUG:SYD:(A;;FA;;;SY)", mask(Hold::Root)),
            Err(PathError::Owner)
        );
    }

    #[test]
    fn a_protected_installation_folder_passes_its_own_check() {
        let descriptor = installation_descriptor().unwrap();
        let mut sddl = windows::core::PWSTR::null();
        unsafe {
            windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                1,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut sddl,
                None,
            )
        }
        .unwrap();
        let text = unsafe { sddl.to_string() }.unwrap();
        unsafe {
            let _ = LocalFree(Some(HLOCAL(sddl.0.cast())));
        }
        assert_eq!(inspect_acl_mask(&text, Hold::Content.mask()), Ok(()));
        assert!(text.contains("S-1-15-2-1") || text.contains(";AC)"));
    }

    #[test]
    fn missing_path_preserves_the_api_and_native_failure() {
        let path = std::env::temp_dir().join(format!(
            "argus-missing-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        let mut trace = PathInspection::default();
        let error = inspect_path_with(&path, &mut trace).err().unwrap();
        assert!(matches!(error, PathError::Os(2 | 3)));
        assert_eq!(trace.reason, Some(error));
        assert!(trace.stage.starts_with("CreateFileW"));
    }

    #[test]
    fn an_absent_optional_path_is_reported_only_when_expected() {
        // A path that is not there stays quiet when the caller expects it to be
        // absent; expecting it, or any other failed check, is still reported.
        assert!(!should_report(PathError::Os(2), || false));
        assert!(!should_report(PathError::Os(3), || false));
        assert!(should_report(PathError::Os(2), || true));
        assert!(should_report(PathError::Os(3), || true));
        for error in [
            PathError::Os(5),
            PathError::ReparsePoint,
            PathError::Owner,
            PathError::Permissions,
            PathError::Writable,
        ] {
            assert!(should_report(error, || false), "{error:?}");
        }
    }

    #[test]
    fn an_absent_optional_folder_keeps_the_native_error_and_only_logs_when_expected() {
        use argus_core::diagnostics::{capture_helper_failures, captured_failures};
        capture_helper_failures();
        let id = crate::taskmgr::id().unwrap();
        let root = std::env::temp_dir().join(format!("argus-optional-{id}"));
        let install = root.join("install");
        let logged = |path: &str| {
            captured_failures().iter().any(|entry| {
                entry.message.contains("protected path rejected")
                    && entry.message.contains(&id)
                    && entry.message.contains(path)
            })
        };

        let missing = root.join("missing");
        // A never-installed optional service leaves the folder absent: the
        // check returns the native error without a rejected-path warning.
        let absent = protect_optional(&missing, &install, || false).err();
        assert!(matches!(absent, Some(2 | 3)), "{absent:?}");
        assert!(!logged("missing"));

        // The same absence is reported when the caller expected the folder,
        // and the caller still gets the same error.
        assert_eq!(protect_optional(&missing, &install, || true).err(), absent);
        assert!(logged("missing"));

        // Something that is there but fails its access or ACL check is
        // reported even where an absent folder would be expected.
        let present = root.join("present");
        std::fs::create_dir_all(&present).unwrap();
        assert!(
            protect_optional(&present, &install, || false)
                .err()
                .is_some_and(|code| !matches!(code, 2 | 3))
        );
        assert!(logged("present"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn uninstall_registry_metadata_must_not_be_user_writable() {
        assert_eq!(
            inspect_acl_mask(
                "O:BAG:BAD:(A;;KA;;;SY)(A;;KA;;;BA)(A;;KR;;;BU)",
                0x520d_0006
            ),
            Ok(())
        );
        for mask in [0x2, 0x4, 0x10000, 0x40000, 0x80000, 0x10000000, 0x40000000] {
            let sddl = format!("O:BAG:BAD:(A;;KA;;;SY)(A;;0x{mask:x};;;BU)");
            assert_eq!(
                inspect_acl_mask(&sddl, 0x520d_0006),
                Err(PathError::Writable)
            );
        }
    }

    #[test]
    fn driver_store_full_control_is_rejected_but_inherited_read_access_is_safe() {
        // The failing machine grants Everyone full control on FileRepository,
        // even though its driver package and the driver itself are read-only.
        assert_eq!(
            inspect_acl(
                "O:BAG:BAD:(A;OICIID;FA;;;SY)(A;OICIID;FA;;;WD)(A;OICIID;0x1200a9;;;AC)(A;OICIID;0x1200a9;;;S-1-15-2-2)"
            ),
            Err(PathError::Writable)
        );
        assert_eq!(
            inspect_acl(
                "O:BAG:BAD:AI(A;OICIID;FA;;;SY)(A;OICIID;0x1200a9;;;WD)(A;OICIID;0x1200a9;;;AC)(A;OICIID;0x1200a9;;;S-1-15-2-2)"
            ),
            Ok(())
        );
        assert_eq!(
            inspect_acl(
                "O:SYG:SYD:AI(A;ID;FA;;;SY)(A;ID;0x1200a9;;;WD)(A;ID;0x1200a9;;;AC)(A;ID;0x1200a9;;;S-1-15-2-2)"
            ),
            Ok(())
        );
    }

    #[test]
    fn path_failures_preserve_the_existing_service_error_codes() {
        let install_dir = Path::new(r"C:\Program Files\Argus Privileged");
        assert_eq!(PathError::Os(5).code(), 5);
        assert_eq!(
            PathError::Os(5).code_for(Path::new(r"C:\Program Files"), install_dir),
            5
        );
        for error in [
            PathError::Owner,
            PathError::Permissions,
            PathError::Writable,
            PathError::ReparsePoint,
        ] {
            assert_eq!(error.code(), UNSAFE_PATH);
            assert_eq!(
                error.code_for(&std::env::temp_dir(), install_dir),
                UNSAFE_PATH
            );
        }
    }

    #[test]
    fn protected_paths_encode_their_exact_location_and_failure_reason() {
        let root = Path::new(r"C:\Program Files\Argus Privileged");
        let legacy = Path::new(r"C:\Program Files\Argus Runtime");
        for (path, expected) in [
            (r"C:\Program Files", Some(UnsafeTarget::ProgramFiles)),
            (r"c:\program files", Some(UnsafeTarget::ProgramFiles)),
            (
                r"C:\Program Files\Argus Privileged",
                Some(UnsafeTarget::ProtectedDir),
            ),
            (
                r"c:\program files\argus privileged",
                Some(UnsafeTarget::ProtectedDir),
            ),
            (
                r"C:\Program Files\Argus Privileged\owner.sid",
                Some(UnsafeTarget::ProtectedItem),
            ),
            (
                r"C:\Program Files\Argus Privileged\runtime\dev.argus\S-1-5-21-1-2-3-1001",
                Some(UnsafeTarget::ProtectedItem),
            ),
            (
                r"C:\Program Files\Argus Runtime",
                Some(UnsafeTarget::LegacyRuntimeDir),
            ),
            (
                r"C:\Program Files\Argus Runtime\dev.argus\S-1-5-21-1-2-3-1001",
                Some(UnsafeTarget::LegacyRuntimeItem),
            ),
            (r"C:\Program Files\Other App", None),
            (r"C:\Program Files\Argus Privileged 2", None),
            (r"D:\Tools\Argus", None),
        ] {
            assert_eq!(
                classify_protected_path_in(Path::new(path), root, Some(legacy)),
                expected,
                "{path}"
            );
        }

        let real_root = crate::layout::root().unwrap();
        let programs = real_root.parent().unwrap();
        assert_eq!(
            crate::util::decode_unsafe_path(PathError::Writable.code_for(programs, &real_root)),
            Some((UnsafeTarget::ProgramFiles, UnsafeReason::Writable))
        );
        assert_eq!(
            crate::util::decode_unsafe_path(PathError::Owner.code_for(&real_root, &real_root)),
            Some((UnsafeTarget::ProtectedDir, UnsafeReason::Owner))
        );
        assert_eq!(
            crate::util::decode_unsafe_path(
                PathError::ReparsePoint.code_for(&real_root.join("owner.sid"), &real_root)
            ),
            Some((UnsafeTarget::ProtectedItem, UnsafeReason::ReparsePoint))
        );
    }

    #[test]
    fn descriptor_uses_current_account_and_rejects_sddl_injection() {
        let sid = current_sid().unwrap();
        assert!(pipe_descriptor(&sid).is_ok());
        assert!(pipe_descriptor("S-1-1-0)(A;;GA;;;WD)").is_err());
    }

    #[test]
    fn only_user_accounts_can_be_authorized() {
        assert!(validate_sid("S-1-5-21-1004336348-1177238915-682003330-1001").is_ok());
        assert!(validate_sid("S-1-12-1-1234567890-1234567890-1234567890-1234567890").is_ok());
        // Everyone, Anonymous, SYSTEM, Administrators, Authenticated Users.
        for sid in ["S-1-1-0", "S-1-5-7", "S-1-5-18", "S-1-5-32-544", "S-1-5-11"] {
            assert!(validate_sid(sid).is_err(), "{sid}");
        }
    }

    #[test]
    fn restricted_tokens_count_as_sandboxed() {
        use windows::Win32::Security::{
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, SID_AND_ATTRIBUTES, TOKEN_ASSIGN_PRIMARY,
            TOKEN_DUPLICATE,
        };
        let mut own = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_ASSIGN_PRIMARY,
                &mut own,
            )
        }
        .unwrap();
        let own = Handle(own);
        assert!(!sandboxed(own.0).unwrap());

        // Restricted to the user's own SID, as a sandboxing broker would do.
        let mut size = 0;
        unsafe {
            let _ = GetTokenInformation(own.0, TokenUser, None, 0, &mut size);
        }
        let mut data = vec![0u64; (size as usize).div_ceil(8)];
        unsafe {
            GetTokenInformation(
                own.0,
                TokenUser,
                Some(data.as_mut_ptr().cast()),
                size,
                &mut size,
            )
        }
        .unwrap();
        let user = unsafe { (*data.as_ptr().cast::<TOKEN_USER>()).User };
        let restrict = [SID_AND_ATTRIBUTES {
            Sid: user.Sid,
            Attributes: 0,
        }];
        let mut restricted = HANDLE::default();
        unsafe {
            CreateRestrictedToken(
                own.0,
                DISABLE_MAX_PRIVILEGE,
                None,
                None,
                Some(&restrict),
                &mut restricted,
            )
        }
        .unwrap();
        let restricted = Handle(restricted);
        assert!(sandboxed(restricted.0).unwrap());
        assert!(!unconfined(restricted.0).unwrap());
    }
    #[test]
    fn refuses_user_writable_service_directory() {
        let dir = crate::layout::root().unwrap();
        assert!(protect_directory(&std::env::temp_dir(), &dir).is_err());
    }

    #[test]
    fn system_program_files_is_a_trusted_parent() {
        let dir = crate::layout::root().unwrap();
        protect_directory(dir.parent().unwrap(), &dir).unwrap();
    }

    #[test]
    fn trusted_installer_owned_files_and_registry_keys_keep_their_acl_checks() {
        for (rights, read, mask) in [("FA", "FRFX", 0x520d_0156), ("KA", "KR", 0x520d_0006)] {
            let safe = format!(
                "O:{TRUSTED_INSTALLER_SID}G:SYD:(A;;{rights};;;{TRUSTED_INSTALLER_SID})(A;;{rights};;;SY)(A;;{rights};;;BA)(A;;{read};;;BU)"
            );
            let mut trace = PathInspection::default();
            assert_eq!(inspect_acl_details(&safe, mask, &mut trace), Ok(()));
            assert_eq!(trace.owner, "TrustedInstaller");
            for trustee in ["BU", "WD", "S-1-5-80-1-2-3-4-5"] {
                let writable = format!("{safe}(A;;{rights};;;{trustee})");
                assert_eq!(inspect_acl_mask(&writable, mask), Err(PathError::Writable));
            }
            let no_dacl = format!("O:{TRUSTED_INSTALLER_SID}G:SYD:NO_ACCESS_CONTROL");
            assert_eq!(
                inspect_acl_mask(&no_dacl, mask),
                Err(PathError::Permissions)
            );
        }
    }

    #[test]
    fn other_service_sids_and_account_owners_remain_untrusted() {
        for owner in [
            "S-1-5-80-0",
            "S-1-5-80-1-2-3-4-5",
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478465",
            "S-1-5-21-1-2-3-1001",
        ] {
            let mut trace = PathInspection::default();
            let sddl = format!("O:{owner}G:SYD:(A;;FA;;;SY)(A;;FA;;;BA)");
            assert_eq!(
                inspect_acl_details(&sddl, 0x520d_0156, &mut trace),
                Err(PathError::Owner)
            );
            assert_eq!(trace.owner, "other account or group");
        }
    }

    #[test]
    fn trusted_installer_acl_does_not_depend_on_account_lookup_access() {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        use windows::Win32::Security::{
            CreateRestrictedToken, CreateWellKnownSid, DISABLE_MAX_PRIVILEGE,
            ImpersonateLoggedOnUser, SID_AND_ATTRIBUTES, TOKEN_DUPLICATE, WinNullSid,
        };
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        // A fresh process prevents other tests from priming the account lookup
        // cache before this restricted-token failure is exercised.
        const CHILD: &str = "ARGUS_TEST_RESTRICTED_INSTALLER_LOOKUP";
        const TEST: &str =
            "security::tests::trusted_installer_acl_does_not_depend_on_account_lookup_access";
        if std::env::var_os(CHILD).is_none() {
            let output = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", TEST, "--nocapture"])
                .env(CHILD, "1")
                .creation_flags(CREATE_NO_WINDOW.0)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{stdout}\n{stderr}");
            assert!(stdout.contains(TEST), "child did not run {TEST}: {stdout}");
            return;
        }

        let mut token = HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
        }
        .unwrap();
        let token = Handle(token);
        let mut bytes = [0u64; 8];
        let sid = PSID(bytes.as_mut_ptr().cast());
        let mut size = size_of_val(&bytes) as u32;
        unsafe { CreateWellKnownSid(WinNullSid, None, Some(sid), &mut size) }.unwrap();
        let restrict = [SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: 0,
        }];
        let mut restricted = HANDLE::default();
        unsafe {
            CreateRestrictedToken(
                token.0,
                DISABLE_MAX_PRIVILEGE,
                None,
                None,
                Some(&restrict),
                &mut restricted,
            )
        }
        .unwrap();
        let restricted = Handle(restricted);
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                if unsafe { RevertToSelf() }.is_err() {
                    std::process::abort();
                }
            }
        }
        let (lookup, result) = {
            unsafe { ImpersonateLoggedOnUser(restricted.0) }.unwrap();
            let _revert = Revert;
            let lookup = lookup_account(r"NT SERVICE\TrustedInstaller");
            let result = inspect_acl(
                "O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464G:SYD:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FRFX;;;BU)",
            );
            (lookup.map(|(sid, _, _)| sid), result)
        };
        eprintln!("TrustedInstaller lookup with restricted token: {lookup:?}");
        assert_eq!(result, Ok(()));
    }
}
