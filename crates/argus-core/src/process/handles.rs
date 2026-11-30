#[cfg(windows)]
use windows::Win32::Foundation::{FILETIME, HANDLE};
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
pub(super) fn query_handle(pid: u32, create_time: NtBirthTicks) -> Option<OwnedHandle> {
    let handle =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }.ok()?;
    (NtBirthTicks(filetime_ticks(created)) == create_time).then_some(handle)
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
    .is_ok()
        && state.ControlMask & state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
}
