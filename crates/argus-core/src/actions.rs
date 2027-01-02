//! Operations that change process state.

#[cfg(windows)]
use std::collections::{HashMap, HashSet};
#[cfg(windows)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessIoPriority};
#[cfg(windows)]
use windows::Win32::Foundation::{FILETIME, HANDLE, STATUS_ACCESS_DENIED};
#[cfg(windows)]
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcessId,
    GetPriorityClass, GetProcessTimes, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, IsProcessCritical,
    MEMORY_PRIORITY, MEMORY_PRIORITY_INFORMATION, NORMAL_PRIORITY_CLASS, OpenProcess,
    PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SUSPEND_RESUME,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, ProcessMemoryPriority, ProcessPowerThrottling,
    REALTIME_PRIORITY_CLASS, SetPriorityClass, SetProcessInformation, TerminateProcess,
    WaitForSingleObject,
};

#[cfg(windows)]
use crate::identity::{BirthTime, NtBirthTicks, ProcessBirthMs, UnixBirthMs};
#[cfg(windows)]
use crate::process::{
    core_map, io_priority, list_lineage, memory_priority, read_limits, set_affinity, set_sets,
};
#[cfg(windows)]
use crate::util::{OwnedHandle, filetime_ticks};

pub use crate::error::ActionError;
pub use crate::process::{CoreChange, CoreLimits, IoPriority, MemoryPriority, Processors};

/// Identity verification policy when opening a process handle.
#[cfg(windows)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum InstancePolicy {
    Verified(UnixBirthMs),
    KernelBoot,
}

#[cfg(windows)]
impl InstancePolicy {
    pub(crate) fn from_birth(birth: ProcessBirthMs) -> Result<Self, ActionError> {
        match birth.birth() {
            BirthTime::Pending => Err(ActionError::NotFound),
            BirthTime::KernelBoot => Ok(Self::KernelBoot),
            BirthTime::Verified(ms) => Ok(Self::Verified(ms)),
        }
    }

    fn matches(self, actual: ProcessBirthMs) -> bool {
        match self {
            Self::Verified(expected) => actual == ProcessBirthMs::from(expected),
            Self::KernelBoot => actual == ProcessBirthMs::KERNEL_BOOT,
        }
    }
}

/// Opens the process instance identified by `pid` + strictly positive `birth`
/// (Unix ms), always verifying `GetProcessTimes`.
#[cfg(windows)]
pub(crate) fn open_verified(
    pid: u32,
    birth: UnixBirthMs,
    access: PROCESS_ACCESS_RIGHTS,
) -> Result<OwnedHandle, ActionError> {
    open_with_policy(pid, InstancePolicy::Verified(birth), access)
}

/// Opens the process instance identified by `pid` + `policy`, always opening
/// `PROCESS_QUERY_LIMITED_INFORMATION` and calling `GetProcessTimes` so a
/// reused PID (including `KernelBoot`) is never acted on.
#[cfg(windows)]
pub(crate) fn open_with_policy(
    pid: u32,
    policy: InstancePolicy,
    access: PROCESS_ACCESS_RIGHTS,
) -> Result<OwnedHandle, ActionError> {
    open_with_policy_inner(pid, policy, access, false)
}

#[cfg(windows)]
fn open_with_policy_inner(
    pid: u32,
    policy: InstancePolicy,
    access: PROCESS_ACCESS_RIGHTS,
    quiet_denied: bool,
) -> Result<OwnedHandle, ActionError> {
    let handle = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .inspect_err(|error| {
            let code = error.code().0 as u32;
            let denied = code == windows::Win32::Foundation::ERROR_ACCESS_DENIED.0
                || code == windows::Win32::Foundation::E_ACCESSDENIED.0 as u32;
            if quiet_denied && denied {
                return;
            }
            crate::diagnostics::warn_with_detail(
                "process action OpenProcess",
                crate::diagnostics::code(code),
                format!(
                    "; pid={pid}; access=0x{:08x}",
                    (access | PROCESS_QUERY_LIMITED_INFORMATION).0
                ),
            )
        })?;
    let handle = OwnedHandle(handle);
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) }
        .inspect_err(|error| {
            crate::diagnostics::windows_failure("process action GetProcessTimes", error)
        })?;
    let created: FILETIME = created;
    let actual = NtBirthTicks(filetime_ticks(created)).to_birth_ms();
    if !policy.matches(actual) {
        return Err(ActionError::NotFound);
    }
    Ok(handle)
}

/// Terminates the process instance identified by `pid` + `create_time`.
#[cfg(windows)]
pub fn terminate(
    pid: u32,
    create_time: ProcessBirthMs,
    allow_critical: bool,
) -> Result<(), ActionError> {
    terminate_inner(pid, create_time, allow_critical, false)
}

/// Like [`terminate`], but suppresses `ERROR_ACCESS_DENIED` diagnostic warnings
/// for callers that will immediately escalate access-denied failures to the
/// privileged service.
#[cfg(windows)]
pub fn terminate_quiet_denied(
    pid: u32,
    create_time: ProcessBirthMs,
    allow_critical: bool,
) -> Result<(), ActionError> {
    terminate_inner(pid, create_time, allow_critical, true)
}

#[cfg(windows)]
fn terminate_inner(
    pid: u32,
    create_time: ProcessBirthMs,
    allow_critical: bool,
    quiet_denied: bool,
) -> Result<(), ActionError> {
    if pid == 0 || pid == 4 || pid == unsafe { GetCurrentProcessId() } {
        return Err(ActionError::Refused);
    }
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy_inner(pid, policy, PROCESS_TERMINATE, quiet_denied)?;
    permit_termination(criticality(&handle), allow_critical)?;
    unsafe { TerminateProcess(handle.0, 1) }?;
    Ok(())
}

/// Ends process instances (`pid`, `create_time`) and waits up to `wait` for
/// them to be gone; returns how many were ended. Each is raised to high
/// priority first: a process ended while starved of CPU (an idle-priority
/// WebView2 renderer on a busy machine, say) took half a minute to finish
/// exiting, keeping its files open all along; raised, about 0.1 s.
#[cfg(windows)]
pub fn end_and_wait(targets: &[(u32, ProcessBirthMs)], wait: Duration) -> usize {
    let me = unsafe { GetCurrentProcessId() };
    let access = PROCESS_TERMINATE | PROCESS_SET_INFORMATION | PROCESS_SYNCHRONIZE;
    let ended: Vec<OwnedHandle> = targets
        .iter()
        .filter(|&&(pid, _)| pid != 0 && pid != 4 && pid != me)
        .filter_map(|&(pid, create_time)| {
            let policy = InstancePolicy::from_birth(create_time).ok()?;
            let handle = open_with_policy(pid, policy, access).ok()?;
            permit_termination(criticality(&handle), false).ok()?;
            let _ = unsafe { SetPriorityClass(handle.0, HIGH_PRIORITY_CLASS) };
            unsafe { TerminateProcess(handle.0, 1) }.ok()?;
            Some(handle)
        })
        .collect();
    let deadline = Instant::now() + wait;
    for handle in &ended {
        let left = deadline.saturating_duration_since(Instant::now());
        let ms = left.as_millis().min(u32::MAX as u128 - 1) as u32;
        unsafe { WaitForSingleObject(handle.0, ms) };
    }
    ended.len()
}

/// Query the same instance handle used for termination. IsProcessCritical
/// requires only QUERY_LIMITED_INFORMATION, which open_instance already has.
/// A denied or failed check is distinct from a successful negative answer.
#[cfg(windows)]
pub(crate) fn criticality(handle: &OwnedHandle) -> Result<bool, ActionError> {
    let mut critical = windows::core::BOOL::default();
    unsafe { IsProcessCritical(handle.0, &mut critical) }
        .inspect_err(|error| {
            crate::diagnostics::windows_failure("process action IsProcessCritical", error)
        })
        .map_err(|_| ActionError::CriticalityUnknown)?;
    Ok(critical.as_bool())
}

#[cfg(windows)]
fn permit_termination(critical: Result<bool, ActionError>, allow: bool) -> Result<(), ActionError> {
    match critical? {
        true if !allow => Err(ActionError::Critical),
        _ => Ok(()),
    }
}

/// A process priority class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    Realtime,
}

#[cfg(windows)]
impl Priority {
    fn class(self) -> PROCESS_CREATION_FLAGS {
        match self {
            Priority::Idle => IDLE_PRIORITY_CLASS,
            Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
            Priority::Normal => NORMAL_PRIORITY_CLASS,
            Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
            Priority::High => HIGH_PRIORITY_CLASS,
            Priority::Realtime => REALTIME_PRIORITY_CLASS,
        }
    }

    fn from_class(class: u32) -> Option<Self> {
        [
            Priority::Idle,
            Priority::BelowNormal,
            Priority::Normal,
            Priority::AboveNormal,
            Priority::High,
            Priority::Realtime,
        ]
        .into_iter()
        .find(|p| p.class().0 == class)
    }
}

/// Sets the priority class of a process instance and returns the class it
/// ended up with: without the privilege to raise base priority (elevation),
/// Windows quietly turns "realtime" into "high".
#[cfg(windows)]
pub fn set_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    priority: Priority,
) -> Result<Priority, ActionError> {
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
    unsafe { SetPriorityClass(handle.0, priority.class()) }?;
    Ok(Priority::from_class(unsafe { GetPriorityClass(handle.0) }).unwrap_or(priority))
}

/// Sets the I/O priority of a process instance and returns the one it ended
/// up with.
#[cfg(windows)]
pub fn set_io_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    priority: IoPriority,
) -> Result<IoPriority, ActionError> {
    if !priority.settable() {
        return Err(ActionError::Refused);
    }
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
    let hint = priority.hint();
    let status = unsafe {
        crate::nt::NtSetInformationProcess(
            handle.0,
            ProcessIoPriority,
            (&hint as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    if status == STATUS_ACCESS_DENIED {
        return Err(ActionError::AccessDenied);
    }
    status.ok()?;
    Ok(io_priority(handle.0).unwrap_or(priority))
}

/// Sets the memory priority of a process instance and returns the one it
/// ended up with.
#[cfg(windows)]
pub fn set_memory_priority(
    pid: u32,
    create_time: ProcessBirthMs,
    priority: MemoryPriority,
) -> Result<MemoryPriority, ActionError> {
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
    let info = MEMORY_PRIORITY_INFORMATION {
        MemoryPriority: MEMORY_PRIORITY(priority.level()),
    };
    unsafe {
        SetProcessInformation(
            handle.0,
            ProcessMemoryPriority,
            (&info as *const MEMORY_PRIORITY_INFORMATION).cast(),
            size_of::<MEMORY_PRIORITY_INFORMATION>() as u32,
        )
    }?;
    Ok(memory_priority(handle.0).unwrap_or(priority))
}

/// Changes the processors a process instance is kept to and returns what it
/// ended up with, which can differ from what was asked: inside a job that
/// limits the affinity, Windows reports success and changes nothing. Refused
/// for processors the system does not have.
#[cfg(windows)]
pub fn set_cores(
    pid: u32,
    create_time: ProcessBirthMs,
    change: &CoreChange,
) -> Result<CoreLimits, ActionError> {
    use windows::Win32::System::Threading::PROCESS_SET_LIMITED_INFORMATION;
    if !change.acceptable() {
        return Err(ActionError::Refused);
    }
    let map = core_map().ok_or(ActionError::Failed)?;
    if ![&change.sets, &change.affinity]
        .into_iter()
        .flatten()
        .all(|processors| map.has(processors))
    {
        return Err(ActionError::Refused);
    }
    let mut access = PROCESS_ACCESS_RIGHTS::default();
    if change.sets.is_some() {
        access |= PROCESS_SET_LIMITED_INFORMATION;
    }
    if change.affinity.is_some() {
        access |= PROCESS_SET_INFORMATION;
    }
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy(pid, policy, access)?;
    if let Some(affinity) = &change.affinity {
        set_affinity(handle.0, &map, affinity)?;
    }
    if let Some(sets) = &change.sets {
        set_sets(handle.0, &map, sets)?;
    }
    read_limits(handle.0, &map).ok_or(ActionError::Failed)
}

/// Read only the requested fields through one identity-checked, query-only
/// handle. Do not request elevation or substitute the requested value on error.
#[cfg(windows)]
pub fn observe_rule(
    pid: u32,
    created: ProcessBirthMs,
    expected: &crate::rules::RuleActions,
) -> Result<crate::rules::Reading, ActionError> {
    let birth = UnixBirthMs::try_from(created).map_err(|_| ActionError::NotFound)?;
    let handle = open_with_policy_inner(
        pid,
        InstancePolicy::Verified(birth),
        PROCESS_QUERY_LIMITED_INFORMATION,
        true,
    )?;
    let h = handle.0;
    Ok(crate::rules::Reading {
        values: crate::rules::PowerValues {
            priority: expected
                .priority
                .and_then(|_| Priority::from_class(unsafe { GetPriorityClass(h) })),
            efficiency: expected
                .efficiency
                .and_then(|_| crate::process::query_efficiency(h)),
            io_priority: expected.io_priority.and_then(|_| io_priority(h)),
            memory_priority: expected.memory_priority.and_then(|_| memory_priority(h)),
        },
        limits: expected
            .cores
            .as_ref()
            .and_then(|_| read_limits(h, core_map()?.as_ref())),
    })
}

/// Temporary rules only touch verified, non-critical process instances.
#[cfg(windows)]
pub fn temporary_cores(
    pid: u32,
    created: ProcessBirthMs,
    change: Option<&CoreChange>,
) -> Result<CoreLimits, ActionError> {
    let birth = UnixBirthMs::try_from(created).map_err(|_| ActionError::NotFound)?;
    let handle = open_verified(pid, birth, PROCESS_QUERY_LIMITED_INFORMATION)?;
    if criticality(&handle)? {
        return Err(ActionError::Refused);
    }
    if let Some(change) = change {
        return set_cores(pid, created, change);
    }
    let map = core_map().ok_or(ActionError::Failed)?;
    read_limits(handle.0, &map).ok_or(ActionError::Failed)
}

/// Turns efficiency mode on or off the way Task Manager does: EcoQoS (the
/// scheduler prefers efficient cores and low clocks) plus the idle priority
/// class; turning it off hands QoS back to Windows and restores normal
/// priority if it is still idle.
#[cfg(windows)]
pub fn set_efficiency_mode(
    pid: u32,
    create_time: ProcessBirthMs,
    on: bool,
) -> Result<(), ActionError> {
    let policy = InstancePolicy::from_birth(create_time)?;
    let handle = open_with_policy(pid, policy, PROCESS_SET_INFORMATION)?;
    let mask = if on {
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED
    } else {
        0
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: mask,
        StateMask: mask,
    };
    unsafe {
        SetProcessInformation(
            handle.0,
            ProcessPowerThrottling,
            (&state as *const PROCESS_POWER_THROTTLING_STATE).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    }?;
    if on {
        unsafe { SetPriorityClass(handle.0, IDLE_PRIORITY_CLASS) }?;
    } else if unsafe { GetPriorityClass(handle.0) } == IDLE_PRIORITY_CLASS.0 {
        unsafe { SetPriorityClass(handle.0, NORMAL_PRIORITY_CLASS) }?;
    }
    Ok(())
}

/// How long a suspend or resume waits for the live thread states to show it:
/// the native calls return before every thread has stopped or started again,
/// and the refresh that follows an action would read the old state.
#[cfg(windows)]
const SETTLE: Duration = Duration::from_millis(250);

/// Image names whose stall cannot be undone from Argus, though Windows does
/// not mark them critical: the Desktop Window Manager (the whole screen,
/// Argus's window included, stops updating) and Argus's own privileged
/// service (`argus-service.exe`), which every Argus waits on.
#[cfg(windows)]
pub(crate) fn essential_image(name: &str) -> bool {
    ["dwm.exe", "argus-service.exe"]
        .iter()
        .any(|image| name.eq_ignore_ascii_case(image))
}

/// The file name of the process's image, from a handle with limited query rights.
#[cfg(windows)]
pub(crate) fn image_name(
    handle: windows::Win32::Foundation::HANDLE,
) -> Result<String, ActionError> {
    use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }?;
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    Ok(path.rsplit('\\').next().unwrap_or_default().to_owned())
}

#[cfg(windows)]
fn require_suspendable(handle: windows::Win32::Foundation::HANDLE) -> Result<(), ActionError> {
    // Query the already verified instance with limited query rights. A failed
    // query must stop the operation before any suspension.
    let mut critical = windows::core::BOOL::default();
    unsafe { windows::Win32::System::Threading::IsProcessCritical(handle, &mut critical) }?;
    if critical.as_bool() {
        return Err(ActionError::Critical);
    }
    if essential_image(&image_name(handle)?) {
        return Err(ActionError::Refused);
    }
    Ok(())
}

#[cfg(windows)]
fn process_exited(handle: HANDLE) -> bool {
    #[repr(C)]
    #[derive(Default)]
    struct BasicInformation {
        exit_status: i32,
        peb: usize,
        affinity_mask: usize,
        base_priority: i32,
        id: usize,
        parent: usize,
    }
    const STATUS_PENDING: i32 = 259;
    let mut info = BasicInformation::default();
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            windows::Wdk::System::Threading::ProcessBasicInformation,
            (&raw mut info).cast(),
            size_of::<BasicInformation>() as u32,
            std::ptr::null_mut(),
        )
    };
    status.is_ok() && info.exit_status != STATUS_PENDING
}

/// Waits up to `SETTLE` for the instance's suspension to satisfy the target
/// `suspend` state; an exited process (checked in O(1) via `ProcessBasicInformation`
/// or absent from the process list) settles immediately.
#[cfg(windows)]
fn settles(handle: HANDLE, pid: u32, birth: UnixBirthMs, suspend: bool) -> bool {
    use crate::process::Suspension;
    const BACKOFF_MS: [u64; 5] = [2, 4, 8, 12, 15];
    let done = |state: Option<Suspension>| {
        if suspend {
            matches!(state, None | Some(Suspension::All))
        } else {
            state != Some(Suspension::All)
        }
    };
    let start = Instant::now();
    let mut step = 0usize;
    loop {
        let delay_ms = BACKOFF_MS[step.min(BACKOFF_MS.len() - 1)];
        let remaining = SETTLE.saturating_sub(start.elapsed());
        if !remaining.is_zero() {
            std::thread::sleep(Duration::from_millis(delay_ms).min(remaining));
        }
        step = step.saturating_add(1);
        if process_exited(handle) {
            return true;
        }
        if crate::process::suspension(pid, birth).is_ok_and(done) {
            return true;
        }
        if start.elapsed() >= SETTLE {
            return false;
        }
    }
}

/// Suspends or resumes every thread of a process instance, the way Resource
/// Monitor's "Suspend process" does. Suspending is refused for the System
/// process, Argus itself, critical processes, whose stall hangs Windows, and
/// the images `essential_image` names. Processes Windows froze are left to
/// Windows in both directions: resuming does not thaw them.
///
/// Each native call moves every thread's suspend count by one, so a resume
/// undoes exactly one suspend: threads the program or a debugger suspended
/// on purpose stay suspended. A fully suspended process is not suspended
/// again, so suspending twice never needs two resumes. When another tool
/// suspended the process more than once, it stays suspended after a resume
/// (`StillSuspended`) and each further resume takes one more off.
#[cfg(windows)]
pub fn set_suspended(
    pid: u32,
    create_time: ProcessBirthMs,
    suspend: bool,
) -> Result<(), ActionError> {
    use crate::process::{Suspension, suspension};
    if pid == 0 || pid == 4 || pid == unsafe { GetCurrentProcessId() } {
        return Err(ActionError::Refused);
    }
    let BirthTime::Verified(birth) = create_time.birth() else {
        return Err(ActionError::NotFound);
    };
    let handle = open_verified(pid, birth, PROCESS_SUSPEND_RESUME)?;
    if crate::process::frozen(handle.0) {
        return Err(ActionError::Refused);
    }
    // The check before suspending and the polls confirming the new state read
    // the process list one after another: size its buffer once for them.
    let _queries = crate::nt::ProcessQueries::hold();
    let check = |status: windows::Win32::Foundation::NTSTATUS| {
        if status == STATUS_ACCESS_DENIED {
            return Err(ActionError::AccessDenied);
        }
        Ok(status.ok()?)
    };
    if suspend {
        require_suspendable(handle.0)?;
        // An unreadable state suspends anyway: skipping would leave the
        // process running unasked.
        if suspension(pid, birth) == Ok(Some(Suspension::All)) {
            return Ok(());
        }
        check(unsafe { crate::nt::NtSuspendProcess(handle.0) })?;
        // Best effort: the suspension holds either way, only the next
        // refresh might still list the process as running.
        settles(handle.0, pid, birth, true);
        return Ok(());
    }
    // A stale Resume must not wake threads the program kept suspended.
    match suspension(pid, birth) {
        Ok(Some(Suspension::All)) => {}
        Ok(_) => return Ok(()),
        Err(_) => return Err(ActionError::StillSuspended),
    }
    check(unsafe { crate::nt::NtResumeProcess(handle.0) })?;
    // Running, partly suspended by its own choice, or gone: resumed. Still
    // fully suspended, or unreadable throughout: not confirmed.
    if settles(handle.0, pid, birth, false) {
        Ok(())
    } else {
        Err(ActionError::StillSuspended)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TreeKillReport {
    pub terminated: u32,
    pub failed: u32,
    pub criticality_unknown: u32,
    /// A descendant was denied while the privileged service needs an update,
    /// so the UI offers it. The count alone would lose that; a denied root
    /// fails the whole call with the error.
    pub service_outdated: bool,
}

#[cfg(windows)]
impl TreeKillReport {
    /// Counts how ending one descendant went.
    fn note_outcome(&mut self, ok: bool, criticality_unknown: bool, service_outdated: bool) {
        if ok {
            self.terminated += 1;
        } else {
            self.failed += 1;
            self.criticality_unknown += u32::from(criticality_unknown);
            self.service_outdated |= service_outdated;
        }
    }
}

/// Collects the lineage subtree rooted at `seeds` in DFS pre-order without
/// revisiting any `(pid, create_time)` instance (guarding against same-ms PPID
/// cycles and PID reuse across fork-bomb sweeps), including orphaned children
/// whose parent seed already exited or was killed in an earlier sweep.
#[cfg(windows)]
fn collect_tree_order(
    procs: &[(u32, u32, ProcessBirthMs)],
    seeds: &[(u32, ProcessBirthMs)],
    visited: &mut HashSet<(u32, ProcessBirthMs)>,
) -> Vec<(u32, ProcessBirthMs)> {
    let mut children: HashMap<u32, Vec<(u32, ProcessBirthMs)>> = HashMap::new();
    let created: HashMap<u32, ProcessBirthMs> = procs.iter().map(|&(p, _, c)| (p, c)).collect();
    let mut seed_births: HashMap<u32, ProcessBirthMs> = HashMap::with_capacity(seeds.len());
    for &(seed_pid, seed_created) in seeds {
        if seed_created.is_known() {
            seed_births
                .entry(seed_pid)
                .and_modify(|existing| {
                    if seed_created < *existing {
                        *existing = seed_created;
                    }
                })
                .or_insert(seed_created);
        }
    }
    for &(p, parent, c) in procs {
        if !c.is_known() || p == parent {
            continue;
        }
        // A child must start at or after its parent; otherwise the parent PID
        // was reused. Also recognize orphaned children of an already-ended seed
        // whose PID is either gone or recycled by a younger process.
        let live_match = created
            .get(&parent)
            .is_some_and(|&pc| pc.is_known() && pc <= c);
        let dead_seed_match = seed_births.get(&parent).is_some_and(|&sc| {
            sc <= c
                && created
                    .get(&parent)
                    .is_none_or(|&live| live == sc || live > c)
        });
        if live_match || dead_seed_match {
            children.entry(parent).or_default().push((p, c));
        }
    }

    let mut order = Vec::new();
    let mut stack: Vec<(u32, ProcessBirthMs)> = Vec::new();
    for &(seed_pid, seed_created) in seeds {
        if !seed_created.is_known() {
            continue;
        }
        if let Some(kids) = children.get(&seed_pid) {
            for &(kid_pid, kid_created) in kids {
                if seed_created <= kid_created
                    && created
                        .get(&seed_pid)
                        .is_none_or(|&live| live == seed_created || live > kid_created)
                {
                    stack.push((kid_pid, kid_created));
                }
            }
        }
    }
    while let Some((p, c)) = stack.pop() {
        if !visited.insert((p, c)) {
            continue;
        }
        order.push((p, c));
        if let Some(kids) = children.get(&p) {
            stack.extend(kids.iter().copied());
        }
    }
    order
}

/// RAII guard that resumes a locally suspended process if dropped before
/// termination succeeds (including on panic unwind).
#[cfg(windows)]
struct SuspendGuard(Option<OwnedHandle>);

#[cfg(windows)]
impl SuspendGuard {
    fn disarm(&mut self) {
        self.0.take();
    }
}

#[cfg(windows)]
impl Drop for SuspendGuard {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            let _ = unsafe { crate::nt::NtResumeProcess(handle.0) };
        }
    }
}

/// Best-effort local suspend of a target about to be terminated so an active
/// fork bomb stops spawning children while its tree is swept.
#[cfg(windows)]
fn try_suspend_for_tree_kill(pid: u32, create_time: ProcessBirthMs) -> Option<SuspendGuard> {
    if pid == 0 || pid == 4 || pid == unsafe { GetCurrentProcessId() } {
        return None;
    }
    let BirthTime::Verified(birth) = create_time.birth() else {
        return None;
    };
    let handle = open_with_policy_inner(
        pid,
        InstancePolicy::Verified(birth),
        PROCESS_SUSPEND_RESUME,
        true,
    )
    .ok()?;
    if crate::process::frozen(handle.0) || require_suspendable(handle.0).is_err() {
        return None;
    }
    if unsafe { crate::nt::NtSuspendProcess(handle.0) }.is_ok() {
        Some(SuspendGuard(Some(handle)))
    } else {
        None
    }
}

/// Terminates a process and all of its descendants, deepest first.
/// Enumerates locally while allowing the host to route individual operations
/// through its privileged service. Every target retains its creation time.
/// Best-effort suspends the root and newly discovered descendants and sweeps
/// across bounded passes so an active fork bomb cannot escape mid-traversal.
#[cfg(windows)]
pub fn terminate_tree_with<E: From<ActionError>>(
    pid: u32,
    create_time: ProcessBirthMs,
    mut terminate_one: impl FnMut(u32, ProcessBirthMs) -> Result<(), E>,
    classify_error: impl Fn(&E) -> (bool, bool),
) -> Result<TreeKillReport, E> {
    const MAX_SWEEPS: usize = 4;

    if create_time.is_pending() {
        return Err(ActionError::NotFound.into());
    }
    let initial = list_lineage();
    if !initial
        .iter()
        .any(|&(p, _, c)| p == pid && c == create_time)
    {
        return Err(ActionError::NotFound.into());
    }

    // Halt spawning at the root first; RAII resumes automatically if root kill fails or unwinds.
    let mut root_suspended = try_suspend_for_tree_kill(pid, create_time);
    let mut visited = HashSet::from([(pid, create_time)]);
    let mut parents = vec![(pid, create_time)];
    let mut report = TreeKillReport::default();

    for sweep in 0..MAX_SWEEPS {
        let procs = if sweep == 0 && root_suspended.is_none() {
            initial.clone()
        } else {
            list_lineage()
        };
        let newly_found = collect_tree_order(&procs, &parents, &mut visited);
        if newly_found.is_empty() {
            break;
        }
        // Suspend discovered descendants top-down before terminating leaves-first
        // so intermediate nodes stop spawning while their children are ended.
        let mut suspended: HashMap<(u32, ProcessBirthMs), SuspendGuard> = HashMap::new();
        for &(p, c) in &newly_found {
            if let Some(guard) = try_suspend_for_tree_kill(p, c) {
                suspended.insert((p, c), guard);
            }
        }
        parents.extend(newly_found.iter().copied());
        for (p, c) in newly_found.into_iter().rev() {
            match terminate_one(p, c) {
                Ok(()) => {
                    if let Some(mut guard) = suspended.remove(&(p, c)) {
                        guard.disarm();
                    }
                    report.note_outcome(true, false, false);
                }
                Err(err) => {
                    // Dropping the guard resumes the process immediately.
                    suspended.remove(&(p, c));
                    let (criticality_unknown, service_outdated) = classify_error(&err);
                    report.note_outcome(false, criticality_unknown, service_outdated);
                }
            }
        }
    }

    match terminate_one(pid, create_time) {
        Ok(()) => {
            if let Some(guard) = root_suspended.as_mut() {
                guard.disarm();
            }
            report.terminated += 1;
            Ok(report)
        }
        Err(err) => Err(err),
    }
}

#[cfg(all(test, windows))]
pub(crate) mod tests {
    /// Waits up to two seconds for the suspend APCs to reach every thread.
    fn settles(pid: u32, created: crate::identity::UnixBirthMs, want: bool) -> bool {
        use crate::process::{Suspension, suspension};
        let want = if want {
            Suspension::All
        } else {
            Suspension::None
        };
        (0..40).any(|_| {
            let now = suspension(pid, created) == Ok(Some(want));
            if !now {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            now
        })
    }

    /// Ends the child however the test ends: `Child` doesn't on drop, and a
    /// suspended one would never finish on its own.
    pub(crate) struct KillOnDrop(std::process::Child);

    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Wait for the first loopback reply before manipulating the child's
    /// threads. A suspend during startup can miss newly created threads.
    pub(crate) fn idle_child() -> (KillOnDrop, u32, super::ProcessBirthMs) {
        use std::io::{BufRead, BufReader};
        use std::os::windows::process::CommandExt;
        let mut child = KillOnDrop(
            std::process::Command::new("ping")
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::piped())
                .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
                .spawn()
                .unwrap(),
        );
        // Count nonempty lines (heading and reply), independent of the
        // console code page. Leave the pipe open for the rest of the test.
        let mut output = BufReader::new(child.0.stdout.as_mut().unwrap());
        let mut line = Vec::new();
        let mut lines = 0;
        while lines < 2 {
            line.clear();
            assert_ne!(output.read_until(b'\n', &mut line).unwrap(), 0);
            if !line.trim_ascii().is_empty() {
                lines += 1;
            }
        }
        let pid = child.0.id();
        let created = crate::process::list_lineage()
            .into_iter()
            .find(|&(p, ..)| p == pid)
            .unwrap()
            .2;
        (child, pid, created)
    }

    /// The first and the last logical processor, apart where there are two.
    fn two_processors() -> Option<[super::Processors; 2]> {
        let threads = crate::hardware::cpu_info().threads;
        let one =
            |t: &crate::hardware::CpuThread| super::Processors::from_iter([(t.group, t.processor)]);
        (threads.len() > 1).then(|| [one(threads.first().unwrap()), one(threads.last().unwrap())])
    }

    #[test]
    fn cores_are_set_on_the_instance_by_either_means_and_read_back() {
        use super::{ActionError, CoreChange, CoreLimits, Processors, set_cores};
        let Some([first, last]) = two_processors() else {
            return;
        };
        let (_child, pid, created) = idle_child();
        let sets = |processors: &Processors| CoreChange {
            sets: Some(processors.clone()),
            affinity: None,
        };
        let affinity = |processors: &Processors| CoreChange {
            sets: None,
            affinity: Some(processors.clone()),
        };
        let free = Processors::default();
        // What runs the tests may keep its children to some processors: only
        // what is changed here is known.
        let limits = set_cores(pid, created, &sets(&last)).unwrap();
        assert_eq!(limits.sets, last);
        // Each means is changed alone, and both at once.
        let limits = set_cores(pid, created, &affinity(&last)).unwrap();
        assert_eq!((&limits.sets, &limits.affinity), (&last, &last));
        let limits = set_cores(pid, created, &sets(&free)).unwrap();
        assert_eq!((&limits.sets, &limits.affinity), (&free, &last));
        let both = CoreChange {
            sets: Some(last.clone()),
            affinity: Some(first.clone()),
        };
        let limits = set_cores(pid, created, &both).unwrap();
        assert!(both.fulfilled_by(&limits), "{limits:?}");
        let lifted = CoreChange {
            sets: Some(free.clone()),
            affinity: Some(free.clone()),
        };
        let limits = set_cores(pid, created, &lifted).unwrap();
        let groups = crate::hardware::cpu_info().threads.last().unwrap().group;
        if groups == 0 {
            assert_eq!(limits, CoreLimits::default());
        } else {
            // Where Windows has no way back to the other groups, it says so.
            assert_eq!(limits.sets, free);
            assert!(limits.affinity.groups().count() <= 1);
        }

        // Another instance under the same PID is never touched.
        let other = super::ProcessBirthMs::from_raw(created.raw() + 1);
        assert_eq!(
            set_cores(pid, other, &sets(&last)),
            Err(ActionError::NotFound)
        );
        // Windows would take these without a word, or not at all.
        for refused in [
            CoreChange::default(),
            sets(&Processors::of_group(63, 1)),
            affinity(&Processors::of_group(63, 1)),
        ] {
            assert_eq!(set_cores(pid, created, &refused), Err(ActionError::Refused));
        }
    }

    /// Lifting a limit nothing has set must not leave one behind: a process
    /// running in every processor group would be confined to a single one.
    #[test]
    fn lifting_an_affinity_that_limits_nothing_changes_nothing() {
        use super::{CoreChange, Processors, set_cores};
        let (_child, pid, created) = idle_child();
        let policy = super::InstancePolicy::from_birth(created).unwrap();
        let handle =
            super::open_with_policy(pid, policy, super::PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        let before = super::read_limits(handle.0, &super::core_map().unwrap()).unwrap();
        let change = CoreChange {
            sets: None,
            affinity: Some(Processors::default()),
        };
        let limits = set_cores(pid, created, &change).unwrap();
        if before.affinity.is_empty() {
            assert_eq!(limits, before);
        }
    }

    #[test]
    fn a_job_that_limits_the_affinity_shows_in_what_is_read_back() {
        use super::{CoreChange, set_cores};
        use crate::util::OwnedHandle;
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_AFFINITY,
            JOBOBJECT_BASIC_LIMIT_INFORMATION, JobObjectBasicLimitInformation,
            SetInformationJobObject,
        };
        let Some([first, last]) = two_processors() else {
            return;
        };
        // A job names no group: of a machine with several, it is the
        // process's own, which is not known here.
        let (Some((0, first_mask)), Some((0, _))) = (first.groups().next(), last.groups().next())
        else {
            return;
        };
        let (child, pid, created) = idle_child();
        let job = OwnedHandle(unsafe { CreateJobObjectW(None, None) }.unwrap());
        let limit = JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_AFFINITY,
            Affinity: first_mask as usize,
            ..Default::default()
        };
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectBasicLimitInformation,
                (&limit as *const JOBOBJECT_BASIC_LIMIT_INFORMATION).cast(),
                size_of::<JOBOBJECT_BASIC_LIMIT_INFORMATION>() as u32,
            )
            .unwrap();
            AssignProcessToJobObject(job.0, HANDLE(child.0.as_raw_handle())).unwrap();
        }
        let change = CoreChange {
            sets: None,
            affinity: Some(last),
        };
        // Refused outright would be as good; success must not hide it.
        if let Ok(limits) = set_cores(pid, created, &change) {
            assert_eq!(limits.affinity, first);
            assert!(!change.fulfilled_by(&limits));
        }
    }

    #[test]
    fn io_and_memory_priorities_are_set_on_the_instance_and_read_back() {
        use super::{IoPriority, MemoryPriority};
        let (_child, pid, created) = idle_child();
        let policy = super::InstancePolicy::from_birth(created).unwrap();
        let handle =
            super::open_with_policy(pid, policy, super::PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        // The child inherits its levels from whatever runs the tests (a CI
        // runner starts it at low I/O priority), so only readability is given.
        assert!(super::io_priority(handle.0).is_some());
        assert!(super::memory_priority(handle.0).is_some());
        for priority in [IoPriority::VeryLow, IoPriority::Low, IoPriority::Normal] {
            assert_eq!(
                super::set_io_priority(pid, created, priority).unwrap(),
                priority
            );
            assert_eq!(super::io_priority(handle.0), Some(priority));
        }
        for priority in [IoPriority::High, IoPriority::Critical] {
            assert!(matches!(
                super::set_io_priority(pid, created, priority),
                Err(super::ActionError::Refused)
            ));
        }
        for priority in [
            MemoryPriority::VeryLow,
            MemoryPriority::Low,
            MemoryPriority::Medium,
            MemoryPriority::BelowNormal,
            MemoryPriority::Normal,
        ] {
            assert_eq!(
                super::set_memory_priority(pid, created, priority).unwrap(),
                priority
            );
            assert_eq!(super::memory_priority(handle.0), Some(priority));
        }
        // Another instance under the same PID is never touched.
        let wrong = ProcessBirthMs::from_raw(created.raw() + 1);
        assert!(matches!(
            super::set_io_priority(pid, wrong, IoPriority::Low),
            Err(super::ActionError::NotFound)
        ));
        assert!(matches!(
            super::set_memory_priority(pid, wrong, MemoryPriority::Low),
            Err(super::ActionError::NotFound)
        ));
    }

    #[test]
    fn a_resume_undoes_one_suspend_and_keeps_the_programs_own() {
        let (_child, pid, created) = idle_child();
        let birth = UnixBirthMs::try_from(created).unwrap();
        for stale in [
            ProcessBirthMs::KERNEL_BOOT,
            ProcessBirthMs::PENDING,
            ProcessBirthMs::from_raw(created.raw() + 1),
        ] {
            assert!(matches!(
                super::set_suspended(pid, stale, true),
                Err(super::ActionError::NotFound)
            ));
        }
        // A running process is not frozen, and a suspended one only suspended.
        let handle = super::open_verified(pid, birth, super::PROCESS_SUSPEND_RESUME).unwrap();
        assert!(!crate::process::frozen(handle.0));
        super::set_suspended(pid, created, true).unwrap();
        // The call returns once the threads show it.
        assert_eq!(
            crate::process::suspension(pid, birth).unwrap(),
            Some(crate::process::Suspension::All)
        );
        assert!(!crate::process::frozen(handle.0));
        // Suspending an already suspended process leaves its count alone, so
        // one resume undoes both calls.
        super::set_suspended(pid, created, true).unwrap();
        super::set_suspended(pid, created, false).unwrap();
        assert!(settles(pid, birth, false));

        // Another tool's extra suspend survives one resume, and the next one clears it.
        super::set_suspended(pid, created, true).unwrap();
        assert!(unsafe { crate::nt::NtSuspendProcess(handle.0) }.is_ok());
        assert!(matches!(
            super::set_suspended(pid, created, false),
            Err(super::ActionError::StillSuspended)
        ));
        super::set_suspended(pid, created, false).unwrap();
        assert!(settles(pid, birth, false));

        // A thread the program suspended itself stays suspended after a
        // suspend and resume, while the rest run again.
        let mut buf = crate::util::AlignedBuf::with_capacity(512 * 1024);
        crate::nt::query_system_information(
            windows::Wdk::System::SystemInformation::SystemProcessInformation,
            &mut buf,
        )
        .unwrap();
        let threads: Vec<u32> = crate::nt::ProcessIter::new(&buf)
            .find(|e| e.info.unique_process_id.0 as usize as u32 == pid)
            .map(|e| {
                e.threads
                    .iter()
                    .map(|t| t.unique_thread.0 as usize as u32)
                    .collect()
            })
            .unwrap();
        if threads.len() < 2 {
            return; // Nothing would be left running to tell the cases apart.
        }
        use windows::Win32::System::Threading::{OpenThread, SuspendThread, THREAD_SUSPEND_RESUME};
        let own = super::OwnedHandle(
            unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, threads[0]) }.unwrap(),
        );
        assert_ne!(unsafe { SuspendThread(own.0) }, u32::MAX);
        super::set_suspended(pid, created, true).unwrap();
        super::set_suspended(pid, created, false).unwrap();
        assert_eq!(
            crate::process::suspension(pid, birth).unwrap(),
            Some(crate::process::Suspension::Partial)
        );
        // A second Resume can arrive from a menu built before the first one.
        super::set_suspended(pid, created, false).unwrap();
        assert_eq!(
            crate::process::suspension(pid, birth).unwrap(),
            Some(crate::process::Suspension::Partial)
        );
    }

    #[test]
    fn the_desktop_window_manager_and_argus_service_are_essential() {
        for name in ["dwm.exe", "DWM.EXE", "Argus-Service.exe"] {
            assert!(super::essential_image(name), "{name}");
        }
        for name in [
            "explorer.exe",
            "argus.exe",
            "argus-service.txt",
            "notdwm.exe",
        ] {
            assert!(!super::essential_image(name), "{name}");
        }
        use windows::Win32::System::Threading::GetCurrentProcess;
        let own = super::image_name(unsafe { GetCurrentProcess() }).unwrap();
        assert!(own.to_lowercase().ends_with(".exe") && !own.contains('\\'));
    }

    #[test]
    fn suspension_requires_a_successful_critical_process_query() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::GetCurrentProcess;
        assert!(super::require_suspendable(HANDLE::default()).is_err());
        assert!(super::require_suspendable(unsafe { GetCurrentProcess() }).is_ok());
    }

    #[test]
    fn unresolved_identity_never_uses_the_legacy_pid_only_action_path() {
        assert!(matches!(
            super::InstancePolicy::from_birth(ProcessBirthMs::PENDING),
            Err(super::ActionError::NotFound)
        ));
        assert!(matches!(
            super::open_with_policy(
                std::process::id(),
                super::InstancePolicy::KernelBoot,
                super::PROCESS_QUERY_LIMITED_INFORMATION
            ),
            Err(super::ActionError::NotFound)
        ));
        let other_pid = std::process::id().max(5).wrapping_add(1);
        for birth in [ProcessBirthMs::PENDING, ProcessBirthMs::KERNEL_BOOT] {
            assert!(matches!(
                super::set_suspended(other_pid, birth, true),
                Err(super::ActionError::NotFound)
            ));
            assert!(matches!(
                crate::app_windows::control(
                    std::process::id(),
                    birth,
                    None,
                    crate::app_windows::WindowAction::Minimize
                ),
                Err(super::ActionError::NotFound)
            ));
            assert!(matches!(
                crate::debugger::attach(std::process::id(), birth),
                Err(super::ActionError::NotFound)
            ));
        }
    }

    #[test]
    fn an_exited_target_settles_whichever_way_it_was_asked_to() {
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .stdout(std::process::Stdio::null())
            .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        let pid = child.id();
        let handle = HANDLE(child.as_raw_handle());
        let (mut created, mut exited, mut kernel, mut user) = Default::default();
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
            .unwrap();
        let birth =
            UnixBirthMs::try_from(NtBirthTicks(filetime_ticks(created)).to_birth_ms()).unwrap();
        let _ = child.wait();
        // What ends the wait at its first look.
        assert!(super::process_exited(handle));
        for suspend in [false, true] {
            assert!(super::settles(handle, pid, birth, suspend));
        }
    }
    use super::*;

    #[test]
    fn criticality_unknown_never_authorizes_an_operation_even_when_forced() {
        for allow in [false, true] {
            let mut called = false;
            let result = permit_termination(Err(ActionError::CriticalityUnknown), allow)
                .map(|()| called = true);
            assert!(matches!(result, Err(ActionError::CriticalityUnknown)));
            assert!(!called);
            assert!(permit_termination(Ok(false), allow).is_ok());
        }
        assert!(matches!(
            permit_termination(Ok(true), false),
            Err(ActionError::Critical)
        ));
        assert!(permit_termination(Ok(true), true).is_ok());
        let mut report = TreeKillReport::default();
        report.note_outcome(false, true, false);
        assert_eq!((report.failed, report.criticality_unknown), (1, 1));
    }

    #[test]
    fn criticality_uses_limited_query_on_the_owned_dacl_fixture() {
        use std::ffi::c_void;
        use std::os::windows::{io::AsRawHandle, process::CommandExt};
        use std::process::{Command, Stdio};
        type Handle = *mut c_void;
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
                s: *const u16,
                revision: u32,
                sd: *mut Handle,
                len: *mut u32,
            ) -> i32;
            fn SetKernelObjectSecurity(h: Handle, info: u32, sd: Handle) -> i32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn LocalFree(h: Handle) -> Handle;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "actions::tests::criticality_child", "--ignored"])
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let sddl: Vec<u16> = "D:P(D;;0x0400;;;WD)(A;;0x00121001;;;WD)"
            .encode_utf16()
            .chain([0])
            .collect();
        let mut sd = std::ptr::null_mut();
        unsafe {
            assert_ne!(
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    sddl.as_ptr(),
                    1,
                    &mut sd,
                    std::ptr::null_mut()
                ),
                0
            );
            let result = SetKernelObjectSecurity(child.as_raw_handle(), 4, sd);
            LocalFree(sd);
            assert_ne!(result, 0);
        }
        let (mut child_created, mut exited, mut kernel, mut user) = Default::default();
        unsafe {
            GetProcessTimes(
                HANDLE(child.as_raw_handle()),
                &mut child_created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        }
        .unwrap();
        let child_birth =
            UnixBirthMs::try_from(NtBirthTicks(filetime_ticks(child_created)).to_birth_ms())
                .unwrap();
        // CI may enable SeDebugPrivilege on the process token. Limit only this
        // thread's access checks so parallel tests keep their original rights.
        use windows::Win32::Security::{
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, ImpersonateLoggedOnUser, RevertToSelf,
            TOKEN_DUPLICATE, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token = windows::Win32::Foundation::HANDLE::default();
        unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
        }
        .unwrap();
        let token = OwnedHandle(token);
        let mut restricted = windows::Win32::Foundation::HANDLE::default();
        unsafe {
            CreateRestrictedToken(
                token.0,
                DISABLE_MAX_PRIVILEGE,
                None,
                None,
                None,
                &mut restricted,
            )
        }
        .unwrap();
        let restricted = OwnedHandle(restricted);
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                if unsafe { RevertToSelf() }.is_err() {
                    std::process::abort();
                }
            }
        }
        unsafe { ImpersonateLoggedOnUser(restricted.0) }.unwrap();
        let revert = Revert;
        let full = unsafe {
            OpenProcess(
                windows::Win32::System::Threading::PROCESS_QUERY_INFORMATION,
                false,
                child.id(),
            )
        };
        if let Ok(handle) = full {
            drop(OwnedHandle(handle));
            panic!("fixture must deny full query");
        }
        let handle = open_verified(child.id(), child_birth, PROCESS_TERMINATE).unwrap();
        assert!(matches!(criticality(&handle), Ok(false)));
        assert!(permit_termination(criticality(&handle), false).is_ok());
        drop(handle);
        drop(revert);
        // No termination request is issued. EOF lets only this helper exit itself.
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
    }

    #[test]
    #[ignore = "owned subprocess fixture, called by the parent regression"]
    fn criticality_child() {
        use std::io::Read;
        let mut byte = [0u8];
        let _ = std::io::stdin().read(&mut byte);
    }

    #[test]
    fn errors_keep_their_wire_form() {
        // The UI (`actions.<action>.error.<kind>`) and the service protocol read these tags.
        let json = |e: ActionError| serde_json::to_string(&e).unwrap();
        assert_eq!(
            json(ActionError::AccessDenied),
            r#"{"kind":"accessDenied"}"#
        );
        assert_eq!(json(ActionError::NotFound), r#"{"kind":"notFound"}"#);
        assert_eq!(json(ActionError::Critical), r#"{"kind":"critical"}"#);
        assert_eq!(
            json(ActionError::CriticalityUnknown),
            r#"{"kind":"criticalityUnknown"}"#
        );
        assert_eq!(json(ActionError::Refused), r#"{"kind":"refused"}"#);
        assert_eq!(
            json(ActionError::StillSuspended),
            r#"{"kind":"stillSuspended"}"#
        );
        assert_eq!(json(ActionError::Ipv4Only), r#"{"kind":"ipv4Only"}"#);
        assert_eq!(
            json(ActionError::Os { code: 0x8007_0020 }),
            r#"{"kind":"os","message":{"code":2147942432}}"#
        );
        assert_eq!(
            json(ActionError::Shell { code: 0x7C }),
            r#"{"kind":"shell","message":{"code":124}}"#
        );
        assert_eq!(json(ActionError::Failed), r#"{"kind":"failed"}"#);
        assert!(matches!(
            serde_json::from_str(r#"{"kind":"stillSuspended"}"#),
            Ok(ActionError::StillSuspended)
        ));
    }

    #[test]
    fn a_tree_report_keeps_whether_updating_the_service_would_help() {
        let mut report = TreeKillReport::default();
        report.note_outcome(true, false, false);
        report.note_outcome(false, false, false);
        report.note_outcome(false, true, false);
        // Gone or denied for good: an update would not help.
        assert!(!report.service_outdated);
        report.note_outcome(false, false, true);
        report.note_outcome(true, false, false);
        assert_eq!(
            (report.terminated, report.failed, report.criticality_unknown),
            (2, 3, 1)
        );
        assert!(report.service_outdated);
        // As the UI and the service protocol read it.
        assert_eq!(
            serde_json::to_string(&report).unwrap(),
            r#"{"terminated":2,"failed":3,"criticalityUnknown":1,"serviceOutdated":true}"#
        );
    }

    #[test]
    fn collect_tree_order_breaks_same_millisecond_ppid_cycles() {
        let birth = ProcessBirthMs::from_raw(1_700_000_000_000);
        // 10 -> 20 -> 30 -> 20 cycle sharing the same 1 ms birth timestamp.
        let procs = vec![
            (10, 1, birth),
            (20, 10, birth),
            (30, 20, birth),
            (20, 30, birth),
        ];
        let mut visited = HashSet::from([(10, birth)]);
        let order = super::collect_tree_order(&procs, &[(10, birth)], &mut visited);
        assert_eq!(order.len(), 2);
        assert!(order.contains(&(20, birth)));
        assert!(order.contains(&(30, birth)));
    }

    #[test]
    fn collect_tree_order_discovers_orphaned_descendants_of_exited_seeds() {
        let t0 = ProcessBirthMs::from_raw(1_700_000_000_000);
        let t1 = ProcessBirthMs::from_raw(1_700_000_000_010);
        let t2 = ProcessBirthMs::from_raw(1_700_000_000_020);
        let t3 = ProcessBirthMs::from_raw(1_700_000_000_050);
        // Intermediate seed 20 (t1) was already killed in sweep 0; its child 30 (t2)
        // survived, and PID 20 was even recycled later at t3 by an unrelated process.
        let procs = vec![(10, 1, t0), (30, 20, t2), (20, 1, t3)];
        let mut visited = HashSet::from([(10, t0), (20, t1)]);
        let order = super::collect_tree_order(&procs, &[(10, t0), (20, t1)], &mut visited);
        assert_eq!(order, vec![(30, t2)]);
    }
}
