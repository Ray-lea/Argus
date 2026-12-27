//! The witness pins object identity, not the source handle-table slot. Windows
//! exposes no atomic compare-and-close operation; the final race is unavoidable.
use super::{Outcome, Request, Snapshot, Status};
use crate::util::OwnedHandle;
use std::time::{Duration, Instant};
use windows::Wdk::Foundation::{NtQueryObject, OBJECT_INFORMATION_CLASS};
use windows::Win32::Foundation::{
    CompareObjectHandles, DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, FILETIME,
    HANDLE, WAIT_TIMEOUT,
};
use windows::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenSessionId, TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, FILE_TYPE_DISK, FileStandardInfo,
    GetFileInformationByHandleEx, GetFileType, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, CreateSemaphoreW, CreateWaitableTimerW, GetCurrentProcess,
    GetCurrentProcessId, GetProcessTimes, IsProcessCritical, OpenProcessToken, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};
use windows::Win32::System::WindowsProgramming::PUBLIC_OBJECT_BASIC_INFORMATION;
use windows::core::{HSTRING, PWSTR};
mod rules;

type Result<T> = std::result::Result<T, Outcome>;
fn failure(status: Status) -> Outcome {
    Outcome::new(status)
}
fn os(error: windows::core::Error) -> Outcome {
    Outcome {
        status: if error.code().0 as u32 == 0x80070005 {
            Status::AccessDenied
        } else {
            Status::Unavailable
        },
        code: Some(error.code().0 as u32),
    }
}
fn raw(value: u64) -> HANDLE {
    HANDLE(value as usize as *mut _)
}

#[derive(PartialEq, Eq)]
struct Identity {
    image: String,
    birth: String,
    owner: Vec<u8>,
    session: u32,
    elevated: bool,
}
fn identity(process: HANDLE) -> Result<Identity> {
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process, &mut c, &mut e, &mut k, &mut u) }.map_err(os)?;
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            Default::default(),
            PWSTR(path.as_mut_ptr()),
            &mut size,
        )
    }
    .map_err(os)?;
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.map_err(os)?;
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut session = 0u32;
    let mut needed = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut needed,
        )
        .map_err(os)?;
        GetTokenInformation(
            token.0,
            TokenSessionId,
            Some((&mut session as *mut u32).cast()),
            size_of::<u32>() as u32,
            &mut needed,
        )
        .map_err(os)?;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut needed);
    }
    if needed == 0 || needed > 16384 {
        return Err(failure(Status::Unavailable));
    }
    let mut user = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .map_err(os)?;
    let sid = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let length = unsafe { GetLengthSid(sid) } as usize;
    let base = user.as_ptr() as usize;
    let start = sid.0 as usize;
    if start < base
        || !start
            .checked_add(length)
            .is_some_and(|end| end <= base + user.len() * size_of::<usize>())
    {
        return Err(failure(Status::Unavailable));
    }
    let owner = unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), length) }.to_vec();
    Ok(Identity {
        image: String::from_utf16(&path[..size as usize])
            .map_err(|_| failure(Status::Unavailable))?,
        birth: crate::util::filetime_ticks(c).to_string(),
        owner,
        session,
        elevated: elevation.TokenIsElevated != 0,
    })
}

/// Fail closed on token/query errors. This path never enables debug privilege.
pub fn standard_user() -> bool {
    identity(unsafe { GetCurrentProcess() }).is_ok_and(|id| !id.elevated)
}

/// Authenticate a retained local process handle without granting it authority.
pub fn trusted_peer(process: usize, require_standard: bool) -> bool {
    let Ok(ours) = identity(unsafe { GetCurrentProcess() }) else {
        return false;
    };
    let Ok(theirs) = identity(raw(process as u64)) else {
        return false;
    };
    ours.owner == theirs.owner
        && ours.session == theirs.session
        && ours.image == theirs.image
        && (!require_standard || !theirs.elevated)
}

fn duplicate(process: HANDLE, value: u64) -> Result<OwnedHandle> {
    let mut local = HANDLE::default();
    unsafe {
        DuplicateHandle(
            process,
            raw(value),
            GetCurrentProcess(),
            &mut local,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }
    .map_err(os)?;
    Ok(OwnedHandle(local))
}

fn probe(kind: &str) -> Result<OwnedHandle> {
    let handle = unsafe {
        match kind {
            "Event" => CreateEventW(None, true, false, None),
            "Mutant" => CreateMutexW(None, false, None),
            "Semaphore" => CreateSemaphoreW(None, 0, 1, None),
            "Timer" => CreateWaitableTimerW(None, true, None),
            "File" => {
                let image = std::env::current_exe().map_err(|_| failure(Status::Unavailable))?;
                CreateFileW(
                    &HSTRING::from(image.as_os_str()),
                    FILE_GENERIC_READ.0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            }
            _ => return Err(failure(Status::Unsupported)),
        }
    }
    .map_err(os)?;
    Ok(OwnedHandle(handle))
}

fn slot(process: HANDLE, value: u64, type_index: u32, request: &Request) -> Result<()> {
    let mut buffer = crate::util::AlignedBuf::with_capacity(0);
    let rows = crate::nt::process_handles(process, 256, 16 * 1024 * 1024, &mut buffer)
        .map_err(|_| failure(Status::Unavailable))?;
    let row = rows
        .iter()
        .find(|row| row.handle as u64 == value)
        .ok_or_else(|| failure(Status::Gone))?;
    // Conservatively reject all attributes, including inherited handles. Never
    // clear protect-from-close flags or try a more privileged fallback.
    if row.attributes != 0 {
        return Err(failure(Status::Protected));
    }
    if row.object_type != type_index || row.granted_access != request.access {
        return Err(failure(Status::Changed));
    }
    Ok(())
}
fn metadata(handle: HANDLE, request: &Request) -> Result<()> {
    let mut basic = PUBLIC_OBJECT_BASIC_INFORMATION::default();
    let status = unsafe {
        NtQueryObject(
            Some(handle),
            OBJECT_INFORMATION_CLASS(0),
            Some((&mut basic as *mut PUBLIC_OBJECT_BASIC_INFORMATION).cast()),
            size_of::<PUBLIC_OBJECT_BASIC_INFORMATION>() as u32,
            None,
        )
    };
    if status.0 < 0 {
        return Err(failure(Status::Unavailable));
    }
    if basic.GrantedAccess != request.access {
        return Err(failure(Status::Changed));
    }
    if request.object_type == "File" && unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
        return Err(failure(Status::Unsupported));
    }
    if request.object_type == "File" {
        let mut info = FILE_STANDARD_INFO::default();
        // A disk-class raw device is not necessarily a filesystem file.
        unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileStandardInfo,
                (&mut info as *mut FILE_STANDARD_INFO).cast(),
                size_of::<FILE_STANDARD_INFO>() as u32,
            )
        }
        .map_err(|_| failure(Status::Unsupported))?;
    }
    let kind =
        crate::nt::exact_object_text(handle, 2).ok_or_else(|| failure(Status::Unavailable))?;
    let name =
        crate::nt::exact_object_text(handle, 1).ok_or_else(|| failure(Status::Unavailable))?;
    if kind != request.object_type || name != request.name {
        return Err(failure(Status::Changed));
    }
    Ok(())
}

pub struct Prepared {
    process: OwnedHandle,
    witness: OwnedHandle,
    identity: Identity,
    type_index: u32,
    started: Instant,
    pub details: Snapshot,
    rule: Option<crate::handle_rules::Rule>,
}
impl Prepared {
    pub fn prepare(request: Request) -> Result<Self> {
        if !request.valid() {
            return Err(failure(Status::Unavailable));
        }
        if !request.supported() {
            return Err(failure(Status::Unsupported));
        }
        let current = identity(unsafe { GetCurrentProcess() })?;
        if current.elevated {
            return Err(failure(Status::StandardOnly));
        }
        if request.process.pid == unsafe { GetCurrentProcessId() } {
            return Err(failure(Status::Protected));
        }
        let crate::BirthTime::Verified(birth) = request.process.create_time.birth() else {
            return Err(failure(Status::Gone));
        };
        let process = crate::actions::open_verified(
            request.process.pid,
            birth,
            PROCESS_DUP_HANDLE | PROCESS_QUERY_INFORMATION | PROCESS_SYNCHRONIZE,
        )
        .map_err(|error| {
            use crate::actions::ActionError;
            failure(match error {
                ActionError::AccessDenied => Status::AccessDenied,
                ActionError::NotFound => Status::Gone,
                _ => Status::Unavailable,
            })
        })?;
        let mut critical = windows::core::BOOL::default();
        unsafe { IsProcessCritical(process.0, &mut critical) }.map_err(os)?;
        if critical.as_bool() {
            return Err(failure(Status::Protected));
        }
        let identity = identity(process.0)?;
        if identity.elevated
            || identity.owner != current.owner
            || identity.session != current.session
        {
            return Err(failure(Status::Protected));
        }
        let probe = probe(&request.object_type)?;
        let mut buffer = crate::util::AlignedBuf::with_capacity(0);
        let probes = crate::nt::process_handles(
            unsafe { GetCurrentProcess() },
            256,
            16 * 1024 * 1024,
            &mut buffer,
        )
        .map_err(|_| failure(Status::Unavailable))?;
        let type_index = probes
            .iter()
            .find(|row| row.handle == probe.0.0 as usize)
            .ok_or_else(|| failure(Status::Unavailable))?
            .object_type;
        slot(process.0, request.value, type_index, &request)?;
        let witness = duplicate(process.0, request.value)?;
        metadata(witness.0, &request)?;
        let details = Snapshot {
            request,
            image: identity.image.clone(),
            birth_ticks: identity.birth.clone(),
        };
        Ok(Self {
            process,
            witness,
            identity,
            type_index,
            started: Instant::now(),
            details,
            rule: None,
        })
    }

    /// Consumes the lease before any submission. Never retries CLOSE_SOURCE.
    pub fn commit(self) -> Outcome {
        match self.recheck() {
            Err(outcome) => outcome,
            Ok(_second) => {
                let mut unused = HANDLE::default();
                match unsafe {
                    DuplicateHandle(
                        self.process.0,
                        raw(self.details.request.value),
                        HANDLE::default(),
                        &mut unused,
                        0,
                        false,
                        DUPLICATE_CLOSE_SOURCE,
                    )
                } {
                    Ok(()) => failure(Status::Closed),
                    // CLOSE_SOURCE may close the source even on API failure.
                    Err(error) => Outcome {
                        status: Status::Unknown,
                        code: Some(error.code().0 as u32),
                    },
                }
            }
        }
    }
    fn recheck(&self) -> Result<OwnedHandle> {
        if self.started.elapsed() >= Duration::from_secs(30) {
            return Err(failure(Status::Expired));
        }
        if !standard_user() {
            return Err(failure(Status::StandardOnly));
        }
        if unsafe { WaitForSingleObject(self.process.0, 0) } != WAIT_TIMEOUT {
            return Err(failure(Status::Gone));
        }
        if identity(self.process.0)? != self.identity {
            return Err(failure(Status::Changed));
        }
        if let Some(rule) = &self.rule {
            let (request, witness) =
                rules::unique(self.process.0, self.details.request.process, rule)?;
            if request != self.details.request
                || !unsafe { CompareObjectHandles(witness.0, self.witness.0) }.as_bool()
            {
                return Err(failure(Status::Changed));
            }
        }
        let mut critical = windows::core::BOOL::default();
        unsafe { IsProcessCritical(self.process.0, &mut critical) }.map_err(os)?;
        if critical.as_bool() {
            return Err(failure(Status::Protected));
        }
        slot(
            self.process.0,
            self.details.request.value,
            self.type_index,
            &self.details.request,
        )?;
        let second = duplicate(self.process.0, self.details.request.value)?;
        if !unsafe { CompareObjectHandles(self.witness.0, second.0) }.as_bool() {
            return Err(failure(Status::Changed));
        }
        metadata(second.0, &self.details.request)?;
        // Name/file queries can block. Re-read the source slot after them,
        // keeping the witness alive until submission.
        if self.started.elapsed() >= Duration::from_secs(30) {
            return Err(failure(Status::Expired));
        }
        drop(second);
        let last = duplicate(self.process.0, self.details.request.value)?;
        if !unsafe { CompareObjectHandles(self.witness.0, last.0) }.as_bool() {
            return Err(failure(Status::Changed));
        }
        Ok(last)
    }
}
