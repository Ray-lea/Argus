use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Services::*;
use windows::Win32::UI::Shell::{FOLDERID_Windows, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::w;

use super::device;
use super::legacy;
use super::plan::{
    Plan, missing_image_plan, missing_node_plan, package_version, plan, reuse_or_inspect,
};
use super::store;
use super::{
    FOREIGN_DRIVER, FOREIGN_DRIVER_DRIVER_PATH, FOREIGN_DRIVER_IDENTITY,
    FOREIGN_DRIVER_SERVICE_TYPE, FOREIGN_DRIVER_THIRD_PARTY_LOCATION, LEGACY_LAYOUT, MIN_VERSION,
    NOT_READY, UNSAFE_DRIVER_PATH, UNSAFE_DRIVER_PATH_BASE, UNSAFE_SETUP_PATH,
};
use crate::util::{Handle, Result, UnsafeReason, win};
use crate::{security, util};

pub(super) struct Service(pub(super) SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

#[derive(Default)]
pub(super) struct Inspection {
    pub(super) stage: &'static str,
    pub(super) service_type: Option<u32>,
    pub(super) service_state: Option<u32>,
    pub(super) start_type: Option<u32>,
    pub(super) image_location: &'static str,
    pub(super) path_component: &'static str,
    pub(super) version: Option<(u32, u32, u32, u32)>,
    pub(super) translations: Vec<u32>,
    pub(super) original_name_matches: Option<bool>,
    pub(super) version_info_bytes: Option<u32>,
    pub(super) native_error: Option<u32>,
    pub(super) legacy_driver: bool,
    pub(super) legacy_image_bytes: Option<u64>,
    pub(super) legacy_image_sha256: Option<String>,
    pub(super) device: Option<device::State>,
    pub(super) bound_package: Option<Result<store::BoundPackage>>,
    pub(super) device_version: Option<u32>,
    pub(super) image_path: Option<PathBuf>,
    pub(super) failed_path: Option<PathBuf>,
    pub(super) path_check: Option<security::PathInspection>,
}

impl Inspection {
    fn store_image_missing(&mut self) -> bool {
        self.bound_package = self
            .device
            .as_ref()
            .and_then(device::State::single_node)
            .map(store::inspect);
        if matches!(&self.bound_package, Some(Ok(package)) if package.missing_sys) {
            self.stage = "bound driver package missing PawnIO.sys";
            true
        } else {
            false
        }
    }

    pub(super) fn summary(&self, result: &Result<Plan>) -> String {
        let outcome = match result {
            Ok(Plan::Ready) => "ready".into(),
            Ok(Plan::Start) => "start required".into(),
            Ok(Plan::Install) => "install/update required".into(),
            Ok(Plan::RepairMissingImage) => "reinstall required (registered image missing)".into(),
            Ok(Plan::Reinstall) => "reinstall required (no PnP device node)".into(),
            Ok(Plan::MigrateLegacy) => "legacy migration required".into(),
            Err(code) => format!("error {code:#010x}"),
        };
        let version = self
            .version
            .map(|(a, b, c, d)| format!("{a}.{b}.{c}.{d}"))
            .unwrap_or_else(|| "unavailable".into());
        let translations = self
            .translations
            .iter()
            .map(|pair| format!("{pair:08x}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut summary = format!(
            "stage={}; result={outcome}; native_error={:?}; service_type={:?}; service_state={:?}; start_type={:?}; image_location={}; path_component={}; file_version={version}; version_info_bytes={:?}; version_translations=[{translations}]; original_name_matches={:?}; official_legacy_driver={}; legacy_image_bytes={:?}; legacy_image_sha256={:?}; pnp={:?}; device_version={:?}",
            self.stage,
            self.native_error,
            self.service_type,
            self.service_state,
            self.start_type,
            self.image_location,
            self.path_component,
            self.version_info_bytes,
            self.original_name_matches,
            self.legacy_driver,
            self.legacy_image_bytes,
            self.legacy_image_sha256,
            self.device,
            self.device_version
        );
        if let Some(package) = &self.bound_package {
            match package {
                Ok(package) => {
                    summary += &format!(
                        "; published_inf={}; store_image_missing={}",
                        package.published_inf, package.missing_sys
                    )
                }
                Err(code) => summary += &format!("; bound_package_error={code:#010x}"),
            }
        }
        if let Some(path) = &self.image_path {
            summary += &format!("; image_path={}", argus_core::diagnostics::path(path));
        }
        if let Some(path) = &self.failed_path {
            summary += &format!("; failed_path={}", argus_core::diagnostics::path(path));
        }
        if let Some(check) = &self.path_check {
            summary += &format!("; path_check={check:?}");
        }
        summary
    }
}

pub(super) fn program_files() -> Result<PathBuf> {
    Ok(crate::layout::root()?.parent().ok_or(87u32)?.to_owned())
}

pub(super) fn windows_dir() -> Result<PathBuf> {
    let raw =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Windows, KF_FLAG_DEFAULT, None) }.map_err(win)?;
    let value = unsafe { raw.to_string() }.map_err(|_| 87u32);
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    value.map(PathBuf::from)
}

pub(super) fn image_path(
    raw: &str,
    windows: &Path,
    programs: &Path,
    trace: &mut Inspection,
) -> Result<PathBuf> {
    trace.stage = "driver image path syntax";
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    if raw.contains(['"', '\0', '\n', '\r']) {
        return Err(FOREIGN_DRIVER_DRIVER_PATH);
    }
    let lower = raw.to_ascii_lowercase();
    let path = if lower.starts_with(r"\systemroot\") {
        windows.join(&raw[12..])
    } else if lower.starts_with(r"%systemroot%\") {
        windows.join(&raw[13..])
    } else if lower.starts_with(r"system32\") {
        windows.join(raw)
    } else {
        PathBuf::from(
            raw.strip_prefix(r"\??\")
                .or_else(|| raw.strip_prefix(r"\\?\"))
                .unwrap_or(raw),
        )
    };
    if !path.is_absolute() {
        trace.image_location = "relative or unsupported prefix";
        return Err(FOREIGN_DRIVER_DRIVER_PATH);
    }
    if !matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    ) {
        trace.image_location = "unsupported path prefix";
        return Err(FOREIGN_DRIVER_DRIVER_PATH);
    }
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        trace.image_location = "path traversal";
        return Err(FOREIGN_DRIVER_DRIVER_PATH);
    }
    if path
        .file_name()
        .is_none_or(|n| !n.eq_ignore_ascii_case("PawnIO.sys"))
    {
        trace.image_location = "unexpected driver filename";
        return Err(FOREIGN_DRIVER_DRIVER_PATH);
    }
    let path_text = path.to_string_lossy().to_ascii_lowercase();
    trace.image_path = Some(path.clone());
    let allowed = [
        windows.join(r"System32\drivers"),
        windows.join(r"System32\DriverStore\FileRepository"),
        programs.join("PawnIO"),
    ];
    let location = allowed.iter().position(|dir| {
        path_text.starts_with(&format!("{}\\", dir.to_string_lossy().to_ascii_lowercase()))
    });
    trace.stage = "driver image location policy";
    trace.image_location = match location {
        Some(0) => "System32 drivers",
        Some(1) => "DriverStore FileRepository",
        Some(2) => "Program Files PawnIO",
        _ if path_text.starts_with(&format!(
            "{}\\",
            programs.to_string_lossy().to_ascii_lowercase()
        )) =>
        {
            "other Program Files location"
        }
        _ => "outside supported roots",
    };
    if location.is_none() {
        return Err(FOREIGN_DRIVER_THIRD_PARTY_LOCATION);
    }
    Ok(path)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DriverPathTarget {
    Windows,
    System32,
    System32Drivers,
    System32DriversItem,
    DriverStore,
    FileRepository,
    FileRepositoryItem,
    ProgramFiles,
    PawnIoDir,
    PawnIoItem,
}

impl DriverPathTarget {
    #[cfg(test)]
    pub(super) const ALL: [Self; 10] = [
        Self::Windows,
        Self::System32,
        Self::System32Drivers,
        Self::System32DriversItem,
        Self::DriverStore,
        Self::FileRepository,
        Self::FileRepositoryItem,
        Self::ProgramFiles,
        Self::PawnIoDir,
        Self::PawnIoItem,
    ];

    fn index(self) -> u32 {
        match self {
            Self::Windows => 0,
            Self::System32 => 1,
            Self::System32Drivers => 2,
            Self::System32DriversItem => 3,
            Self::DriverStore => 4,
            Self::FileRepository => 5,
            Self::FileRepositoryItem => 6,
            Self::ProgramFiles => 7,
            Self::PawnIoDir => 8,
            Self::PawnIoItem => 9,
        }
    }

    fn from_index(index: u32) -> Option<Self> {
        match index {
            0 => Some(Self::Windows),
            1 => Some(Self::System32),
            2 => Some(Self::System32Drivers),
            3 => Some(Self::System32DriversItem),
            4 => Some(Self::DriverStore),
            5 => Some(Self::FileRepository),
            6 => Some(Self::FileRepositoryItem),
            7 => Some(Self::ProgramFiles),
            8 => Some(Self::PawnIoDir),
            9 => Some(Self::PawnIoItem),
            _ => None,
        }
    }

    pub(super) fn is_item(self) -> bool {
        matches!(
            self,
            Self::System32DriversItem | Self::FileRepositoryItem | Self::PawnIoItem
        )
    }

    pub(super) fn display_path(
        self,
        windows: Option<&Path>,
        programs: Option<&Path>,
    ) -> Option<PathBuf> {
        match self {
            Self::Windows => windows.map(Path::to_path_buf),
            Self::System32 => windows.map(|w| w.join("System32")),
            Self::System32Drivers | Self::System32DriversItem => {
                windows.map(|w| w.join(r"System32\drivers"))
            }
            Self::DriverStore => windows.map(|w| w.join(r"System32\DriverStore")),
            Self::FileRepository | Self::FileRepositoryItem => {
                windows.map(|w| w.join(r"System32\DriverStore\FileRepository"))
            }
            Self::ProgramFiles => programs.map(Path::to_path_buf),
            Self::PawnIoDir | Self::PawnIoItem => programs.map(|p| p.join("PawnIO")),
        }
    }

    pub(super) fn classify(path: &Path, windows: &Path, programs: &Path) -> Option<Self> {
        match security::path_relation(path, &windows.join(r"System32\DriverStore\FileRepository")) {
            Some(false) => return Some(Self::FileRepository),
            Some(true) => return Some(Self::FileRepositoryItem),
            None => {}
        }
        if security::path_relation(path, &windows.join(r"System32\DriverStore")) == Some(false) {
            return Some(Self::DriverStore);
        }
        match security::path_relation(path, &windows.join(r"System32\drivers")) {
            Some(false) => return Some(Self::System32Drivers),
            Some(true) => return Some(Self::System32DriversItem),
            None => {}
        }
        if security::path_relation(path, &windows.join("System32")) == Some(false) {
            return Some(Self::System32);
        }
        if security::path_relation(path, windows) == Some(false) {
            return Some(Self::Windows);
        }
        match security::path_relation(path, &programs.join("PawnIO")) {
            Some(false) => return Some(Self::PawnIoDir),
            Some(true) => return Some(Self::PawnIoItem),
            None => {}
        }
        if security::path_relation(path, programs) == Some(false) {
            return Some(Self::ProgramFiles);
        }
        None
    }
}

pub(super) fn unsafe_driver_path_code(target: DriverPathTarget, reason: UnsafeReason) -> u32 {
    UNSAFE_DRIVER_PATH_BASE + target.index() * 4 + reason.index()
}

pub(super) fn decode_unsafe_driver_path(code: u32) -> Option<(DriverPathTarget, UnsafeReason)> {
    let offset = code.checked_sub(UNSAFE_DRIVER_PATH_BASE)?;
    Some((
        DriverPathTarget::from_index(offset / 4)?,
        UnsafeReason::from_index(offset % 4)?,
    ))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PinnedImage<H> {
    Pinned(Vec<H>),
    Missing,
}

/// Keep every directory below the known protected root pinned while reading
/// the version and, for a stopped driver, until StartService finishes.
pub(super) fn pin_image(
    path: &Path,
    windows: &Path,
    programs: &Path,
    trace: &mut Inspection,
) -> Result<PinnedImage<Handle>> {
    pin_image_with(path, windows, programs, trace, security::inspect_path_with)
}

pub(super) fn pin_image_with<H>(
    path: &Path,
    windows: &Path,
    programs: &Path,
    trace: &mut Inspection,
    mut inspect_part: impl FnMut(
        &Path,
        &mut security::PathInspection,
    ) -> std::result::Result<H, security::PathError>,
) -> Result<PinnedImage<H>> {
    let root = if security::path_relation(path, windows).is_some() {
        windows
    } else {
        programs
    };
    let root_depth = root.components().count();
    let mut chain: Vec<_> = path
        .ancestors()
        .filter(|p| p.components().count() >= root_depth)
        .collect();
    chain.reverse();
    let mut pins = Vec::with_capacity(chain.len());
    for part in chain {
        trace.stage = "driver path owner/ACL/reparse validation";
        trace.path_component = if part == path {
            "driver file"
        } else if part == root {
            "protected root"
        } else if security::path_relation(
            part,
            &windows.join(r"System32\DriverStore\FileRepository"),
        ) == Some(false)
        {
            "FileRepository directory"
        } else if security::path_relation(part, &windows.join(r"System32\DriverStore"))
            == Some(false)
        {
            "DriverStore directory"
        } else {
            "ancestor directory"
        };
        let mut check = security::PathInspection::default();
        match inspect_part(part, &mut check) {
            Ok(handle) => pins.push(handle),
            Err(security::PathError::Os(2 | 3)) if part != root => {
                trace.stage = "registered image missing";
                trace.failed_path = Some(part.to_owned());
                trace.path_check = Some(check);
                return Ok(PinnedImage::Missing);
            }
            Err(error) => {
                trace.failed_path = Some(part.to_owned());
                trace.path_check = Some(check);
                return Err(driver_path_error(part, windows, programs, error));
            }
        }
    }
    Ok(PinnedImage::Pinned(pins))
}

pub(super) fn driver_path_error(
    path: &Path,
    windows: &Path,
    programs: &Path,
    error: security::PathError,
) -> u32 {
    let reason = match error.unsafe_reason() {
        Ok(reason) => reason,
        Err(code) => return code,
    };
    match DriverPathTarget::classify(path, windows, programs) {
        Some(target) => unsafe_driver_path_code(target, reason),
        None => UNSAFE_DRIVER_PATH,
    }
}

pub(super) fn protect_setup_path(path: &Path) -> Result<Handle> {
    let install_dir = crate::layout::root()?;
    security::protect_directory(path, &install_dir).map_err(|code| {
        if util::is_unsafe_path(code) {
            UNSAFE_SETUP_PATH
        } else {
            code
        }
    })
}

pub(super) fn image_version(
    path: &Path,
    trace: &mut Inspection,
) -> Result<Option<(u32, u32, u32, u32)>> {
    match file_version(path, trace) {
        Ok(version) => Ok(Some(version)),
        Err(FOREIGN_DRIVER_IDENTITY) if trace.version_info_bytes == Some(0) => {
            trace.stage = "legacy driver SHA-256 identity check";
            legacy::verify_image(path, trace)?;
            trace.legacy_driver = true;
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub(super) fn check_original_filename(name: Option<&str>, trace: &mut Inspection) -> Result<()> {
    trace.stage = "VerQueryValueW OriginalFilename (040904b0)";
    let Some(name) = name else {
        return Err(FOREIGN_DRIVER_IDENTITY);
    };
    trace.original_name_matches = Some(name.eq_ignore_ascii_case("PawnIO.sys"));
    trace.stage = "OriginalFilename identity check";
    if trace.original_name_matches == Some(false) {
        return Err(FOREIGN_DRIVER_IDENTITY);
    }
    Ok(())
}

fn file_version(path: &Path, trace: &mut Inspection) -> Result<(u32, u32, u32, u32)> {
    trace.stage = "GetFileVersionInfoSizeW";
    let resource = match crate::pe_version::read(path) {
        Ok(resource) => resource,
        Err(error) => {
            trace.stage = error.stage;
            trace.version_info_bytes = error.size;
            trace.native_error = error.native_error;
            return Err(error.os_error.unwrap_or(FOREIGN_DRIVER_IDENTITY));
        }
    };
    trace.version_info_bytes = Some(resource.size);
    trace.version = Some(resource.version);
    trace.translations.extend(resource.translations());
    check_original_filename(resource.original_filename().as_deref(), trace)?;
    Ok(resource.version)
}

pub(super) fn open(access: u32) -> Result<Option<Service>> {
    let manager = Service(unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }.map_err(win)?);
    match unsafe { OpenServiceW(manager.0, w!("PawnIO"), access) } {
        Ok(value) => Ok(Some(Service(value))),
        Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(error) => Err(win(error)),
    }
}

pub(super) fn check_service_type(service_type: ENUM_SERVICE_TYPE) -> Result<()> {
    if service_type == SERVICE_KERNEL_DRIVER {
        Ok(())
    } else {
        Err(FOREIGN_DRIVER_SERVICE_TYPE)
    }
}

pub(super) fn state(service: &Service) -> Result<SERVICE_STATUS_PROCESS> {
    let mut value = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    unsafe {
        QueryServiceStatusEx(
            service.0,
            SC_STATUS_PROCESS_INFO,
            Some(std::slice::from_raw_parts_mut(
                (&mut value as *mut SERVICE_STATUS_PROCESS).cast(),
                size_of::<SERVICE_STATUS_PROCESS>(),
            )),
            &mut needed,
        )
    }
    .map_err(win)?;
    check_service_type(value.dwServiceType)?;
    Ok(value)
}

/// Reusing a loaded device never loads the SCM image from disk. Keep this
/// separate from `inspect_with_trace`, which must pin and validate the image
/// before start.
pub(super) fn inspect_current_with_trace(
    service: &Service,
    trace: &mut Inspection,
) -> Result<Plan> {
    trace.stage = "QueryServiceStatusEx for running driver";
    let status = state(service)?;
    trace.service_type = Some(status.dwServiceType.0);
    trace.service_state = Some(status.dwCurrentState.0);
    if status.dwCurrentState == SERVICE_RUNNING {
        trace.stage = "running driver version IOCTL";
        trace.device_version = if argus_core::privilege::is_elevated() {
            device_version()
        } else {
            service_device_version().ok().flatten()
        };
    }
    reuse_or_inspect(
        status.dwCurrentState == SERVICE_RUNNING,
        trace.device_version,
        trace,
        |trace| {
            trace.stage = "running driver PnP device state";
            trace.device = Some(device::inspect()?);
            trace.device.as_ref().unwrap().check(true)?;
            trace.stage = "running driver service recheck";
            let status = state(service)?;
            trace.service_state = Some(status.dwCurrentState.0);
            if status.dwCurrentState != SERVICE_RUNNING {
                return Err(NOT_READY);
            }
            trace.stage = "running driver ready";
            Ok(())
        },
        |trace| inspect_with_trace(service, trace).map(|(plan, _)| plan),
    )
}

/// Use the authenticated service for the same fixed version query when the
/// GUI cannot open the admin-only device. A service that could not read it
/// either leaves this optional Ping field out, and the protected-image
/// preflight decides.
pub(super) fn service_device_version() -> Result<Option<u32>> {
    match crate::service().call(
        crate::PIPE_NAME,
        crate::protocol::PingOp,
        crate::pipe::REQUEST_TIMEOUT,
    )? {
        Some(sensor_driver_version) => Ok(sensor_driver_version),
        None => Err(NOT_READY),
    }
}

/// Ping metadata only: never start a service or load a sensor module.
pub(crate) fn running_device_version() -> Option<u32> {
    // ARM64 never probes PawnIO, and only the service/elevated helper may
    // open the admin-only device.
    if !super::SUPPORTED || !argus_core::privilege::is_elevated() {
        return None;
    }
    let service = open(SERVICE_QUERY_STATUS).ok()??;
    (state(&service).ok()?.dwCurrentState == SERVICE_RUNNING)
        .then(device_version)
        .flatten()
}

/// Bounded version of `running_device_version` for `Operation::Ping`.
/// Healthy queries finish in under a millisecond and always return the live
/// driver state without caching negative or stale versions; a hung PawnIO
/// kernel IOCTL is isolated on at most one detached probe thread so callers
/// wait at most `WAIT_BUDGET` and never jam the bounded IPC worker pool.
pub(crate) fn cached_running_device_version() -> Option<u32> {
    const WAIT_BUDGET: Duration = Duration::from_millis(150);
    if !super::SUPPORTED {
        return None;
    }

    struct Cache {
        value: Option<u32>,
        in_flight: Option<Instant>,
        completed_gen: u64,
    }

    static STATE: (Mutex<Cache>, Condvar) = (
        Mutex::new(Cache {
            value: None,
            in_flight: None,
            completed_gen: 0,
        }),
        Condvar::new(),
    );

    struct InFlightGuard {
        armed: bool,
    }

    impl Drop for InFlightGuard {
        fn drop(&mut self) {
            if self.armed {
                let (lock, cv) = &STATE;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                guard.in_flight = None;
                guard.completed_gen = guard.completed_gen.wrapping_add(1);
                cv.notify_all();
            }
        }
    }

    if !argus_core::privilege::is_elevated() {
        return None;
    }

    let (lock, cv) = &STATE;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let start_gen = guard.completed_gen;
    let deadline = if let Some(started) = guard.in_flight {
        let Some(deadline) = started.checked_add(WAIT_BUDGET) else {
            return guard.value;
        };
        if Instant::now() >= deadline {
            // An earlier probe is already known to be stalled; return immediately
            // without spawning another thread or blocking this IPC worker.
            return guard.value;
        }
        deadline
    } else {
        let started = Instant::now();
        guard.in_flight = Some(started);
        let spawned = std::thread::Builder::new()
            .name("argus-pawnio-probe".into())
            .spawn(|| {
                let mut finish = InFlightGuard { armed: true };
                argus_core::privilege::lower_current_thread_priority();
                let value = running_device_version();
                let (lock, cv) = &STATE;
                let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                guard.value = value;
                guard.in_flight = None;
                guard.completed_gen = guard.completed_gen.wrapping_add(1);
                finish.armed = false;
                cv.notify_all();
            });
        if spawned.is_err() {
            guard.in_flight = None;
            return guard.value;
        }
        started + WAIT_BUDGET
    };

    while guard.in_flight.is_some() && guard.completed_gen == start_gen {
        let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let (next, _) = cv
            .wait_timeout(guard, rem)
            .unwrap_or_else(|e| e.into_inner());
        guard = next;
    }
    guard.value
}

fn query_binary_path(service: &Service, trace: &mut Inspection) -> Result<String> {
    trace.stage = "QueryServiceConfigW buffer size";
    let mut size = 0;
    unsafe {
        let _ = QueryServiceConfigW(service.0, None, 0, &mut size);
    }
    if size == 0 || size > 64 * 1024 {
        return Err(FOREIGN_DRIVER);
    }
    let mut data = vec![0u64; (size as usize).div_ceil(8)];
    let config = data.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    trace.stage = "QueryServiceConfigW";
    unsafe { QueryServiceConfigW(service.0, Some(config), size, &mut size) }.map_err(win)?;
    let config = unsafe { &*config };
    trace.service_type = Some(config.dwServiceType.0);
    trace.start_type = Some(config.dwStartType.0);
    trace.stage = "service type validation";
    check_service_type(config.dwServiceType)?;
    trace.stage = "service image path decoding";
    unsafe { config.lpBinaryPathName.to_string() }.map_err(|_| FOREIGN_DRIVER_DRIVER_PATH)
}

pub(super) fn registered_image_path(windows: &Path, programs: &Path) -> Option<PathBuf> {
    let service = open(SERVICE_QUERY_CONFIG).ok()??;
    let mut trace = Inspection::default();
    let raw = query_binary_path(&service, &mut trace).ok()?;
    image_path(&raw, windows, programs, &mut trace).ok()
}

pub(super) fn inspect_with_trace(
    service: &Service,
    trace: &mut Inspection,
) -> Result<(Plan, Vec<Handle>)> {
    trace.service_state = state(service).ok().map(|status| status.dwCurrentState.0);
    let raw = query_binary_path(service, trace)?;
    let windows = windows_dir()?;
    let programs = program_files()?;
    let path = image_path(&raw, &windows, &programs, trace)?;
    let pins = match pin_image(&path, &windows, &programs, trace)? {
        PinnedImage::Pinned(pins) => pins,
        PinnedImage::Missing => {
            let status = state(service).inspect_err(|_| {
                trace.stage = "QueryServiceStatusEx";
            })?;
            trace.service_state = Some(status.dwCurrentState.0);
            let plan = missing_image_plan(status.dwCurrentState)?;
            // Setup can leave ImagePath pointing at System32\drivers even
            // though the failing device is bound to an incomplete store package.
            trace.device = device::inspect().ok();
            if let Some(device) = &trace.device {
                match device.check(false) {
                    Err(super::DRIVER_LOAD_FAILED) => {
                        if trace.store_image_missing() {
                            return Err(super::STORE_IMAGE_MISSING);
                        }
                    }
                    Err(code @ (super::DEVICE_DISABLED | super::REBOOT_REQUIRED)) => {
                        return Err(code);
                    }
                    _ => {}
                }
            }
            return Ok((plan, Vec::new()));
        }
    };
    let Some(version) = image_version(&path, trace)? else {
        trace.stage = "legacy installation layout validation";
        if !path
            .as_os_str()
            .eq_ignore_ascii_case(programs.join(r"PawnIO\PawnIO.sys").as_os_str())
        {
            return Err(LEGACY_LAYOUT);
        }
        legacy::validate_installation(&programs)?;
        trace.stage = "inspection complete";
        return Ok((Plan::MigrateLegacy, pins));
    };
    let compatible = version >= MIN_VERSION;
    trace.stage = "QueryServiceStatusEx";
    let running = state(service)?.dwCurrentState == SERVICE_RUNNING;
    if compatible {
        trace.stage = "PnP device state";
        let device = trace.device.insert(device::inspect()?);
        if device.missing() {
            trace.stage = "inspection complete";
            return missing_node_plan(version, package_version()).map(|plan| (plan, pins));
        }
        if let Err(code) = device.check(running) {
            if code == super::DRIVER_LOAD_FAILED && !running && trace.store_image_missing() {
                return Err(super::STORE_IMAGE_MISSING);
            }
            return Err(code);
        }
    }
    trace.stage = "inspection complete";
    Ok((plan(true, compatible, running), pins))
}

/// The service's own diagnostic state without probing any PawnIO driver.
fn service_status_text() -> String {
    match crate::status() {
        Ok(status) => format!(
            "privileged_service={}; authorized={}; service_issue={}",
            status.state,
            status.authorized,
            crate::status_issue(&status).unwrap_or_else(|| "none".into())
        ),
        Err(error) => format!("privileged_service_query={}", error.diagnostic()),
    }
}

/// A fresh, read-only failure snapshot. Text is a fixed category or hexadecimal
/// image identity; paths, accounts and version-resource strings stay private.
pub fn diagnostic_status() -> String {
    let service = service_status_text();
    let elevated = argus_core::privilege::is_elevated();
    if !super::SUPPORTED {
        // ARM64 sensors use the privileged service only; PawnIO is irrelevant.
        return format!("elevated={elevated}; {service}");
    }
    let mut trace = Inspection {
        stage: "OpenSCManagerW/OpenServiceW",
        ..Default::default()
    };
    let result =
        open(SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS).and_then(|service| match service {
            Some(service) => inspect_current_with_trace(&service, &mut trace),
            None => {
                trace.stage = "service not installed";
                Ok(Plan::Install)
            }
        });
    let registration = legacy::registration();
    let result = result.and_then(|plan| super::plan::check_registration(plan, || registration));
    format!(
        "elevated={elevated}; {service}; uninstall={registration:?}; {}",
        trace.summary(&result)
    )
}

/// A fixed version IOCTL only: this neither loads a module nor starts a driver.
pub(crate) fn device_version() -> Option<u32> {
    let handle = Handle(
        unsafe {
            CreateFileW(
                w!(r"\\?\GLOBALROOT\Device\PawnIO"),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .inspect_err(|error| {
            argus_core::diagnostics::windows_failure("PawnIO version device open", error)
        })
        .ok()?,
    );
    let mut version = 0u32;
    let mut returned = 0;
    unsafe {
        DeviceIoControl(
            handle.0,
            (41394 << 16) | (0x861 << 2),
            None,
            0,
            Some((&mut version as *mut u32).cast()),
            4,
            Some(&mut returned),
            None,
        )
    }
    .inspect_err(|error| {
        argus_core::diagnostics::windows_failure("PawnIO version DeviceIoControl", error)
    })
    .ok()?;
    if returned != 4 {
        argus_core::diagnostics::warn(
            "PawnIO version response",
            format!("expected_bytes=4; returned_bytes={returned}"),
        );
    }
    (returned == 4).then_some(version)
}
