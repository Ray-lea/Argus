//! On-demand details for a single process (too costly to collect for all).

use serde::{Deserialize, Serialize};

use crate::meta::VersionInfo;

/// The integrity level of a process's token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Integrity {
    Untrusted,
    Low,
    Medium,
    MediumPlus,
    High,
    System,
    Protected,
}

impl Integrity {
    /// The name the level is told by.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Untrusted => "untrusted",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::MediumPlus => "mediumPlus",
            Self::High => "high",
            Self::System => "system",
            Self::Protected => "protected",
        }
    }
}

/// The machine a process's code runs as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Architecture {
    X64,
    X86,
    Arm64,
    Arm,
}

impl Architecture {
    /// The name the architecture is told by.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::X86 => "x86",
            Self::Arm64 => "arm64",
            Self::Arm => "arm",
        }
    }
}

/// A process's priority class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PriorityClass {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    Realtime,
}

impl PriorityClass {
    /// The name the class is told by.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BelowNormal => "belowNormal",
            Self::Normal => "normal",
            Self::AboveNormal => "aboveNormal",
            Self::High => "high",
            Self::Realtime => "realtime",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProcessDetails {
    pub pid: u32,
    /// False when the process could not be opened (usually needs admin).
    pub accessible: bool,
    pub command_line: Option<String>,
    pub user: Option<String>,
    pub integrity: Option<Integrity>,
    pub elevated: Option<bool>,
    pub architecture: Option<Architecture>,
    pub priority_class: Option<PriorityClass>,
    pub version: VersionInfo,
}

#[cfg(windows)]
mod native {
    use windows::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessCommandLineInformation,
    };
    use windows::Win32::Foundation::{FILETIME, HANDLE};
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, LookupAccountSidW, PSID,
        SID_NAME_USE, TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
        TOKEN_USER, TokenElevation, TokenIntegrityLevel, TokenUser,
    };
    use windows::Win32::System::SystemInformation::{
        IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, IMAGE_FILE_MACHINE_ARM64,
        IMAGE_FILE_MACHINE_ARMNT, IMAGE_FILE_MACHINE_I386, IMAGE_FILE_MACHINE_UNKNOWN,
    };
    use windows::Win32::System::Threading::{
        GetPriorityClass, GetProcessTimes, IsWow64Process2, OpenProcess, OpenProcessToken,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::{PCWSTR, PWSTR};

    use super::{Architecture, Integrity, PriorityClass, ProcessDetails};
    use crate::identity::{NtBirthTicks, ProcessBirthMs};
    use crate::meta::version_info;
    use crate::nt::{
        STATUS_BUFFER_OVERFLOW, STATUS_BUFFER_TOO_SMALL, STATUS_INFO_LENGTH_MISMATCH, UnicodeString,
    };
    use crate::util::{AlignedBuf, OwnedHandle, filetime_ticks, from_wide};

    pub fn query(pid: u32, path: Option<&str>) -> ProcessDetails {
        query_handle(
            pid,
            path,
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
                .ok()
                .map(OwnedHandle),
        )
    }

    /// Queries on-demand details for a specific `(pid, create_time)` instance,
    /// closing the PID-reuse window when `create_time` is known.
    pub fn query_instance(
        pid: u32,
        create_time: ProcessBirthMs,
        path: Option<&str>,
    ) -> ProcessDetails {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .ok()
            .map(OwnedHandle)
            .filter(|handle| {
                if !create_time.is_known() {
                    return true;
                }
                let (mut created, mut exited, mut kernel, mut user) = (
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                );
                unsafe {
                    GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user)
                }
                .is_ok()
                    && NtBirthTicks(filetime_ticks(created)).to_birth_ms() == create_time
            });
        query_handle(pid, path, handle)
    }

    fn query_handle(pid: u32, path: Option<&str>, handle: Option<OwnedHandle>) -> ProcessDetails {
        let mut d = ProcessDetails {
            pid,
            version: path.map(version_info).unwrap_or_default(),
            ..Default::default()
        };
        let Some(handle) = handle else {
            return d;
        };
        d.accessible = true;
        d.command_line = command_line(handle.0);
        d.architecture = architecture(handle.0);
        d.priority_class = priority_class(handle.0);

        let mut token = HANDLE::default();
        if unsafe { OpenProcessToken(handle.0, TOKEN_QUERY, &mut token) }.is_ok() {
            let token = OwnedHandle(token);
            d.user = token_user(token.0);
            d.integrity = token_integrity(token.0);
            d.elevated = token_elevated(token.0);
        }
        d
    }

    /// One process's executable path, on its own.
    pub fn image_path_of(pid: u32) -> Option<String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let handle = OwnedHandle(handle);
        let mut image = vec![0u16; 32768];
        let mut len = image.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                handle.0,
                PROCESS_NAME_WIN32,
                PWSTR(image.as_mut_ptr()),
                &mut len,
            )
        }
        .ok()?;
        Some(String::from_utf16_lossy(&image[..len as usize]))
    }

    pub(crate) fn command_line(process: HANDLE) -> Option<String> {
        let mut buf = AlignedBuf::with_capacity(1024);
        for _ in 0..3 {
            let mut needed = 0u32;
            let status = unsafe {
                NtQueryInformationProcess(
                    process,
                    ProcessCommandLineInformation,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut needed,
                )
            };
            match status.0 {
                STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_TOO_SMALL | STATUS_BUFFER_OVERFLOW => {
                    if needed > 128 * 1024 {
                        return None;
                    }
                    buf.grow_to(needed as usize + 16);
                }
                s if s < 0 => return None,
                _ => {
                    // The result is a UNICODE_STRING pointing into the same buffer.
                    let us = unsafe { &*(buf.as_ptr() as *const UnicodeString) };
                    let s = unsafe { us.to_string_lossy() };
                    return (!s.is_empty()).then_some(s);
                }
            }
        }
        None
    }

    pub(crate) fn architecture(process: HANDLE) -> Option<Architecture> {
        let mut proc_machine = IMAGE_FILE_MACHINE::default();
        let mut native_machine = IMAGE_FILE_MACHINE::default();
        unsafe { IsWow64Process2(process, &mut proc_machine, Some(&mut native_machine)) }.ok()?;
        let machine = if proc_machine == IMAGE_FILE_MACHINE_UNKNOWN {
            native_machine
        } else {
            proc_machine
        };
        Some(match machine {
            IMAGE_FILE_MACHINE_AMD64 => Architecture::X64,
            IMAGE_FILE_MACHINE_I386 => Architecture::X86,
            IMAGE_FILE_MACHINE_ARM64 => Architecture::Arm64,
            IMAGE_FILE_MACHINE_ARMNT => Architecture::Arm,
            _ => return None,
        })
    }

    /// Whether the process token is elevated; None when the token can't be read.
    pub(crate) fn elevated(process: HANDLE) -> Option<bool> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
        let token = OwnedHandle(token);
        token_elevated(token.0)
    }

    fn priority_class(process: HANDLE) -> Option<PriorityClass> {
        Some(match unsafe { GetPriorityClass(process) } {
            0x40 => PriorityClass::Idle,
            0x4000 => PriorityClass::BelowNormal,
            0x20 => PriorityClass::Normal,
            0x8000 => PriorityClass::AboveNormal,
            0x80 => PriorityClass::High,
            0x100 => PriorityClass::Realtime,
            _ => return None,
        })
    }

    fn token_info(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<AlignedBuf> {
        let mut len = 0u32;
        let _ = unsafe { GetTokenInformation(token, class, None, 0, &mut len) };
        if len == 0 {
            return None;
        }
        let mut buf = AlignedBuf::with_capacity(len as usize);
        unsafe { GetTokenInformation(token, class, Some(buf.as_mut_ptr()), len, &mut len) }.ok()?;
        Some(buf)
    }

    fn token_user(token: HANDLE) -> Option<String> {
        let buf = token_info(token, TokenUser)?;
        let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
        // The SID lives in the TokenUser buffer until the lookup finishes.
        let (name, domain) = unsafe { account_parts(user.User.Sid) }?;
        Some(if domain.is_empty() {
            name
        } else {
            format!(r"{domain}\{name}")
        })
    }

    /// # Safety
    /// `sid` must remain valid for the duration of the lookup.
    pub(crate) unsafe fn account_parts(sid: PSID) -> Option<(String, String)> {
        let mut name = [0u16; 256];
        let mut domain = [0u16; 256];
        let (mut name_len, mut domain_len) = (name.len() as u32, domain.len() as u32);
        let mut use_ = SID_NAME_USE::default();
        unsafe {
            LookupAccountSidW(
                PCWSTR::null(),
                sid,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                Some(PWSTR(domain.as_mut_ptr())),
                &mut domain_len,
                &mut use_,
            )
        }
        .ok()?;
        Some((from_wide(&name), from_wide(&domain)))
    }

    fn token_integrity(token: HANDLE) -> Option<Integrity> {
        let buf = token_info(token, TokenIntegrityLevel)?;
        let label = unsafe { &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL) };
        let sid = label.Label.Sid;
        let rid = unsafe {
            let count = *GetSidSubAuthorityCount(sid);
            if count == 0 {
                return None;
            }
            *GetSidSubAuthority(sid, count as u32 - 1)
        };
        Some(match rid {
            r if r < 0x1000 => Integrity::Untrusted,
            r if r < 0x2000 => Integrity::Low,
            r if r < 0x2100 => Integrity::Medium,
            r if r < 0x3000 => Integrity::MediumPlus,
            r if r < 0x4000 => Integrity::High,
            r if r < 0x5000 => Integrity::System,
            _ => Integrity::Protected,
        })
    }

    fn token_elevated(token: HANDLE) -> Option<bool> {
        let buf = token_info(token, TokenElevation)?;
        let e = unsafe { &*(buf.as_ptr() as *const TOKEN_ELEVATION) };
        Some(e.TokenIsElevated != 0)
    }
}

#[cfg(windows)]
pub use native::*;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{Architecture, Integrity, PriorityClass, ProcessDetails};

    #[test]
    fn a_level_is_told_by_the_name_it_goes_by() {
        for level in [
            Integrity::Untrusted,
            Integrity::Low,
            Integrity::Medium,
            Integrity::MediumPlus,
            Integrity::High,
            Integrity::System,
            Integrity::Protected,
        ] {
            assert_eq!(json!(level), level.as_str());
        }
        for architecture in [
            Architecture::X64,
            Architecture::X86,
            Architecture::Arm64,
            Architecture::Arm,
        ] {
            assert_eq!(json!(architecture), architecture.as_str());
        }
        for class in [
            PriorityClass::Idle,
            PriorityClass::BelowNormal,
            PriorityClass::Normal,
            PriorityClass::AboveNormal,
            PriorityClass::High,
            PriorityClass::Realtime,
        ] {
            assert_eq!(json!(class), class.as_str());
        }
    }

    #[test]
    fn details_are_read_back_as_they_were_told() {
        let details = ProcessDetails {
            pid: 7,
            accessible: true,
            integrity: Some(Integrity::MediumPlus),
            architecture: Some(Architecture::Arm64),
            priority_class: Some(PriorityClass::BelowNormal),
            ..ProcessDetails::default()
        };
        let told = json!(details);
        assert_eq!(told["integrity"], "mediumPlus");
        assert_eq!(told["architecture"], "arm64");
        assert_eq!(told["priorityClass"], "belowNormal");
        let read: ProcessDetails = serde_json::from_value(told.clone()).unwrap();
        assert_eq!(json!(read), told);
        // What is left out is unknown.
        let read: ProcessDetails = serde_json::from_value(json!({"pid": 7})).unwrap();
        assert_eq!(read.pid, 7);
        assert!(!read.accessible);
        assert!(read.integrity.is_none() && read.version.file_version.is_none());
        // A name no level goes by is not read as one.
        assert!(serde_json::from_value::<ProcessDetails>(json!({"integrity": "trusted"})).is_err());
    }
}
