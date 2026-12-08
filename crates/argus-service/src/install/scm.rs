use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use argus_core::tr;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::tx::{IMAGE, image_name, same_path};
use crate::registration::{SERVICES_KEY, Service, flush_key, note_state, open, orphaned};
use crate::util::{FOREIGN_SERVICE, Handle, ORPHANED, Result, START_DENIED, wide, win};

/// Service Control Manager operations required by service installation and updates.
pub(super) trait ScmControl {
    /// The image the registration names; None without a registration.
    fn registered(&mut self) -> Result<Option<PathBuf>>;
    fn running(&mut self) -> Result<bool>;
    fn stop(&mut self) -> Result<()>;
    /// Starts the service. It runs the image the registration names, so a
    /// failure recovery restart the SCM had queued starts that one too: every
    /// caller points the registration at the image it wants before it stops
    /// anything (`change`), or replaces the image in place under a name that
    /// never changes (`swap`).
    fn start(&mut self) -> Result<()>;
    /// Registers the service, naming `image`.
    fn create(&mut self, image: &Path) -> Result<()>;
    /// Makes the registration name `image`.
    fn point(&mut self, image: &Path) -> Result<()>;
    /// Writes the SCM failure actions (`write_failure_actions`) to the
    /// registration an update keeps.
    fn set_failure_actions(&mut self);
    /// Removes them (`clear_failure_actions`). An update that replaces the
    /// image of a service it found stopped clears them first, and fails if the
    /// SCM refuses: a replacement running with them in place could leave a
    /// restart queued for the image a rollback puts back.
    fn clear_failure_actions(&mut self) -> Result<()>;
    /// Deletes the registration. It may outlast the call, marked for
    /// deletion, while another program holds a handle to it.
    fn delete(&mut self) -> Result<()>;
    /// Writes the registration, or its deletion, to disk.
    fn flush(&mut self) -> Result<()>;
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
    // Running counts as started: the callers point the registration at the
    // image they want before they get here, so whatever is up runs that image,
    // whether this call, an earlier attempt of the caller or an SCM restart
    // queued for a failure started it.
    if query(service)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(());
    }
    let tries = (DENIED_WAIT.as_millis() / DENIED_RETRY.as_millis()) as u32 + 1;
    let started = retry_denied(
        tries,
        || std::thread::sleep(DENIED_RETRY),
        || match unsafe { StartServiceW(service.0, None) }.map_err(win) {
            // 1056: something started the service between the check above and
            // this call, such as a restart the SCM had queued. The
            // registration names the image wanted here, so that is what
            // started, and this is not a failure.
            Err(1056) => Ok(()),
            other => other,
        },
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
    write_failure_actions(service);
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

/// Lets the SCM restart the service after an unexpected exit, three times with
/// growing pauses, and then do nothing until the reset period passes. The
/// trailing `SC_ACTION_NONE` is what ends the sequence: once the failures
/// outnumber the actions, the SCM repeats the last one, so a restart there
/// would go on forever. A stop the installer or an update asks for is clean
/// and is not counted as a failure, so the service stays stopped. A refused
/// policy leaves the service running without it, which is never worth failing
/// an installation over, so the refusal is only recorded.
///
/// The failure-actions flag is written too: without it the SCM runs the
/// actions only after a crash. A service that fails to start serving reports
/// `SERVICE_STOPPED` with the error as its exit code, and that has to count.
fn write_failure_actions(service: &Service) {
    let mut actions = [
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 5_000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 15_000,
        },
        SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: 60_000,
        },
        SC_ACTION {
            Type: SC_ACTION_NONE,
            Delay: 0,
        },
    ];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 86_400,
        lpRebootMsg: PWSTR(std::ptr::null_mut()),
        lpCommand: PWSTR(std::ptr::null_mut()),
        cActions: actions.len() as u32,
        lpsaActions: actions.as_mut_ptr(),
    };
    let result = unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            Some((&failure as *const SERVICE_FAILURE_ACTIONSW).cast()),
        )
    };
    if let Err(error) = result {
        argus_core::diagnostics::warn(
            "service ChangeServiceConfig2W",
            argus_core::diagnostics::code(win(error)),
        );
    }
    // Microsoft's documentation says the flag takes effect the next time the
    // system is started. On Windows 11 25H2 it took effect at once: a service
    // stopping with an error right after this write was restarted.
    let flag = SERVICE_FAILURE_ACTIONS_FLAG {
        fFailureActionsOnNonCrashFailures: BOOL::from(true),
    };
    let result = unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS_FLAG,
            Some((&flag as *const SERVICE_FAILURE_ACTIONS_FLAG).cast()),
        )
    };
    if let Err(error) = result {
        argus_core::diagnostics::warn(
            "service ChangeServiceConfig2W",
            argus_core::diagnostics::code(win(error)),
        );
    }
}

/// Removes the failure actions. An update that replaces the image of a service
/// it found stopped clears them first: a replacement that dies while starting
/// would otherwise leave the SCM a restart it runs after the rollback, on the
/// image the rollback restores. The clear happens before the replacement runs,
/// so no failure of its own is ever measured against a policy.
///
/// A restart the SCM queued for a failure before the update is not cancelled by
/// this: a queued restart cannot be cancelled, and the documentation's only way
/// to keep one from running is to disable the service, which an update must not
/// leave behind.
fn clear_failure_actions(service: &Service) -> Result<()> {
    // Zero actions with a pointer is what deletes the array and the reset
    // period; with a null pointer the SCM ignores both, leaving them in place.
    let mut none = [SC_ACTION {
        Type: SC_ACTION_NONE,
        Delay: 0,
    }];
    let failure = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 0,
        lpRebootMsg: PWSTR(std::ptr::null_mut()),
        lpCommand: PWSTR(std::ptr::null_mut()),
        cActions: 0,
        lpsaActions: none.as_mut_ptr(),
    };
    let result = unsafe {
        ChangeServiceConfig2W(
            service.0,
            SERVICE_CONFIG_FAILURE_ACTIONS,
            Some((&failure as *const SERVICE_FAILURE_ACTIONSW).cast()),
        )
    }
    .map_err(win);
    crate::util::stage("service ChangeServiceConfig2W", result)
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
        write_failure_actions(&service);
        self.service = Some(service);
        Ok(())
    }

    fn point(&mut self, image: &Path) -> Result<()> {
        set_binary(self.service()?, image)
    }

    fn set_failure_actions(&mut self) {
        if let Some(service) = self.service.as_ref() {
            write_failure_actions(service);
        }
    }

    fn clear_failure_actions(&mut self) -> Result<()> {
        match self.service.as_ref() {
            Some(service) => clear_failure_actions(service),
            None => Ok(()),
        }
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
