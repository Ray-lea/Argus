use std::fs::{self, OpenOptions};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use argus_core::command_line::quote;
use argus_core::i18n::{Locale, text_in};
use argus_core::tr;
use windows::Win32::Foundation::{ERROR_CANCELLED, ERROR_ELEVATION_REQUIRED};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MB_ICONERROR, MB_OK, MessageBoxW, SM_CLEANBOOT,
};
use windows::core::PCWSTR;

use super::errors::{ManageTaskmgrAction, TaskmgrError};
use super::follow::{restore_for_maintenance, sweep_images};
use super::launch;
use super::probe;
use super::ready;
use super::registry;
use super::state::{self, Phase, Result, Store};
use super::status::{Failure, Status, Step, status};
use super::{
    Assets, INTERFACE, LAUNCHER, MANAGE, RECOVER, RECOVERY_TEXT, lock, machine, parent,
    replacement, valid_image,
};
use crate::security;
use crate::util::{ServiceIssue, wide};

/// The launcher and recovery program this build carries, kept by `run_mode`
/// for a service update to bring an enabled replacement along (`follow_update`).
/// None in a development build.
pub(super) static ASSETS: OnceLock<Assets> = OnceLock::new();

pub(crate) fn launcher_asset() -> Option<&'static [u8]> {
    ASSETS.get().map(|a| a.0)
}

pub fn restore() -> Result<()> {
    if !argus_core::privilege::is_elevated() {
        return Err(TaskmgrError::RestoreNeedsAdmin);
    }
    let machine = machine()?;
    if let Err(error) = restore_trusted(&machine) {
        // Enabling accepts only an empty Debugger value. If the directory or
        // journal was damaged later, deleting that exact Argus command is the
        // entire rollback; other values and subkeys remain untouched.
        restore_registration(&machine.dir)?;
        argus_core::diagnostics::warn(
            "task manager restored without runtime files",
            error.diagnostic(),
        );
    }
    Ok(())
}

pub(crate) fn restore_registration(dir: &Path) -> Result<()> {
    Ok(registry::remove_owned(registry::KEY, &replacement(dir))?)
}

fn restore_trusted(machine: &registry::Machine) -> Result<()> {
    let map_code = |code| TaskmgrError::service_code(code, Some(&machine.dir));
    let _parent =
        security::protect_directory(parent(&machine.dir)?, &machine.dir).map_err(map_code)?;
    let _dir = security::protect_directory(&machine.dir, &machine.dir).map_err(map_code)?;
    let _lock = lock(&machine.dir)?;
    probe::cleanup(&mut probe::System::new(&machine.dir), Step::ProbeLeftover)
        .map_err(|failure| failure.error)?;
    restore_for_maintenance(&machine.dir)?;
    sweep_images(machine);
    Ok(())
}

pub(crate) fn reconcile(dir: &Path) -> Result<()> {
    let machine = registry::Machine::new(dir.into());
    if dir.join(probe::RECORD).exists() {
        let _lock = lock(dir)?;
        probe::cleanup(&mut probe::System::new(dir), Step::ProbeLeftover)
            .map_err(|failure| failure.error)?;
    }
    if let Some(journal) = machine.load()?
        && matches!(journal.phase, Phase::Prepared | Phase::Restoring)
    {
        let _lock = lock(dir)?;
        restore_for_maintenance(dir)?;
    }
    Ok(())
}

fn enable(
    owner: &str,
    caller: u32,
    created: u64,
    assets: Assets,
) -> std::result::Result<(), Box<Failure>> {
    let check = |error| Box::new(Failure::new(Step::Check, error));
    if cfg!(debug_assertions) {
        return Err(check(TaskmgrError::DevBuild));
    }
    if !argus_core::privilege::is_elevated() {
        return Err(check(TaskmgrError::EnableNeedsAdmin));
    }
    let install_dir = crate::layout::root().ok();
    security::validate_sid(owner)
        .map_err(|code| TaskmgrError::service_code(code, install_dir.as_deref()))
        .map_err(check)?;
    let mut machine = machine().map_err(check)?;
    let map_code = |code| TaskmgrError::service_code(code, Some(&machine.dir));
    let _parent = security::protect_directory(parent(&machine.dir).map_err(check)?, &machine.dir)
        .map_err(map_code)
        .map_err(check)?;
    let _dir = security::protect_directory(&machine.dir, &machine.dir)
        .map_err(map_code)
        .map_err(check)?;
    if crate::owner::owner(&machine.dir)
        .map_err(map_code)
        .map_err(check)?
        != owner
    {
        return Err(check(TaskmgrError::OwnerMismatch));
    }
    let _lock = lock(&machine.dir).map_err(check)?;
    restore_for_maintenance(&machine.dir).map_err(check)?;
    let live = machine.observe().map_err(check)?;
    if live.debugger.is_some() || live.filtered {
        return Err(check(TaskmgrError::Conflict));
    }
    sweep_images(&machine);
    // Errors name the step: the window shows them, and the log the step. The
    // self-test needs only the launcher; the interface copy waits for it.
    (|| {
        refresh(&machine.dir, LAUNCHER, assets.0)?;
        refresh(&machine.dir, RECOVER, assets.1)
    })()
    .map_err(prepare)?;
    probe::run(&mut probe::System::new(&machine.dir))?;
    let result = finish_enable(&mut machine, INTERFACE, owner, caller, created);
    if result.is_err() {
        // No active record names it. If its readiness check still runs it,
        // the next sweep deletes it.
        let _ = fs::remove_file(machine.dir.join(INTERFACE));
    }
    result
}

/// Writes `name` unless it already holds `bytes` and is safe to keep, as
/// `stage` checks a file before replacing it. Security software may hold a
/// program it has just seen written while it checks it, which then cannot be
/// started (`launch::BUSY_WAIT`) nor replaced: an enable tried again after
/// such a failure keeps the launcher already checked.
fn refresh(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = dir.join(name);
    if fs::read(&path).is_ok_and(|old| old == bytes)
        && security::protect_directory(&path, dir).is_ok()
    {
        return Ok(());
    }
    registry::atomic_file(dir, name, bytes)
}

fn prepare(error: TaskmgrError) -> Box<Failure> {
    Box::new(Failure::new(
        Step::Prepare,
        TaskmgrError::PrepareFailed {
            error: Box::new(error),
        },
    ))
}

/// The rest of an enable once the self-test passed: the interface copy, its
/// readiness check as the account that asked, then the record and taskmgr.exe.
fn finish_enable(
    machine: &mut registry::Machine,
    image: &str,
    owner: &str,
    caller: u32,
    created: u64,
) -> std::result::Result<(), Box<Failure>> {
    (|| -> Result<()> {
        // Source code and embedded helper bytes are from the explicitly elevated
        // GUI executable, not adjacent user-writable sidecar files.
        let source = fs::read(std::env::current_exe()?)?;
        // A copy from a replacement restored since may still run: it keeps
        // another name until it exits, which a later sweep deletes.
        registry::swap_file(&machine.dir, image, &source)?.release();
        registry::atomic_file(&machine.dir, RECOVERY_TEXT, recovery_text().as_bytes())
    })()
    .map_err(prepare)?;
    let interface = |error| Box::new(Failure::new(Step::Interface, error));
    let probe = launch::probe_as_caller(
        &machine.dir.join(LAUNCHER),
        &["--probe-ui".into(), image.into(), owner.into()],
        caller,
        created,
        owner,
    )
    .map_err(|error| {
        interface(TaskmgrError::UiStartFailed {
            error: Box::new(error),
        })
    })?;
    // The launcher's own wait (`ready::activate`) and its start of the newly
    // written interface copy, which may wait for the file (`launch::BUSY_WAIT`).
    let budget = Duration::from_secs(15) + launch::BUSY_WAIT;
    if launch::exit_code(&probe, budget).map_err(interface)? != 0 {
        return Err(interface(TaskmgrError::UiNotReady));
    }
    let value = replacement(&machine.dir);
    state::enable(machine, owner.into(), image.into(), value).map_err(|error| Failure {
        cause: machine.refused,
        registry: machine.failure,
        ..Failure::new(Step::Commit, error)
    })?;
    Ok(())
}

const NATIVE_MODE: &str = "--argus-taskmgr-native";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NativeFallbackPlan {
    ReturnError,
    ShellOpen,
    ElevateSelf,
}

fn native_fallback_plan(
    error: &TaskmgrError,
    elevated: bool,
    has_debugger: bool,
) -> NativeFallbackPlan {
    if elevated || error.os_code() != Some(ERROR_ELEVATION_REQUIRED.0) {
        return NativeFallbackPlan::ReturnError;
    }
    if has_debugger {
        NativeFallbackPlan::ElevateSelf
    } else {
        NativeFallbackPlan::ShellOpen
    }
}

fn has_ifeo_debugger() -> bool {
    registry::observe(registry::KEY).map_or(true, |found| found.debugger.is_some())
}

fn map_uac_error(err: crate::uac::Error) -> TaskmgrError {
    match err {
        crate::uac::Error::Shell(code) | crate::uac::Error::ExitCode(code) => {
            TaskmgrError::Service {
                issue: ServiceIssue::Os { code },
            }
        }
        crate::uac::Error::NoProcessHandle => TaskmgrError::HelperNotStarted,
        crate::uac::Error::Timeout => TaskmgrError::HelperBusy,
    }
}

/// Elevates `exe` with `flag` so the elevated child can start `taskmgr.exe`
/// past IFEO via `CreateProcessW(DEBUG_ONLY_THIS_PROCESS)` on Windows 10.
fn elevate_native(exe: &Path, flag: &str) -> Result<u32> {
    let directory = launch::system_directory()?;
    crate::uac::run(&crate::uac::Request {
        exe,
        parameters: flag,
        directory: Some(&directory),
        timeout_ms: 30_000,
        shell_stage: "taskManager native ShellExecuteExW (UAC)",
        exit_stage: None,
        collect_label: None,
    })
    .map_err(map_uac_error)
}

/// Opens the fixed Windows executable once, preserving replacement settings.
/// Runs locally, independently of service installation or authorization.
pub fn open_native() -> Result<()> {
    match launch::native() {
        Ok(native) => {
            // The marker for its elevated copy outlives the command.
            std::thread::spawn(move || native.wait());
            Ok(())
        }
        Err(error) => match native_fallback_plan(
            &error,
            argus_core::privilege::is_elevated(),
            has_ifeo_debugger(),
        ) {
            NativeFallbackPlan::ReturnError => Err(error),
            NativeFallbackPlan::ShellOpen => launch::shell_open_native(),
            NativeFallbackPlan::ElevateSelf => {
                let exe = std::env::current_exe()?;
                match elevate_native(&exe, NATIVE_MODE)? {
                    0 => Ok(()),
                    code => Err(TaskmgrError::HelperExited { code }),
                }
            }
        },
    }
}

/// Windows Task Manager from the launcher, which stays until its elevated
/// copy has been taken over.
fn launch_native() -> Result<()> {
    launch::native().map(launch::Native::wait)
}

#[derive(Debug, PartialEq, Eq)]
enum LauncherNativeOutcome {
    Started,
    SilentFailure,
    Alert(TaskmgrError),
}

fn classify_elevated_native(result: Result<u32>) -> LauncherNativeOutcome {
    match result {
        Ok(0) => LauncherNativeOutcome::Started,
        // The elevated launcher already logged and alerted on its own failure.
        Ok(_) => LauncherNativeOutcome::SilentFailure,
        Err(error) if error.os_code() == Some(ERROR_CANCELLED.0) => {
            LauncherNativeOutcome::SilentFailure
        }
        Err(error) => LauncherNativeOutcome::Alert(error),
    }
}

/// Runs native Task Manager from `argus-taskmgr-launcher.exe`, elevating
/// `--native` when Windows 10 rejects a limited-token `CreateProcessW` with
/// `ERROR_ELEVATION_REQUIRED` (740).
fn run_launcher_native() -> i32 {
    let outcome = match launch_native() {
        Ok(()) => LauncherNativeOutcome::Started,
        Err(error) => {
            if matches!(
                native_fallback_plan(&error, argus_core::privilege::is_elevated(), true),
                NativeFallbackPlan::ElevateSelf
            ) {
                log_fixed(
                    "Windows Task Manager requires elevation",
                    "elevating native launcher",
                );
                match std::env::current_exe().map_err(TaskmgrError::io) {
                    Ok(exe) => classify_elevated_native(elevate_native(&exe, "--native")),
                    Err(exe_error) => LauncherNativeOutcome::Alert(exe_error),
                }
            } else {
                LauncherNativeOutcome::Alert(error)
            }
        }
    };
    match outcome {
        LauncherNativeOutcome::Started => 0,
        LauncherNativeOutcome::SilentFailure => {
            log_fixed(
                "Windows Task Manager launch did not complete",
                "cancelled or reported by elevated launcher",
            );
            1
        }
        LauncherNativeOutcome::Alert(error) => {
            log_line("Windows Task Manager launch failed", &error);
            code(Err(error))
        }
    }
}

pub fn manage(action: ManageTaskmgrAction) -> std::result::Result<Status, Box<Failure>> {
    let check = |error| Box::new(Failure::new(Step::Check, error));
    let install_dir = crate::layout::root().ok();
    match action {
        ManageTaskmgrAction::Restore => {
            if let Ok(Some(crate::Reply::Done)) =
                crate::request(crate::Operation::RestoreTaskManager)
            {
                return status().map_err(check);
            }
            elevate(
                &std::env::current_exe().map_err(|e| check(e.into()))?,
                &[
                    MANAGE.into(),
                    "restore".into(),
                    security::current_sid()
                        .map_err(|code| TaskmgrError::service_code(code, install_dir.as_deref()))
                        .map_err(check)?,
                ],
            )?;
        }
        ManageTaskmgrAction::Enable => {
            let current = status().map_err(check)?;
            if !current.can_enable {
                let mut failure = check(TaskmgrError::NotAllowed);
                failure.state = Some(current.state);
                return Err(failure);
            }
            elevate(
                &std::env::current_exe().map_err(|e| check(e.into()))?,
                &[
                    MANAGE.into(),
                    "enable".into(),
                    security::current_sid()
                        .map_err(|code| TaskmgrError::service_code(code, install_dir.as_deref()))
                        .map_err(check)?,
                    std::process::id().to_string(),
                    launch::identity(unsafe {
                        windows::Win32::System::Threading::GetCurrentProcess()
                    })
                    .map_err(check)?
                    .to_string(),
                ],
            )?;
        }
    }
    status().map_err(check)
}

/// A failed maintenance helper leaves its `Failure` here, in the protected
/// folder beside the launcher, for the window that started it to show and log
/// (`elevate` reads it back). Only administrators can write the folder.
pub(super) const ERROR_FILE: &str = "taskmgr-error.json";

/// The helper's error from this run, if it left one.
fn helper_error(since: SystemTime) -> Option<Failure> {
    read_failure(&machine().ok()?.dir.join(ERROR_FILE), since)
}

pub(super) fn read_failure(path: &Path, since: SystemTime) -> Option<Failure> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() > 8 * 1024 || meta.modified().ok()? + Duration::from_secs(2) < since {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn elevate(exe: &Path, args: &[String]) -> std::result::Result<(), Box<Failure>> {
    let helper = |error| Box::new(Failure::new(Step::Helper, error));
    let started = SystemTime::now();
    let params = args.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    let directory = launch::system_directory().map_err(helper)?;
    let code = crate::uac::run(&crate::uac::Request {
        exe,
        parameters: &params,
        directory: Some(&directory),
        timeout_ms: 120_000,
        shell_stage: "taskManager ShellExecuteExW (UAC)",
        exit_stage: None,
        collect_label: None,
    })
    .map_err(|err| match err {
        // Windows's words for the code, as the system message this used to
        // carry said (a declined prompt included), but in the interface
        // language.
        crate::uac::Error::Shell(code) | crate::uac::Error::ExitCode(code) => {
            helper(TaskmgrError::Service {
                issue: ServiceIssue::Os { code },
            })
        }
        crate::uac::Error::NoProcessHandle => helper(TaskmgrError::HelperNotStarted),
        crate::uac::Error::Timeout => helper(TaskmgrError::HelperBusy),
    })?;
    if code == 0 {
        Ok(())
    } else {
        Err(Box::new(Failure::exited(code, helper_error(started))))
    }
}

fn alert(error: &str) {
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(wide(error).as_ptr()),
            PCWSTR(wide(&tr!("taskManager.alertTitle")).as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

fn code(result: Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) => {
            alert(&error.diagnostic());
            1
        }
    }
}

/// Exit code of a maintenance helper: its error goes back to the window that
/// started it; a message box only when it cannot be left there.
fn report(result: std::result::Result<(), Box<Failure>>) -> i32 {
    let Err(failure) = result else { return 0 };
    let written = serde_json::to_vec(&failure)
        .map_err(|e| e.to_string())
        .and_then(|bytes| {
            machine()
                .and_then(|m| registry::atomic_file(&m.dir, ERROR_FILE, &bytes))
                .map_err(|e| e.diagnostic().into_owned())
        });
    if written.is_err() {
        alert(&failure.error.diagnostic());
    }
    1
}

/// Appends a line to `taskmgr.log` beside Argus's own log. The launcher and
/// its probe have no window to report to, and a fallback to the system Task
/// Manager would otherwise leave no trace. Bounded; no paths or names.
pub(super) fn log_line(event: &'static str, error: &TaskmgrError) {
    log_fixed(event, &error.diagnostic());
}

/// Only fixed labels and typed numeric fields may reach this sink.
pub(super) fn log_fixed(event: &'static str, text: &str) {
    if cfg!(test) {
        return;
    }
    use std::io::Write;
    let Some(dir) = log_dir() else { return };
    let path = dir.join("taskmgr.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024) {
        let _ = fs::remove_file(&path);
    }
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let _ = writeln!(
            file,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {event}: {text}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
    }
}

/// Argus's log folder for the account this process runs as.
fn log_dir() -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    let raw =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) }.ok()?;
    let base = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Some(
        std::path::PathBuf::from(base.ok()?)
            .join(identifier())
            .join("logs")
            .join("diagnostics"),
    )
}

fn identifier() -> &'static str {
    if cfg!(debug_assertions) {
        "dev.argus.taskmanager.devbuild"
    } else {
        "dev.argus.taskmanager"
    }
}

pub fn run_mode(assets: Option<Assets>) -> Option<i32> {
    if let Some(assets) = assets {
        let _ = ASSETS.set(assets);
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [mode, action, owner, pid, created] if mode == MANAGE && action == "enable" => {
            clear_error();
            Some(report((|| {
                let check = |error| Box::new(Failure::new(Step::Check, error));
                let pid = pid
                    .parse()
                    .map_err(|_| check(TaskmgrError::InvalidCaller))?;
                let created = created
                    .parse()
                    .map_err(|_| check(TaskmgrError::InvalidInstance))?;
                let assets = assets.ok_or_else(|| check(TaskmgrError::NoLauncher))?;
                enable(owner, pid, created, assets)
            })()))
        }
        [mode, action, _owner] if mode == MANAGE && action == "restore" => {
            clear_error();
            Some(report(restore().map_err(|error| {
                Box::new(Failure::new(Step::Restore, error))
            })))
        }
        [mode] if mode == "--argus-taskmgr-uninstall" => Some(code(uninstall_guard())),
        [mode] if mode == NATIVE_MODE => Some(match launch_native() {
            Ok(()) => 0,
            Err(error) => {
                log_line("Windows Task Manager launch failed", &error);
                1
            }
        }),
        _ if args.first().is_some_and(|s| s == MANAGE) => Some(87),
        _ => None,
    }
}

/// A helper starts without an earlier run's error.
fn clear_error() {
    if let Ok(machine) = machine() {
        let Ok(Some(directory)) = crate::cleanup::Directory::open(&machine.dir) else {
            return;
        };
        let _ = directory.remove_file(ERROR_FILE);
    }
}

pub(crate) fn restore_for_cleanup() -> crate::util::Result<()> {
    match uninstall_guard() {
        Ok(()) => Ok(()),
        Err(error) => {
            log_line("portable cleanup task manager restore failed", &error);
            Err(crate::util::TASK_MANAGER_ACTIVE)
        }
    }
}

fn uninstall_guard() -> Result<()> {
    let machine = machine()?;
    if registry::observe(registry::KEY)?.debugger.as_ref() != Some(&replacement(&machine.dir)) {
        return Ok(());
    }
    if argus_core::privilege::is_elevated() {
        return restore();
    }
    manage(ManageTaskmgrAction::Restore)
        .map(|_| ())
        .map_err(|failure| failure.error)
}

pub fn launcher_main(admin_enabled: fn(&str) -> bool) -> i32 {
    argus_core::privilege::raise_self_priority();
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--probe-child") if args.len() == 1 => 0,
        Some("--probe-ui") if args.len() == 3 && valid_image(&args[1]) => {
            let result = (|| {
                let machine = machine()?;
                let map_code = |code| TaskmgrError::service_code(code, Some(&machine.dir));
                let _dir =
                    security::protect_directory(&machine.dir, &machine.dir).map_err(map_code)?;
                let image = machine.dir.join(&args[1]);
                let _image = security::protect_directory(&image, &machine.dir).map_err(map_code)?;
                ready::activate(&image, &args[2], ready::Activation::Probe)
            })();
            match result {
                Ok(()) => 0,
                Err(error) => {
                    log_line("enable check failed", &error);
                    1
                }
            }
        }
        Some("--native") if args.len() == 1 => run_launcher_native(),
        // The elevated copy that a Task Manager from `native` asked for. This
        // launcher is elevated too, so the Task Manager it starts stays.
        Some("--task-manager") if launch::relaunched_native() => {
            log_fixed("Windows Task Manager restarted elevated", "opening it");
            run_launcher_native()
        }
        Some("--task-manager") => {
            if unsafe { GetSystemMetrics(SM_CLEANBOOT) } != 0 {
                log_fixed(
                    "Safe Mode detected; opening Windows Task Manager",
                    "bypassing replacement",
                );
                return run_launcher_native();
            }
            let result = (|| {
                let machine = machine()?;
                let map_code = |code| TaskmgrError::service_code(code, Some(&machine.dir));
                let _dir =
                    security::protect_directory(&machine.dir, &machine.dir).map_err(map_code)?;
                let journal = machine.load()?.ok_or(TaskmgrError::RecordMissing)?;
                if journal.phase != Phase::Active {
                    return Err(TaskmgrError::NotActive);
                }
                let image = machine.dir.join(journal.image);
                let _image = security::protect_directory(&image, &machine.dir).map_err(map_code)?;
                ready::activate(
                    &image,
                    &journal.owner,
                    ready::Activation::Show {
                        identifier: identifier(),
                        admin_enabled,
                    },
                )
            })();
            match result {
                Ok(()) => 0,
                Err(error) => {
                    log_line("Argus launch failed; opening Windows Task Manager", &error);
                    run_launcher_native()
                }
            }
        }
        _ => 87,
    }
}

pub fn recover_main() -> i32 {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == ["--uninstall-check"] {
        let result = (|| {
            let machine = machine()?;
            if registry::observe(registry::KEY)?.debugger.as_ref()
                != Some(&replacement(&machine.dir))
            {
                return Ok(());
            }
            if argus_core::privilege::is_elevated() {
                restore()
            } else {
                elevate(&std::env::current_exe()?, &["--restore".into()])
                    .map_err(|failure| failure.error)
            }
        })();
        return code(result);
    }
    if args == ["--restore"] && argus_core::privilege::is_elevated() {
        return code(restore());
    }
    if args.is_empty() || args == ["--restore"] {
        return code(
            std::env::current_exe()
                .map_err(TaskmgrError::io)
                .and_then(|exe| {
                    elevate(&exe, &["--restore".into()]).map_err(|failure| failure.error)
                }),
        );
    }
    87
}

/// Emergency instructions left beside the launcher for whoever administers the
/// machine, in every language: the one who enabled the replacement may not be
/// the one who reads them.
pub(super) fn recovery_text() -> String {
    Locale::ALL
        .iter()
        .map(|&locale| text_in(locale, "taskManager.recoveryFile"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_error(code: u32) -> TaskmgrError {
        TaskmgrError::Service {
            issue: ServiceIssue::Os { code },
        }
    }

    #[test]
    fn elevation_required_routes_by_elevation_and_ifeo_state() {
        let err740 = os_error(ERROR_ELEVATION_REQUIRED.0);
        let err5 = os_error(5);

        assert_eq!(
            native_fallback_plan(&err740, false, false),
            NativeFallbackPlan::ShellOpen
        );
        assert_eq!(
            native_fallback_plan(&err740, false, true),
            NativeFallbackPlan::ElevateSelf
        );
        // Never recurse once elevated, and never elevate on unrelated errors.
        assert_eq!(
            native_fallback_plan(&err740, true, true),
            NativeFallbackPlan::ReturnError
        );
        assert_eq!(
            native_fallback_plan(&err740, true, false),
            NativeFallbackPlan::ReturnError
        );
        assert_eq!(
            native_fallback_plan(&err5, false, true),
            NativeFallbackPlan::ReturnError
        );
        assert_eq!(
            native_fallback_plan(&TaskmgrError::NoSystemDirectory, false, true),
            NativeFallbackPlan::ReturnError
        );
    }

    #[test]
    fn launcher_native_suppresses_duplicate_alert_on_cancel_or_child_error() {
        assert_eq!(
            classify_elevated_native(Ok(0)),
            LauncherNativeOutcome::Started
        );
        assert_eq!(
            classify_elevated_native(Ok(1)),
            LauncherNativeOutcome::SilentFailure
        );
        assert_eq!(
            classify_elevated_native(Err(os_error(ERROR_CANCELLED.0))),
            LauncherNativeOutcome::SilentFailure
        );
        let access_denied = os_error(5);
        assert_eq!(
            classify_elevated_native(Err(access_denied.clone())),
            LauncherNativeOutcome::Alert(access_denied)
        );
    }
}
