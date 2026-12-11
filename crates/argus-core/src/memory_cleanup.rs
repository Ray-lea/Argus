//! Explicit, system-wide memory maintenance. No automatic policy or UI lives here.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CleanupOperation {
    LowPriorityStandby,
    WorkingSets,
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "code", rename_all = "camelCase")]
pub enum CleanupStatus {
    Succeeded,
    NativeFailure(i32),
    Win32Failure(u32),
    Busy,
    Cooldown,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryObservation {
    pub available_bytes: u64,
    pub commit_bytes: u64,
    pub standby_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupReport {
    pub operation: CleanupOperation,
    pub status: CleanupStatus,
    pub elapsed_ms: u64,
    pub before: Option<MemoryObservation>,
    pub after: Option<MemoryObservation>,
    #[serde(default)]
    pub steps: Vec<CleanupStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupStep {
    pub operation: CleanupOperation,
    pub status: CleanupStatus,
}

/// Explicitly requests system-wide maintenance using the caller's existing
/// rights. Never elevates, starts a service, or runs on a timer. Call from a
/// worker, not a UI/sampling thread: native calls have no cancellation contract.
/// Single-flight and a 30-second cooldown are process-local. Separate processes
/// do not share this limit. Native failures also consume the cooldown.
pub fn execute(operation: CleanupOperation) -> CleanupReport {
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    execute_checked(operation, &LAST, execution_context, observe, native_execute)
}

#[cfg(test)]
fn execute_with(
    operation: CleanupOperation,
    gate: &std::sync::Mutex<Option<std::time::Instant>>,
    observe: impl Fn() -> Option<MemoryObservation>,
    run: impl FnMut(CleanupOperation) -> CleanupStatus,
) -> CleanupReport {
    execute_checked(operation, gate, || Ok(()), observe, run)
}

fn execute_checked(
    operation: CleanupOperation,
    gate: &std::sync::Mutex<Option<std::time::Instant>>,
    preflight: impl FnOnce() -> Result<(), CleanupStatus>,
    observe: impl Fn() -> Option<MemoryObservation>,
    mut run: impl FnMut(CleanupOperation) -> CleanupStatus,
) -> CleanupReport {
    use std::time::{Duration, Instant};
    let start = Instant::now();
    let mut report = CleanupReport {
        operation,
        status: CleanupStatus::Busy,
        elapsed_ms: 0,
        before: None,
        after: None,
        steps: Vec::new(),
    };
    let Ok(mut last) = gate.try_lock() else {
        return report;
    };
    if last.is_some_and(|last| last.elapsed() < Duration::from_secs(30)) {
        report.status = CleanupStatus::Cooldown;
        return report;
    }
    if let Err(status) = preflight() {
        report.status = status;
        return report;
    }
    report.before = observe();
    let operations: &[CleanupOperation] = match operation {
        CleanupOperation::Both => &[
            CleanupOperation::WorkingSets,
            CleanupOperation::LowPriorityStandby,
        ],
        CleanupOperation::WorkingSets => &[CleanupOperation::WorkingSets],
        CleanupOperation::LowPriorityStandby => &[CleanupOperation::LowPriorityStandby],
    };
    for operation in operations {
        report.steps.push(CleanupStep {
            operation: *operation,
            status: run(*operation),
        });
    }
    report.status = report
        .steps
        .iter()
        .find(|step| step.status != CleanupStatus::Succeeded)
        .map(|step| step.status.clone())
        .unwrap_or(CleanupStatus::Succeeded);
    report.after = observe();
    report.elapsed_ms = start.elapsed().as_millis().min(u64::MAX as u128) as u64;
    *last = Some(Instant::now());
    report
}

#[cfg(not(windows))]
fn execution_context() -> Result<(), CleanupStatus> {
    Err(CleanupStatus::Unsupported)
}

#[cfg(windows)]
fn execution_context() -> Result<(), CleanupStatus> {
    use windows::Win32::Foundation::{ERROR_NO_TOKEN, HANDLE};
    use windows::Win32::Security::TOKEN_QUERY;
    use windows::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};
    let mut token = HANDLE::default();
    match unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token) } {
        Ok(()) => {
            let _token = crate::util::OwnedHandle(token);
            Err(CleanupStatus::Unsupported)
        }
        Err(error) if error.code() == ERROR_NO_TOKEN.to_hresult() => Ok(()),
        Err(error) => Err(CleanupStatus::Win32Failure(error.code().0 as u32 & 0xFFFF)),
    }
}

#[cfg(not(windows))]
pub fn observe() -> Option<MemoryObservation> {
    None
}

#[cfg(not(windows))]
fn native_execute(_: CleanupOperation) -> CleanupStatus {
    CleanupStatus::Unsupported
}

#[cfg(windows)]
pub fn observe() -> Option<MemoryObservation> {
    use windows::Wdk::System::SystemInformation::NtQuerySystemInformation;
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::SystemInformation::{
        GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
    };
    unsafe {
        let mut memory = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        GlobalMemoryStatusEx(&mut memory).ok()?;
        let mut performance = PERFORMANCE_INFORMATION {
            cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
            ..Default::default()
        };
        GetPerformanceInfo(&mut performance, performance.cb).ok()?;
        let mut info = SYSTEM_INFO::default();
        GetSystemInfo(&mut info);
        let mut lists = crate::nt::SystemMemoryListInformation::default();
        let status = NtQuerySystemInformation(
            crate::nt::SYSTEM_MEMORY_LIST_INFORMATION,
            (&mut lists as *mut crate::nt::SystemMemoryListInformation).cast(),
            std::mem::size_of_val(&lists) as u32,
            std::ptr::null_mut(),
        );
        let lists = (status.0 >= 0)
            .then(|| {
                crate::system::MemoryLists::from_native(
                    &lists,
                    info.dwPageSize as u64,
                    memory.ullTotalPhys,
                )
            })
            .flatten();
        Some(MemoryObservation {
            available_bytes: memory.ullAvailPhys,
            commit_bytes: (performance.CommitTotal as u64)
                .checked_mul(performance.PageSize as u64)?,
            standby_bytes: lists.as_ref().map(|l| l.standby),
            free_bytes: lists.as_ref().map(|l| l.free),
        })
    }
}

#[cfg(windows)]
fn native_execute(operation: CleanupOperation) -> CleanupStatus {
    use windows::Win32::Foundation::NTSTATUS;
    use windows::Win32::Security::{ImpersonateSelf, RevertToSelf, SecurityImpersonation};
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlAdjustPrivilege(
            privilege: u32,
            enable: u8,
            thread: u8,
            previous: *mut u8,
        ) -> NTSTATUS;
        fn NtSetSystemInformation(
            class: i32,
            information: *const core::ffi::c_void,
            length: u32,
        ) -> NTSTATUS;
    }
    // Both memory-list commands require SeProfileSingleProcessPrivilege (13).
    // Enable it only on a private thread token, never the shared process token.
    unsafe {
        // Do not replace or discard a caller's impersonation context. Service
        // integrations must authorize, revert, then dispatch on their own worker.
        if let Err(status) = execution_context() {
            return status;
        }
        if let Err(error) = ImpersonateSelf(SecurityImpersonation) {
            return CleanupStatus::Win32Failure(error.code().0 as u32 & 0xFFFF);
        }
        struct Revert;
        impl Drop for Revert {
            fn drop(&mut self) {
                // A failed revert would leave a pooled worker impersonating.
                if unsafe { RevertToSelf() }.is_err() {
                    std::process::abort();
                }
            }
        }
        let _revert = Revert;
        let mut previous = 0;
        let status = RtlAdjustPrivilege(13, 1, 1, &mut previous);
        if status.0 < 0 {
            return CleanupStatus::NativeFailure(status.0);
        }
        let command: u32 = match operation {
            CleanupOperation::WorkingSets => 2,
            CleanupOperation::LowPriorityStandby => 5,
            CleanupOperation::Both => return CleanupStatus::Unsupported,
        };
        let status = NtSetSystemInformation(
            80,
            (&command as *const u32).cast(),
            std::mem::size_of_val(&command) as u32,
        );
        if status.0 >= 0 {
            CleanupStatus::Succeeded
        } else {
            CleanupStatus::NativeFailure(status.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CleanupOperation, CleanupReport, CleanupStatus};
    #[test]
    fn elapsed_cooldown_allows_one_command_and_observes_twice() {
        use std::cell::Cell;
        use std::time::{Duration, Instant};
        let gate = std::sync::Mutex::new(Some(Instant::now() - Duration::from_secs(31)));
        let reads = Cell::new(0);
        let mut calls = 0;
        let report = super::execute_with(
            CleanupOperation::WorkingSets,
            &gate,
            || {
                reads.set(reads.get() + 1);
                None
            },
            |operation| {
                assert_eq!(operation, CleanupOperation::WorkingSets);
                calls += 1;
                CleanupStatus::Succeeded
            },
        );
        assert_eq!(reads.get(), 2);
        assert_eq!(calls, 1);
        assert_eq!(report.status, CleanupStatus::Succeeded);
    }
    #[cfg(windows)]
    #[test]
    fn existing_impersonation_is_preserved_without_executing_cleanup() {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::{
            ImpersonateSelf, RevertToSelf, SecurityImpersonation, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};
        let gate = std::sync::Mutex::new(None);
        unsafe {
            ImpersonateSelf(SecurityImpersonation).unwrap();
            let result = super::execute_checked(
                CleanupOperation::WorkingSets,
                &gate,
                super::execution_context,
                || panic!("preflight must precede observation"),
                |_| panic!("must not clean"),
            );
            let mut token = HANDLE::default();
            let preserved = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut token);
            RevertToSelf().unwrap();
            let _token = preserved
                .as_ref()
                .ok()
                .map(|_| crate::util::OwnedHandle(token));
            assert_eq!(result.status, CleanupStatus::Unsupported);
            assert!(preserved.is_ok());
            assert!(gate.lock().unwrap().is_none());
        }
        let result = super::execute_checked(
            CleanupOperation::WorkingSets,
            &gate,
            super::execution_context,
            || None,
            |_| CleanupStatus::Succeeded,
        );
        assert_eq!(result.status, CleanupStatus::Succeeded);
        assert!(gate.lock().unwrap().is_some());
    }
    #[test]
    fn combined_cleanup_preserves_partial_failure_and_shares_cooldown() {
        let gate = std::sync::Mutex::new(None);
        let mut called = Vec::new();
        let report = super::execute_with(
            CleanupOperation::Both,
            &gate,
            || None,
            |operation| {
                called.push(operation);
                if operation == CleanupOperation::WorkingSets {
                    CleanupStatus::Succeeded
                } else {
                    CleanupStatus::NativeFailure(-1)
                }
            },
        );
        assert_eq!(
            called,
            [
                CleanupOperation::WorkingSets,
                CleanupOperation::LowPriorityStandby
            ]
        );
        assert_eq!(report.steps.len(), 2);
        assert_eq!(report.status, CleanupStatus::NativeFailure(-1));
        assert_eq!(
            super::execute_with(
                CleanupOperation::Both,
                &gate,
                || None,
                |_| panic!("cooldown")
            )
            .status,
            CleanupStatus::Cooldown
        );
    }
    #[cfg(windows)]
    #[test]
    fn observation_reads_real_system_counters_without_cleanup() {
        let observation = super::observe().expect("Windows memory counters");
        assert!(observation.available_bytes > 0);
        assert!(observation.commit_bytes > 0);
    }

    #[cfg(windows)]
    #[test]
    fn restricted_token_explicitly_lacks_cleanup_privilege() {
        // Never invoke a system-wide cleanup in a test. Check the same scoped
        // token privilege transition, without calling NtSetSystemInformation.
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Security::{
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, ImpersonateLoggedOnUser, RevertToSelf,
            TOKEN_DUPLICATE, TOKEN_QUERY,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        #[link(name = "ntdll")]
        unsafe extern "system" {
            fn RtlAdjustPrivilege(
                privilege: u32,
                enable: u8,
                thread: u8,
                previous: *mut u8,
            ) -> windows::Win32::Foundation::NTSTATUS;
        }
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE,
                &mut token,
            )
            .unwrap();
            let token = crate::util::OwnedHandle(token);
            let mut restricted = HANDLE::default();
            CreateRestrictedToken(
                token.0,
                DISABLE_MAX_PRIVILEGE,
                None,
                None,
                None,
                &mut restricted,
            )
            .unwrap();
            let restricted = crate::util::OwnedHandle(restricted);
            struct Revert;
            impl Drop for Revert {
                fn drop(&mut self) {
                    if unsafe { RevertToSelf() }.is_err() {
                        std::process::abort();
                    }
                }
            }
            ImpersonateLoggedOnUser(restricted.0).unwrap();
            let _revert = Revert;
            let mut previous = 0;
            let status = RtlAdjustPrivilege(13, 1, 1, &mut previous);
            assert_eq!(
                status.0, 0xC0000061u32 as i32,
                "fixture must lack the privilege regardless of process elevation"
            );
        }
    }
    #[test]
    fn busy_and_cooldown_never_execute_and_failure_is_not_success() {
        use std::sync::Mutex;
        let gate = Mutex::new(None);
        let operation = CleanupOperation::LowPriorityStandby;
        let guard = gate.lock().unwrap();
        let report = super::execute_with(
            operation,
            &gate,
            || panic!("must not query"),
            |_| panic!("must not execute"),
        );
        assert_eq!(report.status, CleanupStatus::Busy);
        drop(guard);
        let report = super::execute_with(
            operation,
            &gate,
            || None,
            |_| CleanupStatus::NativeFailure(-1),
        );
        assert_eq!(report.status, CleanupStatus::NativeFailure(-1));
        let report = super::execute_with(
            operation,
            &gate,
            || panic!("must not query"),
            |_| panic!("must not execute"),
        );
        assert_eq!(report.status, CleanupStatus::Cooldown);
    }
    #[test]
    fn wire_rejects_unknown_native_commands() {
        assert!(serde_json::from_str::<CleanupOperation>(r#""purgeEverything""#).is_err());
        assert!(serde_json::from_str::<CleanupOperation>("5").is_err());
    }
    #[test]
    fn report_preserves_native_failure_and_unknown_observations() {
        let report = CleanupReport {
            operation: CleanupOperation::WorkingSets,
            status: CleanupStatus::NativeFailure(0xC0000061u32 as i32),
            elapsed_ms: 3,
            before: None,
            after: None,
            steps: Vec::new(),
        };
        let json = serde_json::to_string(&report).unwrap();
        let decoded: CleanupReport = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.status, report.status);
        assert!(decoded.before.is_none());
    }
}
