use std::fs::{self, OpenOptions};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use argus_core::i18n::{Locale, text_in};
use argus_core::tr;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::PCWSTR;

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
use crate::util::wide;
use crate::{security, util};

/// The launcher and recovery program this build carries, kept by `run_mode`
/// for a service update to bring an enabled replacement along (`follow_update`).
/// None in a development build.
pub(super) static ASSETS: OnceLock<Assets> = OnceLock::new();

pub(crate) fn launcher_asset() -> Option<&'static [u8]> {
    ASSETS.get().map(|a| a.0)
}

pub fn restore() -> Result<()> {
    if !argus_core::privilege::is_elevated() {
        return Err(tr!("taskManager.restoreNeedsAdmin"));
    }
    let machine = machine()?;
    if let Err(error) = restore_trusted(&machine) {
        // Enabling accepts only an empty Debugger value. If the directory or
        // journal was damaged later, deleting that exact Argus command is the
        // entire rollback; other values and subkeys remain untouched.
        restore_registration(&machine.dir)?;
        argus_core::diagnostics::warn(
            "task manager restored without runtime files",
            argus_core::diagnostics::failure(&error),
        );
    }
    Ok(())
}

pub(crate) fn restore_registration(dir: &Path) -> Result<()> {
    Ok(registry::remove_owned(registry::KEY, &replacement(dir))?)
}

fn restore_trusted(machine: &registry::Machine) -> Result<()> {
    let _parent = security::protect_directory(parent(&machine.dir)?).map_err(util::message)?;
    let _dir = security::protect_directory(&machine.dir).map_err(util::message)?;
    let _lock = lock(&machine.dir)?;
    probe::cleanup(&mut probe::System::new(&machine.dir), Step::ProbeLeftover)
        .map_err(|failure| failure.message)?;
    restore_for_maintenance(&machine.dir)?;
    sweep_images(machine);
    Ok(())
}

pub(crate) fn reconcile(dir: &Path) -> Result<()> {
    let machine = registry::Machine::new(dir.into());
    if dir.join(probe::RECORD).exists() {
        let _lock = lock(dir)?;
        probe::cleanup(&mut probe::System::new(dir), Step::ProbeLeftover)
            .map_err(|failure| failure.message)?;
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
    let check = |message| Box::new(Failure::new(Step::Check, message));
    if cfg!(debug_assertions) {
        return Err(check(tr!("taskManager.devBuild")));
    }
    if !argus_core::privilege::is_elevated() {
        return Err(check(tr!("taskManager.enableNeedsAdmin")));
    }
    security::validate_sid(owner)
        .map_err(util::message)
        .map_err(check)?;
    let mut machine = machine().map_err(check)?;
    let _parent = security::protect_directory(parent(&machine.dir).map_err(check)?)
        .map_err(util::message)
        .map_err(check)?;
    let _dir = security::protect_directory(&machine.dir)
        .map_err(util::message)
        .map_err(check)?;
    if crate::install::owner(&machine.dir)
        .map_err(util::message)
        .map_err(check)?
        != owner
    {
        return Err(check(tr!("taskManager.ownerMismatch")));
    }
    let _lock = lock(&machine.dir).map_err(check)?;
    restore_for_maintenance(&machine.dir).map_err(check)?;
    let live = machine.observe().map_err(check)?;
    if live.debugger.is_some() || live.filtered {
        return Err(check(tr!("taskManager.conflict")));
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
    if fs::read(&path).is_ok_and(|old| old == bytes) && security::protect_directory(&path).is_ok() {
        return Ok(());
    }
    registry::atomic_file(dir, name, bytes)
}

fn prepare(error: String) -> Box<Failure> {
    Box::new(Failure::new(
        Step::Prepare,
        tr!("taskManager.prepareFailed", error = error),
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
    (|| {
        // Source code and embedded helper bytes are from the explicitly elevated
        // GUI executable, not adjacent user-writable sidecar files.
        let source = fs::read(std::env::current_exe().map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        // A copy from a replacement restored since may still run: it keeps
        // another name until it exits, which a later sweep deletes.
        registry::swap_file(&machine.dir, image, &source)?.release();
        registry::atomic_file(&machine.dir, RECOVERY_TEXT, recovery_text().as_bytes())
    })()
    .map_err(prepare)?;
    let interface = |message| Box::new(Failure::new(Step::Interface, message));
    let probe = launch::probe_as_caller(
        &machine.dir.join(LAUNCHER),
        &["--probe-ui".into(), image.into(), owner.into()],
        caller,
        created,
        owner,
    )
    .map_err(|error| interface(tr!("taskManager.uiStartFailed", error = error)))?;
    // The launcher's own wait (`ready::activate`) and its start of the newly
    // written interface copy, which may wait for the file (`launch::BUSY_WAIT`).
    let budget = Duration::from_secs(15) + launch::BUSY_WAIT;
    if launch::exit_code(&probe, budget).map_err(interface)? != 0 {
        return Err(interface(tr!("taskManager.uiNotReady")));
    }
    let value = replacement(&machine.dir);
    state::enable(machine, owner.into(), image.into(), value).map_err(|message| Failure {
        cause: machine.refused,
        registry: machine.failure,
        ..Failure::new(Step::Commit, message)
    })?;
    Ok(())
}

/// Opens the fixed Windows executable once, preserving replacement settings.
/// Runs locally, independently of service installation or authorization.
pub fn open_native() -> Result<()> {
    let native = launch::native()?;
    // The marker for its elevated copy outlives the command.
    std::thread::spawn(move || native.wait());
    Ok(())
}

/// Windows Task Manager from the launcher, which stays until its elevated
/// copy has been taken over.
fn launch_native() -> Result<()> {
    launch::native().map(launch::Native::wait)
}

pub fn manage(action: &str) -> std::result::Result<Status, Box<Failure>> {
    let check = |message| Box::new(Failure::new(Step::Check, message));
    match action {
        "restore" => {
            if let Ok(Some(crate::Reply::Done)) =
                crate::request(crate::Operation::RestoreTaskManager)
            {
                return status().map_err(check);
            }
            elevate(
                &std::env::current_exe().map_err(|e| check(e.to_string()))?,
                &[
                    MANAGE.into(),
                    "restore".into(),
                    security::current_sid()
                        .map_err(util::message)
                        .map_err(check)?,
                ],
            )?;
        }
        "enable" => {
            let current = status().map_err(check)?;
            if !current.can_enable {
                let mut failure = check(tr!("taskManager.notAllowed"));
                failure.state = Some(current.state);
                return Err(failure);
            }
            elevate(
                &std::env::current_exe().map_err(|e| check(e.to_string()))?,
                &[
                    MANAGE.into(),
                    "enable".into(),
                    security::current_sid()
                        .map_err(util::message)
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
        _ => return Err(check(tr!("taskManager.notAllowed"))),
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
    let helper = |message| Box::new(Failure::new(Step::Helper, message));
    let started = SystemTime::now();
    let params = args
        .iter()
        .map(|s| launch::quote(s))
        .collect::<Vec<_>>()
        .join(" ");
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
        crate::uac::Error::ShellMessage(msg) | crate::uac::Error::ExitCodeMessage(msg) => {
            helper(msg)
        }
        crate::uac::Error::Shell(code) | crate::uac::Error::ExitCode(code) => {
            helper(util::message(code))
        }
        crate::uac::Error::NoProcessHandle => helper(tr!("taskManager.helperNotStarted")),
        crate::uac::Error::Timeout => helper(tr!("taskManager.helperBusy")),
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
            alert(&error);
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
            machine().and_then(|m| registry::atomic_file(&m.dir, ERROR_FILE, &bytes))
        });
    if written.is_err() {
        alert(&failure.message);
    }
    1
}

/// Appends a line to `taskmgr.log` beside Argus's own log. The launcher and
/// its probe have no window to report to, and a fallback to the system Task
/// Manager would otherwise leave no trace. Bounded; no paths or names.
pub(super) fn log_line(event: &'static str, error: &str) {
    let text = argus_core::diagnostics::failure(error);
    log_fixed(event, &text);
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
    let identifier = if cfg!(debug_assertions) {
        "dev.argus.taskmanager.devbuild"
    } else {
        "dev.argus.taskmanager"
    };
    Some(
        std::path::PathBuf::from(base.ok()?)
            .join(identifier)
            .join("logs")
            .join("diagnostics"),
    )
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
                let check = |message| Box::new(Failure::new(Step::Check, message));
                let pid = pid
                    .parse()
                    .map_err(|_| check(tr!("taskManager.invalidCaller")))?;
                let created = created
                    .parse()
                    .map_err(|_| check(tr!("taskManager.invalidInstance")))?;
                let assets = assets.ok_or_else(|| check(tr!("taskManager.noLauncher")))?;
                enable(owner, pid, created, assets)
            })()))
        }
        [mode, action, _owner] if mode == MANAGE && action == "restore" => {
            clear_error();
            Some(report(restore().map_err(|message| {
                Box::new(Failure::new(Step::Restore, message))
            })))
        }
        [mode] if mode == "--argus-taskmgr-uninstall" => Some(code(uninstall_guard())),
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

fn uninstall_guard() -> Result<()> {
    let machine = machine()?;
    if registry::observe(registry::KEY)?.debugger.as_ref() != Some(&replacement(&machine.dir)) {
        return Ok(());
    }
    if argus_core::privilege::is_elevated() {
        return restore();
    }
    manage("restore")
        .map(|_| ())
        .map_err(|failure| failure.message)
}

pub fn launcher_main() -> i32 {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--probe-child") if args.len() == 1 => 0,
        Some("--probe-ui") if args.len() == 3 && valid_image(&args[1]) => {
            let result = (|| {
                let machine = machine()?;
                let _dir = security::protect_directory(&machine.dir).map_err(util::message)?;
                let image = machine.dir.join(&args[1]);
                let _image = security::protect_directory(&image).map_err(util::message)?;
                ready::activate(&image, &args[2], true)
            })();
            match result {
                Ok(()) => 0,
                Err(error) => {
                    log_line("enable check failed", &error);
                    1
                }
            }
        }
        Some("--native") if args.len() == 1 => code(launch_native()),
        // The elevated copy that a Task Manager from `native` asked for. This
        // launcher is elevated too, so the Task Manager it starts stays.
        Some("--task-manager") if launch::relaunched_native() => {
            log_fixed("Windows Task Manager restarted elevated", "opening it");
            let native = launch_native();
            if let Err(error) = &native {
                log_line("Windows Task Manager launch failed", error);
            }
            code(native)
        }
        Some("--task-manager") => {
            let result = (|| {
                let machine = machine()?;
                let _dir = security::protect_directory(&machine.dir).map_err(util::message)?;
                let journal = machine
                    .load()?
                    .ok_or_else(|| tr!("taskManager.recordMissing"))?;
                if journal.phase != Phase::Active {
                    return Err(tr!("taskManager.notActive"));
                }
                let image = machine.dir.join(journal.image);
                let _image = security::protect_directory(&image).map_err(util::message)?;
                ready::activate(&image, &journal.owner, false)
            })();
            match result {
                Ok(()) => 0,
                Err(error) => {
                    log_line("Argus launch failed; opening Windows Task Manager", &error);
                    let native = launch_native();
                    if let Err(error) = &native {
                        log_line("Windows Task Manager launch failed", error);
                    }
                    code(native)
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
                elevate(
                    &std::env::current_exe().map_err(|e| e.to_string())?,
                    &["--restore".into()],
                )
                .map_err(|failure| failure.message)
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
                .map_err(|e| e.to_string())
                .and_then(|exe| {
                    elevate(&exe, &["--restore".into()]).map_err(|failure| failure.message)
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
