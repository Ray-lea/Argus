//! Capacity recovery only, never authorization. Do not infer death from
//! elapsed time, an inspector snapshot, or lack of query permissions.
use argus_core::{NtBirthTicks, ProcessBirthMs};
use windows::Win32::{
    Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        ProcessStatus::K32EnumProcesses,
        Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        },
    },
};

fn complete_pids() -> Option<Vec<u32>> {
    let mut pids = vec![0u32; 65536];
    let capacity = size_of_val(pids.as_slice()) as u32;
    let mut bytes = 0;
    if !unsafe { K32EnumProcesses(pids.as_mut_ptr(), capacity, &mut bytes) }.as_bool()
        || bytes >= capacity
        || !bytes.is_multiple_of(4)
    {
        return None;
    }
    pids.truncate((bytes / 4) as usize);
    pids.contains(&std::process::id()).then_some(pids)
}

enum Observation {
    Exited,
    Running(ProcessBirthMs),
    Unverified,
}

/// A full store may encounter many handles in one process. Probe each PID
/// only once, and require independent corroboration for a missing PID.
pub(crate) fn ended() -> impl FnMut(u32, ProcessBirthMs) -> bool {
    let pids = std::cell::OnceCell::new();
    let mut seen = std::collections::HashMap::new();
    move |pid, birth| {
        if pid <= 4 || birth.0 <= 0 {
            return false;
        }
        let current = seen.entry(pid).or_insert_with(|| {
            let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
            let process = match unsafe { OpenProcess(access, false, pid) } {
                Ok(raw) => crate::util::Handle(raw),
                Err(error)
                    if error.code() == ERROR_INVALID_PARAMETER.to_hresult()
                        && pids
                            .get_or_init(complete_pids)
                            .as_ref()
                            .is_some_and(|p| !p.contains(&pid)) =>
                {
                    return Observation::Exited;
                }
                Err(_) => return Observation::Unverified,
            };
            match unsafe { WaitForSingleObject(process.0, 0) } {
                WAIT_OBJECT_0 => return Observation::Exited,
                WAIT_TIMEOUT => {}
                _ => return Observation::Unverified,
            }
            let (mut c, mut e, mut k, mut u) = Default::default();
            if unsafe { GetProcessTimes(process.0, &mut c, &mut e, &mut k, &mut u) }.is_err() {
                return Observation::Unverified;
            }
            let actual =
                NtBirthTicks((i64::from(c.dwHighDateTime) << 32) | i64::from(c.dwLowDateTime))
                    .to_birth_ms();
            if actual.0 > 0 {
                Observation::Running(actual)
            } else {
                Observation::Unverified
            }
        });
        match current {
            Observation::Exited => true,
            Observation::Running(actual) => *actual != birth,
            Observation::Unverified => false,
        }
    }
}

#[test]
fn retirement_keeps_live_and_unverified_births() {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut e, mut k, mut u) = Default::default();
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) }.unwrap();
    let birth = NtBirthTicks((i64::from(c.dwHighDateTime) << 32) | i64::from(c.dwLowDateTime))
        .to_birth_ms();
    let mut check = ended();
    let pid = std::process::id();
    assert!(!check(pid, birth));
    assert!(!check(pid, ProcessBirthMs(0)));
    assert!(!check(0, birth));
    assert!(check(pid, ProcessBirthMs(birth.0 - 1)));
}

#[test]
fn retirement_recognizes_a_signaled_owned_child() {
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::HANDLE;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    assert!(child.wait().unwrap().success());
    // Keep the process object pinned. This PID still resolves and its
    // creation time matches, but the process can no longer execute.
    let (mut c, mut e, mut k, mut u) = Default::default();
    unsafe {
        GetProcessTimes(
            HANDLE(child.as_raw_handle()),
            &mut c,
            &mut e,
            &mut k,
            &mut u,
        )
    }
    .unwrap();
    let birth = NtBirthTicks((i64::from(c.dwHighDateTime) << 32) | i64::from(c.dwLowDateTime))
        .to_birth_ms();
    assert!(ended()(child.id(), birth));
}
