//! The service's registration with the Service Control Manager: opening it,
//! the registry key behind it, and whether it is there to stay. Nothing here
//! changes a registration; `install` creates, repoints and deletes it.

use std::sync::Mutex;

use windows::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_DWORD, REG_VALUE_TYPE, RegCloseKey, RegFlushKey,
    RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::Services::*;
use windows::core::PCWSTR;

use crate::util::{Result, wide, win};

/// Where the SCM keeps its database.
pub(crate) const SERVICES_KEY: &str = r"SYSTEM\CurrentControlSet\Services";

#[derive(Default)]
pub(crate) struct StoppedFailure(pub(crate) Option<(u32, u32)>);

impl StoppedFailure {
    pub(crate) fn observe(
        &mut self,
        status: Option<&SERVICE_STATUS_PROCESS>,
    ) -> Option<(u32, u32)> {
        // 1077 is the normal initial status of a service that has never run.
        let failure = status
            .filter(|s| {
                s.dwCurrentState == SERVICE_STOPPED && !matches!(s.dwWin32ExitCode, 0 | 1077)
            })
            .map(|s| (s.dwWin32ExitCode, s.dwServiceSpecificExitCode));
        let changed = std::mem::replace(&mut self.0, failure) != failure;
        failure.filter(|_| changed)
    }
}

pub(crate) fn note_state(status: Option<&SERVICE_STATUS_PROCESS>) {
    static STOPPED: Mutex<StoppedFailure> = Mutex::new(StoppedFailure(None));
    // SCM retains the last exit code until the next start. Polling that same
    // stopped state is not another failure; recovery re-arms the observation.
    let failure = STOPPED.lock().unwrap().observe(status);
    if let Some((code, specific)) = failure {
        argus_core::diagnostics::warn(
            "privileged service stopped",
            format!(
                "{}; service_specific_exit={specific}",
                argus_core::diagnostics::code(code),
            ),
        );
    }
}

pub(crate) struct Service(pub(crate) SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

pub(crate) struct RegKey(pub(crate) HKEY);
impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub(crate) fn registry_key(root: HKEY, path: &str) -> Result<RegKey> {
    let mut key = HKEY::default();
    let code = unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(wide(path).as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if code.0 != 0 {
        return Err(code.0);
    }
    Ok(RegKey(key))
}

/// Writes the registry hive that holds `path` to disk.
pub(crate) fn flush_key(root: HKEY, path: &str) -> Result<()> {
    let key = registry_key(root, path)?;
    match unsafe { RegFlushKey(key.0) }.0 {
        0 => Ok(()),
        code => Err(code),
    }
}

/// Whether the SCM has marked the service registered at `path` for deletion
/// (`DeleteFlag`): another program's handle keeps the registration until it
/// closes, and the SCM drops it when Windows starts at the latest.
pub(crate) fn marked_for_deletion(root: HKEY, path: &str) -> bool {
    let Ok(key) = registry_key(root, path) else {
        return false;
    };
    let mut kind = REG_VALUE_TYPE::default();
    let mut flag = 0u32;
    let mut size = size_of::<u32>() as u32;
    let code = unsafe {
        RegQueryValueExW(
            key.0,
            windows::core::w!("DeleteFlag"),
            None,
            Some(&mut kind),
            Some((&raw mut flag).cast()),
            Some(&mut size),
        )
    };
    code.0 == 0 && kind == REG_DWORD && size == size_of::<u32>() as u32 && flag != 0
}

pub(crate) fn scm(access: u32) -> Result<Service> {
    crate::util::stage(
        "service OpenSCManagerW",
        unsafe { OpenSCManagerW(None, None, access) }
            .map(Service)
            .map_err(win),
    )
}

pub(crate) fn open(manager: &Service, access: u32) -> Result<Option<Service>> {
    match unsafe {
        OpenServiceW(
            manager.0,
            PCWSTR(wide(crate::SERVICE_NAME).as_ptr()),
            access,
        )
    } {
        Ok(h) => Ok(Some(Service(h))),
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
            note_state(None);
            Ok(None)
        }
        Err(e) => crate::util::stage("service OpenServiceW", Err(win(e))),
    }
}

/// The registry key of the service's registration.
pub(crate) fn registration() -> String {
    format!(r"{SERVICES_KEY}\{}", crate::SERVICE_NAME)
}

/// Whether the registration's key is gone, which for a service the SCM
/// still opens by name means another program deleted it (`ORPHANED`).
/// Cleaners and uninstallers that sweep up "leftovers" do; the SCM's own
/// removal deletes the key only once nothing holds the service.
pub(crate) fn orphaned() -> bool {
    matches!(registry_key(HKEY_LOCAL_MACHINE, &registration()), Err(2))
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
