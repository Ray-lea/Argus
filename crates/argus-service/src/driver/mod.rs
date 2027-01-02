//! One explicit settings action prepares the official PawnIO driver. No
//! installer URL, executable path or service name is accepted from IPC/CLI.
mod device;
mod legacy;
mod package;
mod plan;
mod probe;
mod store;

use std::borrow::Cow;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::INFINITE;
use windows::core::PCWSTR;

use crate::util::{Handle, Result, io, wide, win};
use crate::{security, util};
use plan::{
    Plan, current_plan, finish_preparation, install_or_repair, installer_exit,
    migrate_then_install, normalize_installer_exit, package_version, reinstall, start_precheck,
};
use probe::{Inspection, inspect_with_trace, open, program_files, protect_setup_path, state};

pub use probe::diagnostic_status;
pub(crate) use probe::{cached_running_device_version, device_version};

/// Embedded PawnIO sensor modules target x86_64 MSR/SMU/LPC interfaces only.
/// The PawnIO driver itself ships ARM64 builds, but each embedded module's
/// `main()` returns `STATUS_NOT_SUPPORTED` unless `get_arch()` is x64. The only
/// official ARM64 module (ARMMSR, as of PawnIO.Modules 0.2.12) allows reading
/// just `MIDR_EL1`, the CPU identity the registry already provides.
pub const SUPPORTED: bool = cfg!(target_arch = "x86_64");

/// Whether the privileged service can supply CPU sensor frames on this
/// target: PawnIO modules on x86_64, or the fixed ACPI thermal-zone reader on
/// ARM64. The PawnIO driver itself is still x86_64 only.
pub const SENSORS_SUPPORTED: bool = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"));

pub(crate) const MANAGE_ARG: &str = "--argus-sensor-driver-manage";
/// As `MANAGE_ARG`, after the user agreed to replace a PawnIO registration
/// other software made outside the official folders (`ensure_ready`).
pub(crate) const REPLACE_ARG: &str = "--argus-sensor-driver-replace";
/// Run by the NSIS uninstaller after the other helpers; see `remove_setup_folder`.
pub(crate) const CLEANUP_ARG: &str = "--argus-sensor-setup-remove";
/// Under Program Files: this setup's lock and staging folders, and the
/// failure reports of every elevated helper (`diagnostics`).
const SETUP_LOCK: &str = "install.lock";
const INSTALLER: &str = "PawnIO_setup.exe";
const LEGACY_INSTALLER: &str = "PawnIO_legacy_setup.exe";
const DOWNLOAD_FAILED: u32 = 0x2000_0101;
const PACKAGE_INVALID: u32 = 0x2000_0102;
const SIGNATURE_INVALID: u32 = 0x2000_0103;
const FOREIGN_DRIVER: u32 = 0x2000_0104;
const FOREIGN_DRIVER_SERVICE_TYPE: u32 = 0x2000_0110;
const FOREIGN_DRIVER_DRIVER_PATH: u32 = 0x2000_0111;
const FOREIGN_DRIVER_THIRD_PARTY_LOCATION: u32 = 0x2000_0112;
const FOREIGN_DRIVER_IDENTITY: u32 = 0x2000_0113;
const NOT_READY: u32 = 0x2000_0105;
const UNSUPPORTED: u32 = 50;
const UNSAFE_DRIVER_PATH: u32 = 0x2000_0106;
const WRITABLE_DRIVER_STORE: u32 = 0x2000_0107;
const UNSAFE_SETUP_PATH: u32 = 0x2000_0108;
const LEGACY_LAYOUT: u32 = 0x2000_0109;
const DEVICE_DISABLED: u32 = 0x2000_010a;
const MISSING_DRIVER_IMAGE: u32 = 0x2000_010b;
const STORE_IMAGE_MISSING: u32 = 0x2000_010c;
const DRIVER_LOAD_FAILED: u32 = 0x2000_010d;
const INSTALL_CONFLICT: u32 = 0x2000_010e;
const NEWER_INSTALLED: u32 = 0x2000_010f;
const UNSAFE_DRIVER_PATH_BASE: u32 = 0x2000_0120;
const REBOOT_REQUIRED: u32 = 3010;
const MIN_VERSION: (u32, u32, u32, u32) = (2, 2, 0, 0);
const MIN_DEVICE_VERSION: u32 = (MIN_VERSION.0 << 16) | (MIN_VERSION.1 << 8) | MIN_VERSION.2;
const INSTALL_ARGS: [&str; 2] = ["-install", "-silent"];
const UNINSTALL_ARGS: [&str; 2] = ["-uninstall", "-silent"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ForeignDriverReason {
    ServiceType,
    DriverPath,
    ThirdPartyLocation,
    VersionIdentity,
}

impl ForeignDriverReason {
    fn code(self) -> u32 {
        match self {
            Self::ServiceType => FOREIGN_DRIVER_SERVICE_TYPE,
            Self::DriverPath => FOREIGN_DRIVER_DRIVER_PATH,
            Self::ThirdPartyLocation => FOREIGN_DRIVER_THIRD_PARTY_LOCATION,
            Self::VersionIdentity => FOREIGN_DRIVER_IDENTITY,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DriverError {
    Unsupported,
    ServiceRequired,
    Download,
    PackageInvalid,
    SignatureInvalid,
    ForeignDriver {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<ForeignDriverReason>,
    },
    NotReady,
    UnsafeDriverPath {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<util::UnsafeReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<u32>,
    },
    WritableDriverStore,
    UnsafeSetupPath,
    LegacyLayout,
    DeviceDisabled,
    StoreImageMissing,
    DriverLoadFailed,
    InstallConflict,
    NewerInstalled,
    MissingDriverImage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Cancelled,
    StartTimeout,
    DriverInUse {
        code: u32,
    },
    Reboot {
        code: Option<u32>,
    },
    Service {
        issue: util::ServiceIssue,
    },
    Text {
        message: String,
    },
}

impl DriverError {
    pub fn diagnostic(&self) -> Cow<'static, str> {
        match self {
            Self::Unsupported => "kernel sensor driver unsupported on this architecture".into(),
            Self::ServiceRequired => "privileged service required for kernel sensor driver".into(),
            Self::Download => argus_core::diagnostics::code(DOWNLOAD_FAILED).into(),
            Self::PackageInvalid => argus_core::diagnostics::code(PACKAGE_INVALID).into(),
            Self::SignatureInvalid => argus_core::diagnostics::code(SIGNATURE_INVALID).into(),
            Self::ForeignDriver { reason } => argus_core::diagnostics::code(
                reason.map_or(FOREIGN_DRIVER, ForeignDriverReason::code),
            )
            .into(),
            Self::NotReady => argus_core::diagnostics::code(NOT_READY).into(),
            Self::UnsafeDriverPath {
                code: Some(code), ..
            } => argus_core::diagnostics::code(*code).into(),
            Self::UnsafeDriverPath { .. } => {
                argus_core::diagnostics::code(UNSAFE_DRIVER_PATH).into()
            }
            Self::WritableDriverStore => {
                argus_core::diagnostics::code(WRITABLE_DRIVER_STORE).into()
            }
            Self::UnsafeSetupPath => argus_core::diagnostics::code(UNSAFE_SETUP_PATH).into(),
            Self::LegacyLayout => argus_core::diagnostics::code(LEGACY_LAYOUT).into(),
            Self::DeviceDisabled => argus_core::diagnostics::code(DEVICE_DISABLED).into(),
            Self::StoreImageMissing => argus_core::diagnostics::code(STORE_IMAGE_MISSING).into(),
            Self::DriverLoadFailed => argus_core::diagnostics::code(DRIVER_LOAD_FAILED).into(),
            Self::InstallConflict => argus_core::diagnostics::code(INSTALL_CONFLICT).into(),
            Self::NewerInstalled => argus_core::diagnostics::code(NEWER_INSTALLED).into(),
            Self::MissingDriverImage { .. } => {
                argus_core::diagnostics::code(MISSING_DRIVER_IMAGE).into()
            }
            Self::Cancelled => argus_core::diagnostics::code(1223).into(),
            Self::StartTimeout => argus_core::diagnostics::code(1460).into(),
            Self::DriverInUse { code } => argus_core::diagnostics::code(*code).into(),
            Self::Reboot { code } => {
                argus_core::diagnostics::code(code.unwrap_or(REBOOT_REQUIRED)).into()
            }
            Self::Service { issue } => issue.diagnostic(),
            Self::Text { .. } => "external error".into(),
        }
    }

    /// Other software registered PawnIO outside the official folders: the
    /// user may have the official setup replace it (`ensure_ready(true)`).
    pub fn replaceable(&self) -> bool {
        matches!(
            self,
            Self::ForeignDriver {
                reason: Some(ForeignDriverReason::ThirdPartyLocation)
            }
        )
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.diagnostic())
    }
}

fn error_from_code(code: u32, install_dir: Option<&Path>) -> DriverError {
    let windows = probe::windows_dir().ok();
    let missing_image = (code == MISSING_DRIVER_IMAGE)
        .then(|| {
            let windows = windows.as_deref()?;
            let programs = install_dir
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .or_else(|| probe::program_files().ok())?;
            probe::registered_image_path(windows, &programs)
        })
        .flatten();
    error_from_code_with_context(
        code,
        windows.as_deref(),
        install_dir,
        missing_image.as_deref(),
    )
}

#[cfg(test)]
fn error_from_code_with_roots(
    code: u32,
    windows: Option<&Path>,
    install_dir: Option<&Path>,
) -> DriverError {
    error_from_code_with_context(code, windows, install_dir, None)
}

fn error_from_code_with_context(
    code: u32,
    windows: Option<&Path>,
    install_dir: Option<&Path>,
    missing_image: Option<&Path>,
) -> DriverError {
    if let Some((target, reason)) = probe::decode_unsafe_driver_path(code) {
        let programs = install_dir.and_then(Path::parent);
        let path = target
            .display_path(windows, programs)
            .map(|path| path.display().to_string());
        return DriverError::UnsafeDriverPath {
            reason: Some(reason),
            item: Some(target.is_item()),
            path,
            code: Some(code),
        };
    }
    match code {
        DOWNLOAD_FAILED => DriverError::Download,
        PACKAGE_INVALID => DriverError::PackageInvalid,
        SIGNATURE_INVALID => DriverError::SignatureInvalid,
        FOREIGN_DRIVER => DriverError::ForeignDriver { reason: None },
        FOREIGN_DRIVER_SERVICE_TYPE => DriverError::ForeignDriver {
            reason: Some(ForeignDriverReason::ServiceType),
        },
        FOREIGN_DRIVER_DRIVER_PATH => DriverError::ForeignDriver {
            reason: Some(ForeignDriverReason::DriverPath),
        },
        FOREIGN_DRIVER_THIRD_PARTY_LOCATION => DriverError::ForeignDriver {
            reason: Some(ForeignDriverReason::ThirdPartyLocation),
        },
        FOREIGN_DRIVER_IDENTITY => DriverError::ForeignDriver {
            reason: Some(ForeignDriverReason::VersionIdentity),
        },
        NOT_READY => DriverError::NotReady,
        UNSAFE_DRIVER_PATH => DriverError::UnsafeDriverPath {
            reason: None,
            item: None,
            path: None,
            code: Some(UNSAFE_DRIVER_PATH),
        },
        WRITABLE_DRIVER_STORE => DriverError::WritableDriverStore,
        UNSAFE_SETUP_PATH => DriverError::UnsafeSetupPath,
        LEGACY_LAYOUT => DriverError::LegacyLayout,
        DEVICE_DISABLED => DriverError::DeviceDisabled,
        STORE_IMAGE_MISSING => DriverError::StoreImageMissing,
        DRIVER_LOAD_FAILED => DriverError::DriverLoadFailed,
        INSTALL_CONFLICT => DriverError::InstallConflict,
        NEWER_INSTALLED => DriverError::NewerInstalled,
        MISSING_DRIVER_IMAGE => DriverError::MissingDriverImage {
            path: missing_image.map(|path| path.display().to_string()),
        },
        1223 => DriverError::Cancelled,
        1460 => DriverError::StartTimeout,
        1061 | 1062 => DriverError::DriverInUse { code },
        1072 => DriverError::Reboot { code: Some(code) },
        REBOOT_REQUIRED | 1641 => DriverError::Reboot { code: None },
        _ => DriverError::Service {
            issue: util::issue(code, install_dir),
        },
    }
}

fn start() -> Result<()> {
    let service =
        open(SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS | SERVICE_START)?.ok_or(NOT_READY)?;
    let mut trace = Inspection::default();
    let _pins = inspect_with_trace(&service, &mut trace)
        .and_then(|(plan, pins)| start_precheck(plan).map(|()| pins))
        .inspect_err(|code| {
            argus_core::diagnostics::warn(
                "PawnIO startup precheck",
                format!(
                    "{}; {}",
                    argus_core::diagnostics::code(*code),
                    trace.summary(&Err(*code))
                ),
            );
        })?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut attempted = false;
    loop {
        let status = util::stage("PawnIO QueryServiceStatusEx", state(&service))?;
        if status.dwCurrentState == SERVICE_RUNNING
            && device_version().is_some_and(|v| v >= MIN_DEVICE_VERSION)
        {
            return Ok(());
        }
        if status.dwCurrentState == SERVICE_STOPPED {
            if !attempted {
                if let Err(error) = unsafe { StartServiceW(service.0, None) } {
                    let code = win(error);
                    if code != 1056 {
                        argus_core::diagnostics::warn(
                            "PawnIO StartServiceW",
                            argus_core::diagnostics::code(code),
                        );
                        return Err(code);
                    }
                }
                attempted = true;
                continue;
            }
            return Err(if status.dwWin32ExitCode == 0 {
                NOT_READY
            } else {
                status.dwWin32ExitCode
            });
        }
        if Instant::now() >= deadline {
            argus_core::diagnostics::warn(
                "PawnIO startup timeout",
                format!(
                    "state={}; win32_exit={}; service_exit={}; checkpoint={}; wait_hint_ms={}",
                    status.dwCurrentState.0,
                    status.dwWin32ExitCode,
                    status.dwServiceSpecificExitCode,
                    status.dwCheckPoint,
                    status.dwWaitHint
                ),
            );
            return Err(1460);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn protected_dir(path: &Path) -> Result<Handle> {
    let descriptor = security::directory_descriptor()?;
    if let Err(error) = unsafe {
        CreateDirectoryW(
            PCWSTR(wide(&path.to_string_lossy()).as_ptr()),
            Some(&descriptor.attributes()),
        )
    } {
        let code = win(error);
        if code != 183 {
            return Err(code);
        }
    }
    protect_setup_path(path)
}

fn stage_package(path: &Path, bytes: &[u8], manifest: &package::Manifest) -> Result<std::fs::File> {
    let mut file = util::file_stage(
        "PawnIO staging file creation",
        path,
        crate::layout::new_protected_file(path),
    )?;
    util::file_stage(
        "PawnIO staging write/sync",
        path,
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(io),
    )?;
    drop(file);
    util::file_stage(
        "PawnIO staged package verification",
        path,
        package::verify(path, manifest),
    )
}

type InstallerExits = std::cell::RefCell<Vec<(&'static str, u32)>>;

fn run_installer(
    path: &Path,
    args: &[&str],
    legacy: bool,
    attempts: &InstallerExits,
) -> Result<()> {
    // Never kill an installer mid-operation or delete its executable while running.
    let directory = path.parent().ok_or(87u32)?;
    let code = util::file_stage(
        "PawnIO installer process",
        path,
        Command::new(path)
            .args(args)
            .current_dir(directory)
            // 2.0.1 renames removed files into TEMP, which must be on the same
            // volume as Program Files. Only this child gets the protected TEMP.
            .env("TEMP", directory)
            .env("TMP", directory)
            .creation_flags(0x08000000)
            .status()
            .map_err(io),
    )?
    .code();
    let action = if legacy {
        "legacy uninstall"
    } else if args == UNINSTALL_ARGS {
        "uninstall"
    } else {
        "install"
    };
    attempts
        .borrow_mut()
        .push((action, code.unwrap_or(31) as u32));
    installer_exit(normalize_installer_exit(code, legacy))
}

/// Stops a driver other software registered before the official setup takes
/// its registration over, so that the official driver loads without a
/// restart. One that cannot stop (still in use, or loaded for a PnP node) is
/// left to the setup, which then asks for a restart (3010). Its file is never
/// started, changed or removed.
fn stop_for_replacement() {
    let Ok(Some(service)) = open(SERVICE_STOP | SERVICE_QUERY_STATUS) else {
        return;
    };
    let mut status = SERVICE_STATUS::default();
    if let Err(error) = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) } {
        let code = win(error);
        // 1062: not running.
        if code != 1062 {
            argus_core::diagnostics::warn(
                "PawnIO replacement stop",
                argus_core::diagnostics::code(code),
            );
        }
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match state(&service) {
            Ok(status) if status.dwCurrentState != SERVICE_STOPPED => {}
            _ => return,
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    argus_core::diagnostics::warn("PawnIO replacement stop", "still stopping after 10 s");
}

fn install_package(
    root: &Path,
    migrate: bool,
    replace: bool,
    attempts: &InstallerExits,
) -> Result<()> {
    // Acquire both payloads before touching a working legacy installation.
    let bytes = package::download(package::manifest())?;
    let legacy_bytes = migrate
        .then(|| package::download(package::legacy_manifest()))
        .transpose()?;
    let id = unsafe { CoCreateGuid() }.map_err(win)?;
    let directory = root.join(format!("{id:?}"));
    let guard = protected_dir(&directory)?;
    let installer = directory.join(INSTALLER);
    let legacy_installer = directory.join(LEGACY_INSTALLER);
    let result = (|| {
        let _verified = stage_package(&installer, &bytes, package::manifest())?;
        let uninstall = || run_installer(&installer, &UNINSTALL_ARGS, false, attempts);
        let install = || {
            install_or_repair(
                || run_installer(&installer, &INSTALL_ARGS, false, attempts),
                uninstall,
                || legacy::registration().ok().flatten(),
                package_version(),
            )
        };
        if let Some(bytes) = legacy_bytes {
            let _legacy_verified =
                stage_package(&legacy_installer, &bytes, package::legacy_manifest())?;
            // Other monitoring software can change the shared service while downloading.
            // Recheck its type, full driver digest, protected path and uninstall metadata.
            // Release driver path pins before the official uninstaller removes those files.
            if current_plan()? != Plan::MigrateLegacy {
                return Err(LEGACY_LAYOUT);
            }
            legacy::protect_installation(&program_files()?)?;
            migrate_then_install(
                || run_installer(&legacy_installer, &UNINSTALL_ARGS, true, attempts),
                || match open(SERVICE_QUERY_STATUS) {
                    Ok(service) => Ok(service.is_none()),
                    Err(1072) => Ok(false),
                    Err(error) => Err(error),
                },
                install,
            )
        } else {
            // Rechecked: other software may have repaired the node meanwhile.
            match current_plan() {
                Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION) if replace => {
                    plan::check_registration(Plan::Install, legacy::registration)?;
                    stop_for_replacement();
                    install()
                }
                plan => match plan? {
                    Plan::Install | Plan::RepairMissingImage => install(),
                    Plan::Reinstall => reinstall(uninstall, install),
                    Plan::Ready | Plan::Start => Ok(()),
                    Plan::MigrateLegacy => Err(LEGACY_LAYOUT),
                },
            }
        }
    })();
    let _ = fs::remove_file(&legacy_installer);
    let _ = fs::remove_file(&installer);
    drop(guard);
    let _ = fs::remove_dir(&directory);
    result
}

/// `replace`: the user agreed to replace a registration other software made
/// outside the official folders (`REPLACE_ARG`).
pub(crate) fn run_helper(replace: bool) -> Result<()> {
    if !SUPPORTED {
        return Err(UNSUPPORTED);
    }
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    let programs = program_files()?;
    let _parent = util::file_stage(
        "PawnIO setup parent",
        &programs,
        protect_setup_path(&programs),
    )?;
    // The protected folder, which the setup may make before the service does.
    let base = crate::layout::root()?;
    let _base = util::file_stage("PawnIO setup parent", &base, protected_dir(&base))?;
    let root = crate::layout::setup()?;
    let pin = util::file_stage("PawnIO setup directory", &root, protected_dir(&root))?;
    let lock = util::file_stage(
        "PawnIO setup lock",
        &root.join(SETUP_LOCK),
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join(SETUP_LOCK))
            .map_err(io),
    )?;
    let result = preparation_plan(replace).and_then(|plan| {
        let migrate = plan == Plan::MigrateLegacy;
        let attempts = InstallerExits::default();
        let mut before = None;
        let result = finish_preparation(
            plan,
            || {
                before = Some(store::snapshot());
                install_package(&root, migrate, replace, &attempts)
            },
            start,
        );
        let attempts = attempts.into_inner();
        if let Some(before) = before
            && (result.is_err() || attempts.iter().any(|(_, code)| *code != 0))
        {
            let after = store::snapshot();
            argus_core::diagnostics::warn("PawnIO installation", format!(
                "plan={plan:?}; before=[{before}]; raw_exits={attempts:?}; after=[{after}]; result={result:?}"
            ));
        }
        result
    });
    drop(lock);
    drop(pin);
    drop(_base);
    release_setup_folder(&root);
    result
}

/// Leaves no folder behind once a setup is over, nor the protected folder
/// when the setup alone made it. Another Argus that took the lock meanwhile,
/// a staging folder an interrupted setup left or a report the host has yet to
/// read keeps it; the uninstaller removes those.
fn release_setup_folder(root: &Path) {
    if let Ok(Some(directory)) = crate::cleanup::Directory::open(root)
        && directory.remove_file(SETUP_LOCK).is_ok()
        && directory.remove_empty().is_ok()
    {
        remove_empty_parent(root);
    }
}

fn remove_empty_parent(root: &Path) {
    if let Some(parent) = root.parent()
        && let Ok(Some(parent)) = crate::cleanup::Directory::open(parent)
    {
        let _ = parent.remove_empty();
    }
}

/// For the uninstaller, after every other helper: once Argus is gone nothing
/// reads the failure reports or an interrupted setup's staging folder. Removes
/// those and the lock by name, then the folder if empty, then the protected
/// folder if nothing else is left in it; unknown files stay, and a setup
/// still running in another session keeps everything.
pub(crate) fn remove_setup_folder() -> Result<()> {
    if !argus_core::privilege::is_elevated() {
        return Err(5);
    }
    let setup = crate::layout::setup()?;
    let result = remove_setup_folder_in(&setup);
    remove_empty_parent(&setup);
    result
}

fn remove_setup_folder_in(root: &Path) -> Result<()> {
    let Some(directory) = crate::cleanup::Directory::open(root)? else {
        return Ok(());
    };
    // Every setup holds its lock for the whole run, so an absent lock means
    // none is running. Removal never creates the lock, and never opens or
    // acts through a link planted in its place.
    let lock = match directory.lock(SETUP_LOCK, false) {
        Ok(lock) => lock,
        Err(32) => return Ok(()),
        Err(code) => return Err(code),
    };
    for entry in fs::read_dir(root).map_err(io)? {
        let entry = entry.map_err(io)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        // is_dir() is false for links and junctions: never entered, only removed by name.
        let kind = entry.file_type().map_err(io)?;
        if kind.is_dir() && util::valid_guid(&name) {
            if let Some(staging) = crate::cleanup::Directory::open(&entry.path())? {
                staging.remove_file(INSTALLER)?;
                staging.remove_file(LEGACY_INSTALLER)?;
                staging.remove_empty()?;
            }
        } else if !kind.is_dir() && crate::diagnostics::report_name(&name) {
            directory.remove_file(&name)?;
        }
    }
    drop(lock);
    directory.remove_file(SETUP_LOCK)?;
    directory.remove_empty()
}

/// Called only when the settings switch is explicitly turned on. Only this
/// action may migrate a shared driver; saved preferences never trigger UAC.
fn preparation_plan(replace: bool) -> Result<Plan> {
    match current_plan() {
        Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION) if replace => {
            plan::check_registration(Plan::Install, legacy::registration)
        }
        plan => plan,
    }
}

/// `replace` only after the user agreed to replace the registration that
/// `DriverError::replaceable` reported; the official setup then takes it over.
pub fn ensure_ready(replace: bool) -> std::result::Result<(), DriverError> {
    if !SENSORS_SUPPORTED {
        return Err(DriverError::Unsupported);
    }
    require_service()?;
    if !SUPPORTED {
        // ARM64 reads verified ACPI thermal zones through the service only.
        let _ = replace;
        return Ok(());
    }
    let install_dir = crate::layout::root().ok();
    let map_code = |code| error_from_code(code, install_dir.as_deref());
    if preparation_plan(replace).map_err(map_code)? == Plan::Ready {
        return Ok(());
    }
    elevate_and_prepare(install_dir.as_deref(), replace)?;
    if current_plan().map_err(map_code)? != Plan::Ready {
        return Err(DriverError::NotReady);
    }
    require_service()
}

fn require_service() -> std::result::Result<(), DriverError> {
    let install_dir = crate::layout::root().ok();
    let service = crate::status().map_err(|issue| DriverError::Service { issue })?;
    let _ = install_dir;
    if service.state != crate::ServiceState::Running
        || !service.authorized
        || service.error.is_some()
    {
        argus_core::diagnostics::warn(
            "kernel sensor service prerequisite",
            format!(
                "state={}; authorized={}; issue={}",
                service.state,
                service.authorized,
                crate::status_issue(&service).as_deref().unwrap_or("none")
            ),
        );
        return Err(DriverError::ServiceRequired);
    }
    Ok(())
}

fn elevate_and_prepare(
    install_dir: Option<&Path>,
    replace: bool,
) -> std::result::Result<(), DriverError> {
    let map_code = |code| error_from_code(code, install_dir);
    if argus_core::privilege::is_elevated() {
        run_helper(replace).map_err(map_code)?;
    } else {
        let executable = std::env::current_exe().map_err(|error| DriverError::Service {
            issue: util::ServiceIssue::Os {
                code: error.raw_os_error().map_or(87, |code| code as u32),
            },
        })?;
        let directory = program_files().map_err(map_code)?;
        let code = crate::uac::run(&crate::uac::Request {
            exe: &executable,
            parameters: if replace { REPLACE_ARG } else { MANAGE_ARG },
            directory: Some(&directory),
            timeout_ms: INFINITE,
            shell_stage: "PawnIO ShellExecuteExW (UAC)",
            exit_stage: Some("PawnIO GetExitCodeProcess"),
            collect_label: Some("PawnIO elevated preparation"),
        })
        .map_err(|err| match err {
            crate::uac::Error::Shell(code) | crate::uac::Error::ExitCode(code) => map_code(code),
            crate::uac::Error::NoProcessHandle | crate::uac::Error::Timeout => map_code(6),
        })?;
        if code != 0 {
            return Err(map_code(code));
        }
    }
    Ok(())
}

/// Read-only verification for the developer probe; never launches the file.
pub fn verify_installer(path: &Path) -> std::result::Result<&'static str, DriverError> {
    package::verify(path, package::manifest()).map_err(|code| error_from_code(code, None))?;
    Ok(package::version())
}

/// Exercises the real HTTPS download and digest check without writing or running it.
pub fn verify_installer_download() -> std::result::Result<&'static str, DriverError> {
    package::download(package::manifest()).map_err(|code| error_from_code(code, None))?;
    Ok(package::version())
}

#[cfg(test)]
mod tests {
    use super::plan::{
        missing_image_plan, missing_node_plan, package_version, parse_version, plan,
        reuse_or_inspect, start_precheck,
    };
    use super::probe::{
        DriverPathTarget, Inspection, PinnedImage, check_original_filename, check_service_type,
        decode_unsafe_driver_path, driver_path_error, image_path, image_version, pin_image_with,
        protect_setup_path, service_device_version, unsafe_driver_path_code,
    };
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn arm64_never_probes_or_installs_pawnio() {
        if !SUPPORTED {
            assert_eq!(run_helper(false), Err(UNSUPPORTED));
            assert_eq!(run_helper(true), Err(UNSUPPORTED));
            assert_eq!(super::probe::running_device_version(), None);
            assert_eq!(cached_running_device_version(), None);
        }
    }

    #[test]
    #[ignore = "Read-only check of the locally installed PawnIO driver"]
    fn installed_driver_preflight() {
        let plan = current_plan().unwrap();
        assert!(matches!(plan, Plan::Ready | Plan::Start));
        println!("{}", diagnostic_status());
    }

    #[test]
    #[ignore = "Read-only query through the updated, authorized local privileged service"]
    fn running_driver_version_is_readable_through_service_without_elevation() {
        assert!(!argus_core::privilege::is_elevated());
        let version = service_device_version()
            .unwrap()
            .expect("running PawnIO device version");
        assert!(version >= MIN_DEVICE_VERSION);
        println!("PawnIO device version: {version:#010x}");
        assert_eq!(current_plan(), Ok(Plan::Ready));
    }

    #[test]
    fn running_driver_reuse_does_not_require_a_writable_driver_store_repair() {
        for version in [MIN_DEVICE_VERSION, 0x0003_0000] {
            assert_eq!(
                reuse_or_inspect(
                    true,
                    Some(version),
                    &mut Inspection::default(),
                    |_| Ok(()),
                    |_| panic!("loaded device reuse must not inspect or change disk permissions"),
                ),
                Ok(Plan::Ready)
            );
        }
        // Old or unavailable devices still require the protected image path.
        for (running, version) in [
            (true, None),
            (true, Some(0x0002_0001)),
            (true, Some(0x0002_0100)),
            (false, Some(MIN_DEVICE_VERSION)),
        ] {
            assert_eq!(
                reuse_or_inspect(
                    running,
                    version,
                    &mut Inspection::default(),
                    |_| panic!("no compatible running device"),
                    |_| Err(WRITABLE_DRIVER_STORE),
                ),
                Err(WRITABLE_DRIVER_STORE)
            );
        }
    }

    #[test]
    fn running_driver_reuse_preserves_device_and_service_failures() {
        for code in [DEVICE_DISABLED, REBOOT_REQUIRED, NOT_READY, 5] {
            assert_eq!(
                reuse_or_inspect(
                    true,
                    Some(MIN_DEVICE_VERSION),
                    &mut Inspection::default(),
                    |_| Err(code),
                    |_| panic!("a failed live device must not trigger installation or start"),
                ),
                Err(code)
            );
        }
        assert_eq!(
            finish_preparation(
                Plan::Ready,
                || panic!("ready device must not install"),
                || panic!("ready device must not enter the disk-backed start path"),
            ),
            Ok(())
        );
    }

    #[test]
    fn running_old_driver_uses_migration_or_requires_reboot_after_disk_update() {
        for (disk_plan, expected) in [
            (Plan::Install, Ok(Plan::Install)),
            (Plan::MigrateLegacy, Ok(Plan::MigrateLegacy)),
            (Plan::Ready, Err(REBOOT_REQUIRED)),
        ] {
            assert_eq!(
                reuse_or_inspect(
                    true,
                    Some(0x0002_0100),
                    &mut Inspection::default(),
                    |_| panic!("old device must go through upgrade inspection"),
                    |_| Ok(disk_plan),
                ),
                expected
            );
        }
    }

    #[test]
    #[ignore = "Read-only regression using locally extracted official installer samples"]
    fn official_driver_samples() {
        let root = std::env::var_os("ARGUS_PAWNIO_SAMPLES").expect("official samples directory");
        for version in ["2.0.1", "2.1.0", "2.2.0"] {
            let path = Path::new(&root).join(version).join("files/9/PawnIO.sys");
            let mut trace = Inspection::default();
            let result = image_version(&path, &mut trace);
            println!(
                "sample={version}; result={result:?}; {}",
                trace.summary(&result.map(|version| if version.is_none() {
                    Plan::MigrateLegacy
                } else {
                    Plan::Install
                }))
            );
            assert!(
                result.is_ok(),
                "official {version} must be recognized for reuse or upgrade"
            );
            assert_eq!(result.unwrap().is_none(), version == "2.0.1");
        }
        let arm = Path::new(&root).join("2.0.1/files/3/PawnIO.sys");
        assert_eq!(image_version(&arm, &mut Inspection::default()), Ok(None));
        let unsigned = Path::new(&root).join("2.0.1/files/11/PawnIO.sys");
        assert_eq!(
            image_version(&unsigned, &mut Inspection::default()),
            Err(FOREIGN_DRIVER_IDENTITY)
        );
        package::verify(
            &Path::new(&root).join("2.0.1/PawnIO_setup.exe"),
            package::legacy_manifest(),
        )
        .unwrap();
        package::verify(
            &Path::new(&root).join("2.2.0/PawnIO_setup.exe"),
            package::manifest(),
        )
        .unwrap();
    }

    #[test]
    fn setup_preflight_respects_newer_and_unreadable_registrations() {
        use super::plan::check_registration;
        for plan in [Plan::Install, Plan::Reinstall, Plan::RepairMissingImage] {
            assert_eq!(
                check_registration(plan, || Ok(Some((9, 0, 0, 0)))),
                Err(NEWER_INSTALLED)
            );
            assert_eq!(check_registration(plan, || Ok(package_version())), Ok(plan));
        }
        for code in [2, 5, 13] {
            assert_eq!(
                check_registration(Plan::Reinstall, || Err(code)),
                Ok(Plan::Install)
            );
        }
        for plan in [Plan::Ready, Plan::Start, Plan::MigrateLegacy] {
            assert_eq!(
                check_registration(plan, || panic!("unexpected registry read")),
                Ok(plan)
            );
        }
    }

    #[test]
    fn recovery_codes_keep_their_identity_across_the_helper_and_ui() {
        for (code, expected) in [
            (STORE_IMAGE_MISSING, DriverError::StoreImageMissing),
            (DRIVER_LOAD_FAILED, DriverError::DriverLoadFailed),
            (INSTALL_CONFLICT, DriverError::InstallConflict),
            (NEWER_INSTALLED, DriverError::NewerInstalled),
        ] {
            let error = error_from_code_with_roots(code, None, None);
            assert_eq!(error, expected);
            assert!(!error.replaceable());
            assert_eq!(error.diagnostic(), argus_core::diagnostics::code(code));
            let encoded = serde_json::to_string(&error).unwrap();
            assert_eq!(
                serde_json::from_str::<DriverError>(&encoded).unwrap(),
                error
            );
        }
    }

    #[test]
    fn a_repeated_install_uninstalls_its_own_registration_first() {
        let pinned = Some((2, 2, 0, 0));
        let run = |first: u32, registered: Option<(u32, u32, u32, u32)>| {
            let order = std::cell::RefCell::new(Vec::new());
            let result = install_or_repair(
                || {
                    let mut order = order.borrow_mut();
                    order.push("install");
                    if order.len() == 1 && first != 0 {
                        Err(first)
                    } else {
                        Ok(())
                    }
                },
                || {
                    order.borrow_mut().push("uninstall");
                    Ok(())
                },
                || registered,
                pinned,
            );
            (result, order.into_inner())
        };
        // The service was deleted or pointed at another driver while the
        // pinned version stayed registered.
        for registered in [(2, 2, 0, 0), (2, 1, 0, 0)] {
            assert_eq!(
                run(183, Some(registered)),
                (Ok(()), vec!["install", "uninstall", "install"])
            );
        }
        // A newer registration belongs to other software; none at all leaves
        // nothing to uninstall.
        assert_eq!(
            run(183, Some((2, 3, 0, 0))),
            (Err(NEWER_INSTALLED), vec!["install"])
        );
        assert_eq!(run(183, None), (Err(INSTALL_CONFLICT), vec!["install"]));
        assert_eq!(
            install_or_repair(|| Err(183), || Ok(()), || pinned, pinned),
            Err(INSTALL_CONFLICT)
        );
        assert_eq!(run(0, Some((2, 2, 0, 0))), (Ok(()), vec!["install"]));
        assert_eq!(run(3010, Some((2, 2, 0, 0))), (Err(3010), vec!["install"]));
        assert_eq!(
            install_or_repair(|| Err(183), || Err(5), || Some((2, 2, 0, 0)), pinned),
            Err(5)
        );
    }

    #[test]
    fn missing_device_node_is_reinstalled_without_downgrading() {
        let pinned = package_version();
        assert!(pinned.is_some_and(|version| version >= MIN_VERSION));
        assert_eq!(missing_node_plan(MIN_VERSION, pinned), Ok(Plan::Reinstall));
        assert_eq!(
            missing_node_plan((2, 1, 9, 0), Some((2, 2, 0, 0))),
            Ok(Plan::Reinstall)
        );
        assert_eq!(missing_node_plan((3, 0, 0, 0), pinned), Err(NOT_READY));
        assert_eq!(missing_node_plan(MIN_VERSION, None), Err(NOT_READY));
        assert_eq!(parse_version("2.2.0"), Some((2, 2, 0, 0)));
        assert_eq!(parse_version("2.2.0.7"), Some((2, 2, 0, 7)));
        for text in ["2.2", "2.x.0", "", "1.2.3.4.5"] {
            assert_eq!(parse_version(text), None);
        }

        for code in [1223, 5, 1641] {
            assert_eq!(
                reinstall(|| Err(code), || panic!("uninstall failed")),
                Err(code)
            );
        }
        let order = std::cell::RefCell::new(Vec::new());
        finish_preparation(
            Plan::Reinstall,
            || {
                reinstall(
                    || {
                        order.borrow_mut().push("uninstall");
                        Ok(())
                    },
                    || {
                        order.borrow_mut().push("install");
                        Ok(())
                    },
                )
            },
            || {
                order.borrow_mut().push("start");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*order.borrow(), ["uninstall", "install", "start"]);
        assert_eq!(UNINSTALL_ARGS, ["-uninstall", "-silent"]);
    }

    #[test]
    fn legacy_migration_stops_on_failure_or_pending_removal() {
        for code in [1223, 3010, 1641, 5, 1061, 1072] {
            assert_eq!(
                migrate_then_install(
                    || Err(code),
                    || panic!("uninstall failed"),
                    || panic!("uninstall failed"),
                ),
                Err(code)
            );
        }
        assert_eq!(
            migrate_then_install(
                || Ok(()),
                || Ok(false),
                || panic!("old service still registered"),
            ),
            Err(REBOOT_REQUIRED)
        );
        let order = std::cell::RefCell::new(Vec::new());
        migrate_then_install(
            || {
                order.borrow_mut().push("uninstall");
                Ok(())
            },
            || {
                order.borrow_mut().push("removed");
                Ok(true)
            },
            || {
                order.borrow_mut().push("install");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*order.borrow(), ["uninstall", "removed", "install"]);
        assert_eq!(
            migrate_then_install(|| Ok(()), || Ok(true), || Err(5)),
            Err(5)
        );
    }

    #[test]
    fn legacy_ntstatus_is_preserved_as_a_dos_error() {
        assert_eq!(normalize_installer_exit(Some(0), true), Some(0));
        assert_eq!(
            normalize_installer_exit(Some(0xc0000022u32 as i32), true),
            Some(5)
        );
        assert_eq!(
            normalize_installer_exit(Some(0xc0000022u32 as i32), false),
            Some(0xc0000022u32 as i32)
        );
        for code in [3010, 1072, 1223] {
            assert_eq!(normalize_installer_exit(Some(code), true), Some(code));
        }
    }

    #[test]
    fn driver_diagnostics_keep_the_rejected_path_but_not_scm_arguments() {
        let mut trace = Inspection::default();
        let result = image_path(
            r"C:\Users\Private Person\Secret Folder\PawnIO.sys",
            Path::new(r"C:\Windows"),
            Path::new(r"C:\Program Files"),
            &mut trace,
        );
        assert_eq!(result, Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION));
        let line = trace.summary(&result.map(|_| Plan::Start));
        assert!(line.contains("image location policy") && line.contains("outside supported roots"));
        // The rejected path is kept, with the account's profile folder named
        // `<user>` as every logged path is (`diagnostics::path`).
        assert!(
            line.contains("<user>") && line.contains("Secret Folder"),
            "{line}"
        );
        assert!(!line.contains("Private Person"), "{line}");
        assert!(line.contains("image_path="));
        let mut trace = Inspection::default();
        let result = image_path(
            r"C:\Program Files\Other Monitor\PawnIO.sys",
            Path::new(r"C:\Windows"),
            Path::new(r"C:\Program Files"),
            &mut trace,
        );
        assert_eq!(result, Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION));
        let line = trace.summary(&result.map(|_| Plan::Start));
        assert!(line.contains("other Program Files location"));
        assert!(line.contains("Other Monitor"));
        let mut trace = Inspection::default();
        let result = image_path(
            r#""C:\Program Files\PawnIO\PawnIO.sys" --password secret"#,
            Path::new(r"C:\Windows"),
            Path::new(r"C:\Program Files"),
            &mut trace,
        );
        assert_eq!(result, Err(FOREIGN_DRIVER_DRIVER_PATH));
        assert!(
            !trace
                .summary(&result.map(|_| Plan::Start))
                .contains("secret")
        );
    }

    #[test]
    fn unsafe_driver_paths_report_the_driver_instead_of_the_argus_service() {
        let windows = Path::new(r"C:\Windows");
        let programs = Path::new(r"C:\Program Files");
        let install_dir = programs.join("Argus Privileged");
        let driver_store = Path::new(r"C:\WINDOWS\System32\DriverStore");
        let repository = Path::new(r"C:\WINDOWS\System32\DriverStore\FileRepository");

        // Regression for Issue #315: a writable grant on System32\DriverStore
        // itself names System32\DriverStore and its exact cause.
        let code = driver_path_error(
            driver_store,
            windows,
            programs,
            security::PathError::Writable,
        );
        assert_eq!(
            error_from_code_with_roots(code, Some(windows), Some(&install_dir)),
            DriverError::UnsafeDriverPath {
                reason: Some(util::UnsafeReason::Writable),
                item: Some(false),
                path: Some(r"C:\Windows\System32\DriverStore".into()),
                code: Some(code),
            }
        );

        for target in DriverPathTarget::ALL {
            let expected_path = target
                .display_path(Some(windows), Some(programs))
                .unwrap()
                .display()
                .to_string();
            for reason in util::UnsafeReason::ALL {
                let code = unsafe_driver_path_code(target, reason);
                assert_eq!(decode_unsafe_driver_path(code), Some((target, reason)));
                assert!(
                    argus_core::diagnostics::code(code).starts_with("unsafe driver "),
                    "missing diagnostic label for 0x{code:08x}"
                );
                let parsed = error_from_code_with_roots(code, Some(windows), Some(&install_dir));
                assert_eq!(
                    parsed,
                    DriverError::UnsafeDriverPath {
                        reason: Some(reason),
                        item: Some(target.is_item()),
                        path: Some(expected_path.clone()),
                        code: Some(code),
                    }
                );
                assert!(parsed.diagnostic().starts_with("unsafe driver "));
            }
        }

        for (sample, expected_target) in [
            (r"C:\Windows", DriverPathTarget::Windows),
            (r"c:\windows\system32", DriverPathTarget::System32),
            (
                r"C:\Windows\System32\drivers",
                DriverPathTarget::System32Drivers,
            ),
            (
                r"C:\Windows\System32\drivers\PawnIO.sys",
                DriverPathTarget::System32DriversItem,
            ),
            (
                r"C:\WINDOWS\System32\DriverStore",
                DriverPathTarget::DriverStore,
            ),
            (
                r"C:\WINDOWS\System32\DriverStore\FileRepository",
                DriverPathTarget::FileRepository,
            ),
            (
                r"C:\Windows\System32\DriverStore\FileRepository\pawnio.inf_amd64_a\PawnIO.sys",
                DriverPathTarget::FileRepositoryItem,
            ),
            (r"C:\Program Files", DriverPathTarget::ProgramFiles),
            (r"C:\Program Files\PawnIO", DriverPathTarget::PawnIoDir),
            (
                r"C:\Program Files\PawnIO\PawnIO.sys",
                DriverPathTarget::PawnIoItem,
            ),
        ] {
            assert_eq!(
                DriverPathTarget::classify(Path::new(sample), windows, programs),
                Some(expected_target),
                "{sample}"
            );
        }

        assert_eq!(
            driver_path_error(
                Path::new(r"D:\Other\PawnIO.sys"),
                windows,
                programs,
                security::PathError::Writable
            ),
            UNSAFE_DRIVER_PATH
        );
        assert_eq!(
            error_from_code_with_roots(UNSAFE_DRIVER_PATH, Some(windows), Some(&install_dir)),
            DriverError::UnsafeDriverPath {
                reason: None,
                item: None,
                path: None,
                code: Some(UNSAFE_DRIVER_PATH),
            }
        );
        assert_eq!(
            error_from_code_with_roots(WRITABLE_DRIVER_STORE, Some(windows), Some(&install_dir)),
            DriverError::WritableDriverStore
        );
        assert_eq!(
            driver_path_error(repository, windows, programs, security::PathError::Os(5)),
            5
        );
        assert_eq!(
            protect_setup_path(&std::env::temp_dir()).err(),
            Some(UNSAFE_SETUP_PATH)
        );
    }

    #[test]
    fn cancellation_failure_and_reboot_never_start_collection() {
        for code in [1223, 3010, 1641, 5] {
            assert_eq!(
                finish_preparation(
                    Plan::Install,
                    || installer_exit(Some(code)),
                    || panic!("installation did not finish")
                ),
                Err(code as u32)
            );
        }
        assert!(installer_exit(None).is_err());
        assert!(
            finish_preparation(
                Plan::Start,
                || panic!("driver is already installed"),
                || Ok(())
            )
            .is_ok()
        );
        let order = std::cell::RefCell::new(Vec::new());
        finish_preparation(
            Plan::Install,
            || {
                order.borrow_mut().push("install");
                Ok(())
            },
            || {
                order.borrow_mut().push("start");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*order.borrow(), ["install", "start"]);
    }

    #[test]
    fn reuses_running_driver_and_never_downgrades_newer_versions() {
        assert_eq!(plan(false, false, false), Plan::Install);
        assert_eq!(plan(true, false, true), Plan::Install);
        assert_eq!(plan(true, true, false), Plan::Start);
        assert_eq!(plan(true, true, true), Plan::Ready);
        assert!((3, 0, 0, 0) > MIN_VERSION);
        assert_eq!(INSTALL_ARGS, ["-install", "-silent"]);
    }

    #[test]
    fn only_fixed_driver_locations_are_eligible_for_start() {
        let windows = Path::new(r"C:\Windows");
        let programs = Path::new(r"C:\Program Files");
        for path in [
            r"\SystemRoot\System32\drivers\PawnIO.sys",
            r"%SystemRoot%\System32\DriverStore\FileRepository\pawnio.inf_amd64_a\PawnIO.sys",
            r#""C:\Program Files\PawnIO\PawnIO.sys""#,
        ] {
            assert!(image_path(path, windows, programs, &mut Inspection::default()).is_ok());
        }
        for path in [
            r"C:\Users\Public\PawnIO.sys",
            r"C:\Windows\System32\drivers\Other.sys",
            r"C:\Windows\System32\drivers\..\PawnIO.sys",
            r"\\server\share\PawnIO.sys",
            r#""C:\Windows\System32\drivers\PawnIO.sys" --argument"#,
            r"C:\Program Files\PawnIO-other\PawnIO.sys",
        ] {
            assert!(image_path(path, windows, programs, &mut Inspection::default()).is_err());
        }
    }

    #[test]
    fn foreign_driver_checks_report_distinct_reasons() {
        let windows = Path::new(r"C:\Windows");
        let programs = Path::new(r"C:\Program Files");

        let mut third_party_trace = Inspection::default();
        let third_party_code = image_path(
            r"\??\G:\Tools\Flydigi Space Station\Driver\PawnIO.sys",
            windows,
            programs,
            &mut third_party_trace,
        )
        .unwrap_err();

        let mut bad_name_trace = Inspection::default();
        let bad_name_code = image_path(
            r"C:\Windows\System32\drivers\Other.sys",
            windows,
            programs,
            &mut bad_name_trace,
        )
        .unwrap_err();

        let dummy_path = std::env::temp_dir().join(format!(
            "argus-foreign-identity-{:?}.sys",
            unsafe { CoCreateGuid() }.unwrap()
        ));
        fs::write(&dummy_path, b"not-a-valid-pawnio-driver").unwrap();
        let mut identity_trace = Inspection::default();
        let identity_code = legacy::verify_image(&dummy_path, &mut identity_trace).unwrap_err();
        let _ = fs::remove_file(&dummy_path);

        assert_ne!(third_party_code, bad_name_code);
        assert_ne!(third_party_code, identity_code);
        assert_ne!(bad_name_code, identity_code);
        assert_ne!(
            error_from_code(third_party_code, None),
            error_from_code(bad_name_code, None)
        );
        assert_ne!(
            error_from_code(third_party_code, None),
            error_from_code(identity_code, None)
        );
        assert!(argus_core::diagnostics::code(third_party_code).contains("third-party"));
        assert!(argus_core::diagnostics::code(bad_name_code).contains("driver path"));
        assert!(argus_core::diagnostics::code(identity_code).contains("version identity"));
    }

    #[test]
    fn foreign_driver_service_type_and_original_filename_checks() {
        assert_eq!(check_service_type(SERVICE_KERNEL_DRIVER), Ok(()));
        assert_eq!(
            check_service_type(SERVICE_WIN32_OWN_PROCESS),
            Err(FOREIGN_DRIVER_SERVICE_TYPE)
        );
        assert_eq!(
            check_service_type(SERVICE_FILE_SYSTEM_DRIVER),
            Err(FOREIGN_DRIVER_SERVICE_TYPE)
        );

        let mut trace = Inspection::default();
        assert_eq!(
            check_original_filename(Some("PawnIO.sys"), &mut trace),
            Ok(())
        );
        assert_eq!(trace.original_name_matches, Some(true));

        let mut trace = Inspection::default();
        assert_eq!(
            check_original_filename(Some("OtherDriver.sys"), &mut trace),
            Err(FOREIGN_DRIVER_IDENTITY)
        );
        assert_eq!(trace.original_name_matches, Some(false));

        let mut trace = Inspection::default();
        assert_eq!(
            check_original_filename(None, &mut trace),
            Err(FOREIGN_DRIVER_IDENTITY)
        );
        assert_eq!(trace.original_name_matches, None);

        let windows = Path::new(r"C:\Windows");
        let programs = Path::new(r"C:\Program Files");
        for path in [
            r"\??\G:\Tools\Flydigi Space Station\Driver\PawnIO.sys",
            r"C:\Program Files\Other Monitor\PawnIO.sys",
            r"C:\Users\Public\PawnIO.sys",
        ] {
            assert_eq!(
                image_path(path, windows, programs, &mut Inspection::default()),
                Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION),
                "{path}"
            );
        }
        for path in [
            r"C:\Windows\System32\drivers\Other.sys",
            r"C:\Windows\System32\drivers\..\PawnIO.sys",
            r"\\server\share\PawnIO.sys",
            r"relative\PawnIO.sys",
            r#""C:\Program Files\PawnIO\PawnIO.sys" --arg"#,
        ] {
            assert_eq!(
                image_path(path, windows, programs, &mut Inspection::default()),
                Err(FOREIGN_DRIVER_DRIVER_PATH),
                "{path}"
            );
        }

        for (code, expected) in [
            (FOREIGN_DRIVER, None),
            (
                FOREIGN_DRIVER_SERVICE_TYPE,
                Some(ForeignDriverReason::ServiceType),
            ),
            (
                FOREIGN_DRIVER_DRIVER_PATH,
                Some(ForeignDriverReason::DriverPath),
            ),
            (
                FOREIGN_DRIVER_THIRD_PARTY_LOCATION,
                Some(ForeignDriverReason::ThirdPartyLocation),
            ),
            (
                FOREIGN_DRIVER_IDENTITY,
                Some(ForeignDriverReason::VersionIdentity),
            ),
        ] {
            let err = error_from_code(code, None);
            assert_eq!(err, DriverError::ForeignDriver { reason: expected });
            assert!(err.diagnostic().contains(&format!("0x{code:08x}")));
        }
    }

    #[test]
    fn only_a_third_party_location_is_offered_for_replacement() {
        assert!(error_from_code(FOREIGN_DRIVER_THIRD_PARTY_LOCATION, None).replaceable());
        for code in [
            FOREIGN_DRIVER,
            FOREIGN_DRIVER_SERVICE_TYPE,
            FOREIGN_DRIVER_DRIVER_PATH,
            FOREIGN_DRIVER_IDENTITY,
            LEGACY_LAYOUT,
            MISSING_DRIVER_IMAGE,
            NOT_READY,
        ] {
            assert!(!error_from_code(code, None).replaceable(), "{code:#x}");
        }
    }

    #[test]
    fn missing_registered_driver_image_plans_repair_only_when_stopped_and_ancestors_pass() {
        let windows = Path::new(r"C:\Windows");
        let programs = Path::new(r"C:\Program Files");
        let install_dir = programs.join("Argus Privileged");
        let system32_image = Path::new(r"C:\Windows\System32\drivers\PawnIO.sys");
        let store_dir =
            Path::new(r"C:\Windows\System32\DriverStore\FileRepository\pawnio.inf_amd64_a");
        let store_image = store_dir.join("PawnIO.sys");

        // Missing driver file under safe existing directories -> Missing + diagnostic stage.
        let mut trace = Inspection::default();
        let path = image_path(
            r"C:\Windows\System32\drivers\PawnIO.sys",
            windows,
            programs,
            &mut trace,
        )
        .unwrap();
        let outcome = pin_image_with(&path, windows, programs, &mut trace, |part, check| {
            if part == system32_image {
                check.stage =
                    "CreateFileW (READ_CONTROL | FILE_READ_ATTRIBUTES, open reparse point)";
                check.reason = Some(security::PathError::Os(2));
                Err(security::PathError::Os(2))
            } else {
                Ok(())
            }
        });
        assert_eq!(outcome, Ok(PinnedImage::Missing));
        assert_eq!(trace.stage, "registered image missing");
        assert_eq!(trace.path_component, "driver file");
        assert_eq!(trace.failed_path.as_deref(), Some(system32_image));
        assert_eq!(
            missing_image_plan(SERVICE_STOPPED),
            Ok(Plan::RepairMissingImage)
        );
        let summary = trace.summary(&Ok(Plan::RepairMissingImage));
        assert!(
            summary.contains("stage=registered image missing"),
            "{summary}"
        );
        assert!(
            summary.contains("result=reinstall required (registered image missing)"),
            "{summary}"
        );

        // Missing intermediate package directory (code 2 or 3) stops at the first missing segment.
        for missing_code in [2, 3] {
            let mut visited = Vec::new();
            let mut trace = Inspection::default();
            let outcome = pin_image_with(&store_image, windows, programs, &mut trace, |part, _| {
                visited.push(part.to_path_buf());
                if part == store_dir {
                    Err(security::PathError::Os(missing_code))
                } else {
                    Ok(())
                }
            });
            assert_eq!(outcome, Ok(PinnedImage::Missing));
            assert_eq!(trace.failed_path.as_deref(), Some(store_dir));
            assert!(!visited.contains(&store_image));
        }

        // RepairMissingImage runs the installer before startup precheck.
        let order = std::cell::RefCell::new(Vec::new());
        finish_preparation(
            Plan::RepairMissingImage,
            || {
                order.borrow_mut().push("install");
                Ok(())
            },
            || {
                order.borrow_mut().push("start");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(*order.borrow(), ["install", "start"]);

        // Still missing when running in memory, or still missing at post-install start precheck.
        for active in [
            SERVICE_RUNNING,
            SERVICE_START_PENDING,
            SERVICE_STOP_PENDING,
            SERVICE_PAUSED,
        ] {
            assert_eq!(missing_image_plan(active), Err(MISSING_DRIVER_IMAGE));
        }
        assert_eq!(start_precheck(Plan::Ready), Ok(()));
        assert_eq!(start_precheck(Plan::Start), Ok(()));
        assert_eq!(
            start_precheck(Plan::RepairMissingImage),
            Err(MISSING_DRIVER_IMAGE)
        );
        for unready in [Plan::Install, Plan::Reinstall, Plan::MigrateLegacy] {
            assert_eq!(start_precheck(unready), Err(NOT_READY));
        }

        // Access denied, protected-root failure, unsafe ACLs and dangling reparse points keep
        // their original error codes instead of entering the repair path.
        for os_code in [5, 32] {
            assert_eq!(
                pin_image_with(
                    system32_image,
                    windows,
                    programs,
                    &mut Inspection::default(),
                    |part, _| {
                        if part == system32_image {
                            Err(security::PathError::Os(os_code))
                        } else {
                            Ok(())
                        }
                    },
                ),
                Err(os_code)
            );
        }
        assert_eq!(
            pin_image_with(
                system32_image,
                windows,
                programs,
                &mut Inspection::default(),
                |part, _| {
                    if part == windows {
                        Err(security::PathError::Os(2))
                    } else {
                        Ok(())
                    }
                },
            ),
            Err(2)
        );
        let drivers_dir = Path::new(r"C:\Windows\System32\drivers");
        assert_eq!(
            pin_image_with(
                system32_image,
                windows,
                programs,
                &mut Inspection::default(),
                |part, _| {
                    if part == drivers_dir {
                        Err(security::PathError::Writable)
                    } else if part == system32_image {
                        Err(security::PathError::Os(2))
                    } else {
                        Ok(())
                    }
                },
            ),
            Err(unsafe_driver_path_code(
                DriverPathTarget::System32Drivers,
                util::UnsafeReason::Writable
            ))
        );
        assert_eq!(
            pin_image_with(
                system32_image,
                windows,
                programs,
                &mut Inspection::default(),
                |part, _| {
                    if part == system32_image {
                        Err(security::PathError::ReparsePoint)
                    } else {
                        Ok(())
                    }
                },
            ),
            Err(unsafe_driver_path_code(
                DriverPathTarget::System32DriversItem,
                util::UnsafeReason::ReparsePoint
            ))
        );

        // Error code round-trip and JSON compatibility (both with and without path).
        assert_eq!(decode_unsafe_driver_path(MISSING_DRIVER_IMAGE), None);
        let with_path = error_from_code_with_context(
            MISSING_DRIVER_IMAGE,
            Some(windows),
            Some(&install_dir),
            Some(system32_image),
        );
        assert_eq!(
            with_path,
            DriverError::MissingDriverImage {
                path: Some(r"C:\Windows\System32\drivers\PawnIO.sys".into()),
            }
        );
        assert!(!with_path.replaceable());
        assert!(
            with_path
                .diagnostic()
                .contains("registered driver image missing")
        );
        assert!(with_path.diagnostic().contains("0x2000010b"));
        assert_eq!(
            error_from_code_with_roots(MISSING_DRIVER_IMAGE, Some(windows), Some(&install_dir)),
            DriverError::MissingDriverImage { path: None }
        );
        let encoded = serde_json::to_string(&with_path).unwrap();
        assert_eq!(
            serde_json::from_str::<DriverError>(&encoded).unwrap(),
            with_path
        );
        assert_eq!(
            serde_json::from_str::<DriverError>(r#"{"kind":"missingDriverImage"}"#).unwrap(),
            DriverError::MissingDriverImage { path: None }
        );
    }

    fn scratch_setup_folder() -> PathBuf {
        let id = unsafe { CoCreateGuid() }.unwrap();
        let root = std::env::temp_dir().join(format!("argus-setup-{id:?}"));
        fs::create_dir(&root).unwrap();
        root
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_finished_setup_leaves_no_folder_unless_a_report_waits() {
        let root = scratch_setup_folder();
        fs::write(root.join(SETUP_LOCK), b"").unwrap();
        release_setup_folder(&root);
        assert!(!root.exists());

        let root = scratch_setup_folder();
        fs::write(root.join(SETUP_LOCK), b"").unwrap();
        fs::write(root.join("helper-12-34.json"), b"{}").unwrap();
        release_setup_folder(&root);
        assert_eq!(names(&root), ["helper-12-34.json"]);
        fs::remove_file(root.join("helper-12-34.json")).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn uninstall_removes_reports_lock_and_staging_by_name_only() {
        let root = scratch_setup_folder();
        let staging = root.join(format!("{:?}", unsafe { CoCreateGuid() }.unwrap()));
        let other = root.join("other");
        for dir in [&staging, &other] {
            fs::create_dir(dir).unwrap();
            fs::write(dir.join(INSTALLER), b"setup").unwrap();
        }
        fs::write(staging.join(LEGACY_INSTALLER), b"legacy").unwrap();
        for name in [
            SETUP_LOCK,
            "helper-12-34.json",
            "helper-x.json",
            "notes.txt",
        ] {
            fs::write(root.join(name), b"").unwrap();
        }
        remove_setup_folder_in(&root).unwrap();
        assert_eq!(names(&root), ["helper-x.json", "notes.txt", "other"]);

        fs::remove_file(root.join("helper-x.json")).unwrap();
        fs::remove_file(root.join("notes.txt")).unwrap();
        fs::remove_file(other.join(INSTALLER)).unwrap();
        fs::remove_dir(other).unwrap();
        remove_setup_folder_in(&root).unwrap();
        assert!(!root.exists());
        // Nothing left to remove is not a failure.
        remove_setup_folder_in(&root).unwrap();
    }

    #[test]
    fn uninstall_leaves_a_running_setup_alone() {
        let root = scratch_setup_folder();
        fs::write(root.join("helper-12-34.json"), b"{}").unwrap();
        let held = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join(SETUP_LOCK))
            .unwrap();
        remove_setup_folder_in(&root).unwrap();
        assert_eq!(names(&root), ["helper-12-34.json", SETUP_LOCK]);
        drop(held);
        remove_setup_folder_in(&root).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn uninstall_never_creates_or_follows_the_setup_lock() {
        let root = scratch_setup_folder();
        fs::write(root.join("helper-12-34.json"), b"{}").unwrap();
        remove_setup_folder_in(&root).unwrap();
        assert!(!root.exists());

        let outside = scratch_setup_folder();
        let source = outside.join("unrelated.txt");
        fs::write(&source, b"unchanged").unwrap();
        let target = outside.join("created.txt");
        for plant in ["hard link", "reparse point"] {
            let root = scratch_setup_folder();
            let lock = root.join(SETUP_LOCK);
            fs::write(root.join("helper-12-34.json"), b"{}").unwrap();
            let planted = if plant == "hard link" {
                fs::hard_link(&source, &lock)
            } else {
                crate::cleanup::tests::reparse_file(&lock, &target)
            };
            if let Err(error) = planted {
                eprintln!("no {plant} for this account: {error}");
            } else {
                assert_eq!(remove_setup_folder_in(&root), Err(util::UNSAFE_PATH));
                assert_eq!(names(&root), ["helper-12-34.json", SETUP_LOCK]);
                assert!(!target.exists());
                assert_eq!(fs::read(&source).unwrap(), b"unchanged");
                fs::remove_file(&lock).unwrap();
            }
            fs::remove_file(root.join("helper-12-34.json")).unwrap();
            fs::remove_dir(root).unwrap();
        }
        fs::remove_file(source).unwrap();
        fs::remove_dir(outside).unwrap();
    }
}
