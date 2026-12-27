//! Narrow native operations; callers only pass handles from our owned children.

use super::{Result, ensure};
use serde::{Deserialize, Serialize};
use windows::Wdk::Foundation::{NtQueryObject, OBJECT_INFORMATION_CLASS};
use windows::Win32::Foundation::{
    CloseHandle, CompareObjectHandles, DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS,
    DuplicateHandle, FILETIME, GetHandleInformation, HANDLE,
};
use windows::Win32::Security::{
    GetLengthSid, GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation,
    TokenSessionId, TokenUser,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, GetProcessTimes, OpenProcessToken, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
};
use windows::core::PWSTR;

pub struct Owned(pub HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // Every value is acquired by this process, never a foreign handle number.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn handle(value: u64) -> HANDLE {
    HANDLE(value as usize as *mut _)
}

pub fn value(handle: HANDLE) -> u64 {
    handle.0 as usize as u64
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    pub pid: u32,
    // FILETIME is deliberately not serialized as a JSON number.
    pub birth_ticks: String,
    pub image: String,
    pub owner: Vec<u8>,
    pub session: u32,
    pub elevated: bool,
}

pub fn identity(process: HANDLE) -> Result<Identity> {
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(process, &mut c, &mut e, &mut k, &mut u) }?;
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            Default::default(),
            PWSTR(path.as_mut_ptr()),
            &mut size,
        )
    }?;
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }?;
    let token = Owned(token);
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
        )?;
        GetTokenInformation(
            token.0,
            TokenSessionId,
            Some((&mut session as *mut u32).cast()),
            size_of::<u32>() as u32,
            &mut needed,
        )?;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut needed);
    }
    ensure(needed > 0 && needed <= 16384, "invalid token user length")?;
    let mut user = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }?;
    let sid = unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let length = unsafe { GetLengthSid(sid) } as usize;
    let start = sid.0 as usize;
    let base = user.as_ptr() as usize;
    ensure(
        start >= base
            && start
                .checked_add(length)
                .is_some_and(|end| end <= base + user.len() * size_of::<usize>()),
        "token SID outside returned buffer",
    )?;
    let owner = unsafe { std::slice::from_raw_parts(sid.0.cast::<u8>(), length) }.to_vec();
    Ok(Identity {
        pid: unsafe { GetProcessId(process) },
        birth_ticks: (((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64).to_string(),
        image: String::from_utf16(&path[..size as usize])?,
        owner,
        session,
        elevated: elevation.TokenIsElevated != 0,
    })
}

pub fn process_capability(owned_child: HANDLE) -> Result<Owned> {
    let mut local = HANDLE::default();
    unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            owned_child,
            GetCurrentProcess(),
            &mut local,
            (PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE).0,
            false,
            Default::default(),
        )?;
    }
    Ok(Owned(local))
}

pub fn duplicate(process: HANDLE, source: u64) -> Result<Owned> {
    let mut local = HANDLE::default();
    unsafe {
        DuplicateHandle(
            process,
            handle(source),
            GetCurrentProcess(),
            &mut local,
            0,
            false,
            DUPLICATE_SAME_ACCESS,
        )
    }?;
    Ok(Owned(local))
}

pub fn transfer_process(process: HANDLE, owned_actor: HANDLE) -> Result<u64> {
    let mut remote = HANDLE::default();
    unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            process,
            owned_actor,
            &mut remote,
            (PROCESS_DUP_HANDLE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE).0,
            false,
            Default::default(),
        )?;
    }
    Ok(value(remote))
}

pub fn same(a: HANDLE, b: HANDLE) -> bool {
    unsafe { CompareObjectHandles(a, b) }.as_bool()
}

pub fn valid(h: HANDLE) -> bool {
    let mut flags = 0;
    unsafe { GetHandleInformation(h, &mut flags) }.is_ok()
}

pub fn close_source(process: HANDLE, source: u64) -> std::result::Result<(), i32> {
    let mut unused = HANDLE::default();
    unsafe {
        DuplicateHandle(
            process,
            handle(source),
            HANDLE::default(),
            &mut unused,
            0,
            false,
            DUPLICATE_CLOSE_SOURCE,
        )
    }
    .map_err(|error| error.code().0)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Object {
    pub kind: String,
    pub name: String,
}

pub fn object(h: HANDLE) -> Result<Object> {
    Ok(Object {
        kind: text(h, 2)?,
        name: text(h, 1)?,
    })
}

fn text(h: HANDLE, class: i32) -> Result<String> {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Text {
        length: u16,
        maximum: u16,
        buffer: *const u16,
    }
    let mut bytes = vec![0usize; 16384];
    let mut needed = 0;
    let status = unsafe {
        NtQueryObject(
            Some(h),
            OBJECT_INFORMATION_CLASS(class),
            Some(bytes.as_mut_ptr().cast()),
            (bytes.len() * size_of::<usize>()) as u32,
            Some(&mut needed),
        )
    };
    ensure(status.0 >= 0, "owned fixture object query failed")?;
    let text = unsafe { *bytes.as_ptr().cast::<Text>() };
    if text.length == 0 {
        return Ok(String::new());
    }
    let base = bytes.as_ptr() as usize;
    let start = text.buffer as usize;
    ensure(
        text.length.is_multiple_of(2)
            && start.is_multiple_of(2)
            && start >= base
            && start
                .checked_add(text.length as usize)
                .is_some_and(|end| end <= base + bytes.len() * size_of::<usize>()),
        "object text outside returned buffer",
    )?;
    Ok(String::from_utf16(unsafe {
        std::slice::from_raw_parts(text.buffer, text.length as usize / 2)
    })?)
}
