#[cfg(windows)]
use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, FILETIME, HANDLE};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    GetProcessInformation, GetProcessTimes, OpenProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessPowerThrottling,
};

#[cfg(windows)]
use crate::identity::NtBirthTicks;
#[cfg(windows)]
use crate::util::{OwnedHandle, filetime_ticks};

#[cfg(windows)]
pub(crate) fn query_handle(pid: u32, create_time: NtBirthTicks) -> Option<OwnedHandle> {
    open_instance(pid, create_time).ok()
}

/// Why [`open_instance`] returned no handle.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unopened {
    /// The instance has exited: no process has the PID, or another one does.
    Gone,
    /// Windows refused the open or the query; the PID may still be the
    /// instance's.
    Unchecked,
}

/// Opens the process instance that was born at `create_time`. While the
/// handle is held, the PID cannot pass to another process.
#[cfg(windows)]
pub(super) fn open_instance(pid: u32, create_time: NtBirthTicks) -> Result<OwnedHandle, Unopened> {
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(handle) => OwnedHandle(handle),
        Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Err(Unopened::Gone),
        Err(_) => return Err(Unopened::Unchecked),
    };
    check_instance(handle, create_time)
}

#[cfg(windows)]
fn check_instance(handle: OwnedHandle, create_time: NtBirthTicks) -> Result<OwnedHandle, Unopened> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
        .map_err(|_| Unopened::Unchecked)?;
    if NtBirthTicks(filetime_ticks(created)) == create_time {
        Ok(handle)
    } else {
        Err(Unopened::Gone)
    }
}

#[cfg(all(windows, test))]
#[test]
fn an_open_handle_without_access_to_process_times_is_unchecked() {
    use windows::Win32::System::Threading::PROCESS_SYNCHRONIZE;
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, std::process::id()) }.unwrap();
    assert!(matches!(
        check_instance(OwnedHandle(handle), NtBirthTicks(1)),
        Err(Unopened::Unchecked)
    ));
}

/// Whether efficiency mode is explicitly on (about 1 µs per process with a
/// cached handle).
/// `PROCESS_EXTENDED_BASIC_INFORMATION`, the extended form of
/// `ProcessBasicInformation` that `Size` selects.
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct ExtendedBasicInformation {
    size: usize,
    exit_status: i32,
    peb_base_address: usize,
    affinity_mask: usize,
    base_priority: i32,
    unique_process_id: usize,
    inherited_from_unique_process_id: usize,
    flags: u32,
}

#[cfg(all(windows, target_pointer_width = "64"))]
const _: () = assert!(size_of::<ExtendedBasicInformation>() == 64);

/// The `IsFrozen` bit of `PROCESS_EXTENDED_BASIC_INFORMATION::Flags`.
#[cfg(windows)]
const IS_FROZEN: u32 = 1 << 4;

/// Whether Windows froze the process (deep freeze), as Process Lifetime
/// Management does to packaged apps in the background. Its threads read as
/// suspended, yet `NtResumeProcess` does not thaw it: the freeze is not a
/// suspend count. Needs `PROCESS_QUERY_LIMITED_INFORMATION`; false when the
/// query fails.
#[cfg(windows)]
pub(crate) fn frozen(process: HANDLE) -> bool {
    let mut info = ExtendedBasicInformation {
        size: size_of::<ExtendedBasicInformation>(),
        ..Default::default()
    };
    let status = unsafe {
        windows::Wdk::System::Threading::NtQueryInformationProcess(
            process,
            windows::Wdk::System::Threading::PROCESSINFOCLASS(0),
            (&mut info as *mut ExtendedBasicInformation).cast(),
            size_of::<ExtendedBasicInformation>() as u32,
            std::ptr::null_mut(),
        )
    };
    status.0 >= 0 && info.flags & IS_FROZEN != 0
}

#[cfg(windows)]
pub(super) fn efficiency_mode(process: HANDLE) -> bool {
    query_efficiency(process).unwrap_or(false)
}

/// Verification must distinguish an unavailable reading from a disabled flag.
#[cfg(windows)]
pub(crate) fn query_efficiency(process: HANDLE) -> Option<bool> {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    unsafe {
        GetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&mut state as *mut PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }
    .ok()?;
    Some(state.ControlMask & state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0)
}
