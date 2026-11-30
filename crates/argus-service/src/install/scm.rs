use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argus_core::tr;
use windows::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_DWORD, REG_VALUE_TYPE, RegCloseKey, RegFlushKey,
    RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::core::{PCWSTR, PWSTR};

use super::tx::{IMAGE, image_name, same_path};
use crate::util::{FOREIGN_SERVICE, Handle, ORPHANED, Result, START_DENIED, wide, win};

/// Where the SCM keeps its database.
pub(super) const SERVICES_KEY: &str = r"SYSTEM\CurrentControlSet\Services";

/// Service Control Manager operations required by service installation and updates.
pub(super) trait ScmControl {
    /// The image the registration names; None without a registration.
    fn registered(&mut self) -> Result<Option<PathBuf>>;
    fn running(&mut self) -> Result<bool>;
    fn stop(&mut self) -> Result<()>;
    fn start(&mut self) -> Result<()>;
    /// Registers the service, naming `image`.
    fn create(&mut self, image: &Path) -> Result<()>;
    /// Makes the registration name `image`.
    fn point(&mut self, image: &Path) -> Result<()>;
    /// Deletes the registration. It may outlast the call, marked for
    /// deletion, while another program holds a handle to it.
    fn delete(&mut self) -> Result<()>;
    /// Writes the registration, or its deletion, to disk.
    fn flush(&mut self) -> Result<()>;
}

#[derive(Default)]
pub(super) struct StoppedFailure(pub(super) Option<(u32, u32)>);

impl StoppedFailure {
    pub(super) fn observe(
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

pub(super) fn note_state(status: Option<&SERVICE_STATUS_PROCESS>) {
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

pub(super) struct Service(pub(super) SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

pub(super) struct RegKey(pub(super) HKEY);
impl Drop for RegKey {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub(super) fn registry_key(root: HKEY, path: &str) -> Result<RegKey> {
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
pub(super) fn marked_for_deletion(root: HKEY, path: &str) -> bool {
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

pub(super) fn scm(access: u32) -> Result<Service> {
    crate::util::stage(
        "service OpenSCManagerW",
        unsafe { OpenSCManagerW(None, None, access) }
            .map(Service)
            .map_err(win),
    )
}

pub(super) fn open(manager: &Service, access: u32) -> Result<Option<Service>> {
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

pub(super) fn query(service: &Service) -> Result<SERVICE_STATUS_PROCESS> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(std::slice::from_raw_parts_mut(
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
            )),
            &mut needed,
        )
    }
    .map_err(win)
    .inspect_err(|code| {
        argus_core::diagnostics::warn(
            "service QueryServiceStatusEx",
            argus_core::diagnostics::code(*code),
        )
    })?;
    note_state(Some(&status));
    Ok(status)
}

/// Refuse an unrelated same-name service, even when an administrator invokes
/// the helper. Only the service's executable in our pinned protected folder
/// qualifies, under its name or one an earlier version gave it.
pub(super) fn binary(service: &Service, dir: &Path) -> Result<PathBuf> {
    // The configuration of a registration whose key is gone cannot be read
    // (2): `ORPHANED` says why.
    let unreadable = |code| if orphaned() { ORPHANED } else { code };
    let mut needed = 0;
    unsafe {
        let _ = QueryServiceConfigW(service.0, None, 0, &mut needed);
    }
    if needed == 0 || needed > 64 * 1024 {
        return Err(unreadable(FOREIGN_SERVICE));
    }
    let mut data = vec![0u64; (needed as usize).div_ceil(8)];
    let config = data.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    unsafe { QueryServiceConfigW(service.0, Some(config), needed, &mut needed) }
        .map_err(|error| unreadable(win(error)))?;
    let config = unsafe { &*config };
    let command = unsafe { config.lpBinaryPathName.to_string() }.map_err(|_| FOREIGN_SERVICE)?;
    let account = unsafe { config.lpServiceStartName.to_string() }.map_err(|_| FOREIGN_SERVICE)?;
    if config.dwServiceType != SERVICE_WIN32_OWN_PROCESS
        || !account.eq_ignore_ascii_case("LocalSystem")
    {
        return Err(FOREIGN_SERVICE);
    }
    let path = command
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix(&format!("\" {}", crate::SERVICE_ARG)))
        .ok_or(FOREIGN_SERVICE)?;
    let path = PathBuf::from(path);
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(FOREIGN_SERVICE)?;
    let named = filename.eq_ignore_ascii_case(IMAGE)
        || (filename.starts_with("argus-service-") && filename.ends_with(".exe"));
    if path.parent() != Some(dir) || !named {
        return Err(FOREIGN_SERVICE);
    }
    Ok(path)
}

/// The registry key of the service's registration.
pub(super) fn registration() -> String {
    format!(r"{SERVICES_KEY}\{}", crate::SERVICE_NAME)
}

/// Whether the registration's key is gone, which for a service the SCM
/// still opens by name means another program deleted it (`ORPHANED`).
/// Cleaners and uninstallers that sweep up "leftovers" do; the SCM's own
/// removal deletes the key only once nothing holds the service.
pub(super) fn orphaned() -> bool {
    matches!(registry_key(HKEY_LOCAL_MACHINE, &registration()), Err(2))
}

fn wait(service: &Service, wanted: SERVICE_STATUS_CURRENT_STATE) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let s = query(service)?;
        if s.dwCurrentState == wanted {
            return Ok(());
        }
        if wanted == SERVICE_RUNNING && s.dwCurrentState == SERVICE_STOPPED {
            argus_core::diagnostics::warn(
                "service stopped while starting",
                format!(
                    "state={}; win32_exit={}; service_specific_exit={}; checkpoint={}; wait_hint={}",
                    s.dwCurrentState.0,
                    s.dwWin32ExitCode,
                    s.dwServiceSpecificExitCode,
                    s.dwCheckPoint,
                    s.dwWaitHint
                ),
            );
            return Err(if s.dwWin32ExitCode == 0 {
                1067
            } else {
                s.dwWin32ExitCode
            });
        }
        if Instant::now() >= deadline {
            argus_core::diagnostics::warn(
                "service state transition timed out",
                format!(
                    "wanted={}; actual={}; win32_exit={}; service_specific_exit={}; checkpoint={}; wait_hint={}",
                    wanted.0,
                    s.dwCurrentState.0,
                    s.dwWin32ExitCode,
                    s.dwServiceSpecificExitCode,
                    s.dwCheckPoint,
                    s.dwWaitHint
                ),
            );
            return Err(1460);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// How long a start waits out Windows refusing to start the service's
/// program, and how often it asks again. Every handle these flows start with
/// has every access, so ERROR_ACCESS_DENIED there is the program refused, not
/// the caller: security software blocking it. On one machine with Kaspersky
/// the start an installation made was refused and the next one, 22 seconds
/// later, went through.
const DENIED_WAIT: Duration = Duration::from_secs(30);
const DENIED_RETRY: Duration = Duration::from_secs(2);

pub(super) fn start(service: &Service) -> Result<()> {
    if query(service)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(());
    }
    let tries = (DENIED_WAIT.as_millis() / DENIED_RETRY.as_millis()) as u32 + 1;
    let started = retry_denied(
        tries,
        || std::thread::sleep(DENIED_RETRY),
        || unsafe { StartServiceW(service.0, None) }.map_err(win),
    );
    crate::util::stage("service StartServiceW", started)?;
    wait(service, SERVICE_RUNNING)
}

/// Runs `attempt` up to `tries` times while it fails with ERROR_ACCESS_DENIED,
/// `pause` between them; still refused at the end, START_DENIED. Each refusal
/// after the first is logged once, with how many there were.
pub(super) fn retry_denied(
    tries: u32,
    mut pause: impl FnMut(),
    mut attempt: impl FnMut() -> Result<()>,
) -> Result<()> {
    let mut refused = 0;
    let result = loop {
        match attempt() {
            Err(5) => {
                refused += 1;
                if refused >= tries {
                    break Err(START_DENIED);
                }
                pause();
            }
            other => break other,
        }
    };
    if refused > 0 {
        argus_core::diagnostics::warn(
            "service start refused",
            format!(
                "access denied {refused} time(s); started={}",
                result.is_ok()
            ),
        );
    }
    result
}

pub(super) fn stop(service: &Service) -> Result<()> {
    let status = query(service)?;
    // SERVICE_STOPPED is reported before ServiceMain returns. Keep the process
    // handle and wait for exit as well before replacing/deleting its image.
    let process = if status.dwProcessId != 0 {
        match unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, status.dwProcessId) } {
            Ok(h) => Some(Handle(h)),
            Err(e)
                if e.code() == windows::Win32::Foundation::ERROR_INVALID_PARAMETER.to_hresult() =>
            {
                None
            }
            Err(e) => return Err(win(e)),
        }
    } else {
        None
    };
    match query(service)?.dwCurrentState {
        SERVICE_STOPPED => {}
        SERVICE_STOP_PENDING => {}
        _ => {
            let mut s = SERVICE_STATUS::default();
            crate::util::stage(
                "service ControlService STOP",
                unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut s) }.map_err(win),
            )?;
        }
    }
    wait(service, SERVICE_STOPPED)?;
    if let Some(process) = process
        && unsafe { WaitForSingleObject(process.0, 30_000) }
            != windows::Win32::Foundation::WAIT_OBJECT_0
    {
        return Err(1460);
    }
    Ok(())
}

fn command(path: &Path) -> Vec<u16> {
    wide(&format!("\"{}\" {}", path.display(), crate::SERVICE_ARG))
}

fn set_binary(service: &Service, path: &Path) -> Result<()> {
    crate::util::file_stage(
        "service ChangeServiceConfigW",
        path,
        unsafe {
            ChangeServiceConfigW(
                service.0,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_START_TYPE(SERVICE_NO_CHANGE),
                SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR(command(path).as_ptr()),
                None,
                None,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(win),
    )
}

/// The service's registration and its trusted, pinned folder. A removal
/// uses the registration only: it deletes files through `cleanup`, which
/// needs no trust in the folder.
pub(super) struct Machine<'a> {
    pub(super) manager: &'a Service,
    /// The registration, opened with every access; None before the service
    /// is created and once it is deleted.
    pub(super) service: Option<Service>,
    pub(super) dir: &'a Path,
}

impl Machine<'_> {
    fn service(&self) -> Result<&Service> {
        self.service.as_ref().ok_or(1060)
    }
}

impl ScmControl for Machine<'_> {
    fn registered(&mut self) -> Result<Option<PathBuf>> {
        // Asked of the SCM by name: a deleted registration that another
        // program's handle keeps is still one. One whose key is gone names
        // nothing that a restart could bring back.
        match open(self.manager, SERVICE_QUERY_CONFIG)? {
            Some(service) => match binary(&service, self.dir) {
                Err(ORPHANED) => Ok(None),
                image => image.map(Some),
            },
            None => Ok(None),
        }
    }

    fn running(&mut self) -> Result<bool> {
        Ok(query(self.service()?)?.dwCurrentState == SERVICE_RUNNING)
    }

    fn stop(&mut self) -> Result<()> {
        stop(self.service()?)
    }

    fn start(&mut self) -> Result<()> {
        start(self.service()?)
    }

    fn create(&mut self, image: &Path) -> Result<()> {
        let service = Service(
            unsafe {
                CreateServiceW(
                    self.manager.0,
                    PCWSTR(wide(crate::SERVICE_NAME).as_ptr()),
                    PCWSTR(
                        wide(&if cfg!(debug_assertions) {
                            tr!("service.displayNameDev")
                        } else {
                            tr!("service.displayName")
                        })
                        .as_ptr(),
                    ),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command(image).as_ptr()),
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .map_err(win)
            .inspect_err(|code| {
                argus_core::diagnostics::warn(
                    "service CreateServiceW",
                    argus_core::diagnostics::code(*code),
                )
            })?,
        );
        let mut desc_text = wide(&tr!("service.description"));
        let desc = SERVICE_DESCRIPTIONW {
            lpDescription: PWSTR(desc_text.as_mut_ptr()),
        };
        unsafe {
            let _ = ChangeServiceConfig2W(
                service.0,
                SERVICE_CONFIG_DESCRIPTION,
                Some((&desc as *const SERVICE_DESCRIPTIONW).cast()),
            );
        }
        self.service = Some(service);
        Ok(())
    }

    fn point(&mut self, image: &Path) -> Result<()> {
        set_binary(self.service()?, image)
    }

    fn delete(&mut self) -> Result<()> {
        let service = self.service()?;
        match unsafe { DeleteService(service.0) }.map_err(win) {
            // 1072: an earlier removal marked it, and a handle still keeps it.
            Ok(()) | Err(1072) => {}
            Err(code) => return crate::util::stage("service DeleteService", Err(code)),
        }
        // The SCM drops the registration when its last handle closes.
        self.service = None;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !matches!(open(self.manager, SERVICE_QUERY_STATUS), Ok(None)) {
            if Instant::now() >= deadline {
                argus_core::diagnostics::warn(
                    "service registration removal pending",
                    "marked for deletion; another handle keeps it",
                );
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        crate::util::stage(
            "service registration RegFlushKey",
            flush_key(HKEY_LOCAL_MACHINE, SERVICES_KEY),
        )
    }
}

/// `existing`, unless its registration is gone from the registry
/// (`ORPHANED`). What the SCM keeps of it then holds the name until Windows
/// restarts; `retire` deletes that first, so the name can be used again now.
pub(super) fn unless_orphaned(
    existing: Option<Service>,
    manager: &Service,
    dir: &Path,
    retire: bool,
) -> Result<Option<Service>> {
    match existing {
        Some(service) if orphaned() => {
            if retire {
                retire_orphan(service, manager, dir)?;
            }
            Ok(None)
        }
        existing => Ok(existing),
    }
}

/// Deletes what the SCM keeps of an orphaned registration, which needs no
/// trust in the folder: deleting it only does now what a restart of Windows
/// would. One that still runs is stopped first, but only when its process
/// runs one of this service's executables in `dir`, since its configuration
/// cannot say whose it is; another program's is refused and left running.
fn retire_orphan(service: Service, manager: &Service, dir: &Path) -> Result<()> {
    let status = query(&service)?;
    if status.dwCurrentState != SERVICE_STOPPED {
        if !runs_image_in(status.dwProcessId, dir) {
            argus_core::diagnostics::warn(
                "orphaned service registration kept",
                format!(
                    "state={}; the process does not run the service's executable",
                    status.dwCurrentState.0
                ),
            );
            return Err(FOREIGN_SERVICE);
        }
        stop(&service)?;
    }
    // Nothing is logged when this succeeds: a helper saves a report of any
    // warning, which would keep the folder after a removal. The status the
    // host read before logged the orphan.
    Machine {
        manager,
        service: Some(service),
        dir,
    }
    .delete()
}

/// Whether process `pid` runs one of the service's executables in `dir`.
pub(super) fn runs_image_in(pid: u32, dir: &Path) -> bool {
    argus_core::details::image_path_of(pid).is_some_and(|path| {
        let path = Path::new(&path);
        path.parent().is_some_and(|parent| same_path(parent, dir))
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(image_name)
    })
}
