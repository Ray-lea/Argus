use std::path::{Component, Path, PathBuf, Prefix};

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
use super::plan::{Plan, missing_node_plan, package_version, plan, reuse_or_inspect};
use super::{
    FOREIGN_DRIVER, FOREIGN_DRIVER_DRIVER_PATH, FOREIGN_DRIVER_IDENTITY,
    FOREIGN_DRIVER_SERVICE_TYPE, FOREIGN_DRIVER_THIRD_PARTY_LOCATION, LEGACY_LAYOUT, MIN_VERSION,
    NOT_READY, UNSAFE_DRIVER_PATH, UNSAFE_SETUP_PATH, WRITABLE_DRIVER_STORE,
};
use crate::util::{Handle, Result, win};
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
    pub(super) device_version: Option<u32>,
    pub(super) image_path: Option<PathBuf>,
    pub(super) failed_path: Option<PathBuf>,
    pub(super) path_check: Option<security::PathInspection>,
}

impl Inspection {
    pub(super) fn summary(&self, result: &Result<Plan>) -> String {
        let outcome = match result {
            Ok(Plan::Ready) => "ready".into(),
            Ok(Plan::Start) => "start required".into(),
            Ok(Plan::Install) => "install/update required".into(),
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

fn windows_dir() -> Result<PathBuf> {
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

/// Keep every directory below the known protected root pinned while reading
/// the version and, for a stopped driver, until StartService finishes.
fn pin_image(
    path: &Path,
    windows: &Path,
    programs: &Path,
    trace: &mut Inspection,
) -> Result<Vec<Handle>> {
    let root = if path
        .to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(&windows.to_string_lossy().to_ascii_lowercase())
    {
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
    chain
        .into_iter()
        .map(|part| {
            trace.stage = "driver path owner/ACL/reparse validation";
            trace.path_component = if part == path {
                "driver file"
            } else if part == root {
                "protected root"
            } else if part.as_os_str().eq_ignore_ascii_case(
                windows
                    .join(r"System32\DriverStore\FileRepository")
                    .as_os_str(),
            ) {
                "FileRepository directory"
            } else {
                "ancestor directory"
            };
            let mut check = security::PathInspection::default();
            security::inspect_path_with(part, &mut check).map_err(|error| {
                trace.failed_path = Some(part.to_owned());
                trace.path_check = Some(check);
                driver_path_error(part, windows, error)
            })
        })
        .collect()
}

pub(super) fn driver_path_error(path: &Path, windows: &Path, error: security::PathError) -> u32 {
    if let security::PathError::Os(code) = error {
        return code;
    }
    if error == security::PathError::Writable
        && path.as_os_str().eq_ignore_ascii_case(
            windows
                .join(r"System32\DriverStore\FileRepository")
                .as_os_str(),
        )
    {
        WRITABLE_DRIVER_STORE
    } else {
        UNSAFE_DRIVER_PATH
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

pub(super) fn inspect(service: &Service) -> Result<(Plan, Vec<Handle>)> {
    inspect_with_trace(service, &mut Inspection::default())
}

/// Reusing a loaded device never loads the SCM image from disk. Keep this
/// separate from `inspect`, which must pin and validate the image before start.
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
/// GUI cannot open the admin-only device. Older services omit this optional
/// Ping field, so they retain the existing protected-image preflight.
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
    // Only the service/elevated helper may open the admin-only device.
    if !argus_core::privilege::is_elevated() {
        return None;
    }
    let service = open(SERVICE_QUERY_STATUS).ok()??;
    (state(&service).ok()?.dwCurrentState == SERVICE_RUNNING)
        .then(device_version)
        .flatten()
}

fn inspect_with_trace(service: &Service, trace: &mut Inspection) -> Result<(Plan, Vec<Handle>)> {
    trace.service_state = state(service).ok().map(|status| status.dwCurrentState.0);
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
    let raw =
        unsafe { config.lpBinaryPathName.to_string() }.map_err(|_| FOREIGN_DRIVER_DRIVER_PATH)?;
    let windows = windows_dir()?;
    let programs = program_files()?;
    let path = image_path(&raw, &windows, &programs, trace)?;
    let pins = pin_image(&path, &windows, &programs, trace)?;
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
        device.check(running)?;
    }
    trace.stage = "inspection complete";
    Ok((plan(true, compatible, running), pins))
}

/// A fresh, read-only failure snapshot. Text is a fixed category or hexadecimal
/// image identity; paths, accounts and version-resource strings stay private.
pub fn diagnostic_status() -> String {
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
    let service = match crate::status() {
        Ok(status) => format!(
            "privileged_service={}; authorized={}; service_issue={}",
            status.state,
            status.authorized,
            crate::status_issue(&status).unwrap_or_else(|| "none".into())
        ),
        Err(error) => format!("privileged_service_query={}", error.diagnostic()),
    };
    format!(
        "elevated={}; {service}; {}",
        argus_core::privilege::is_elevated(),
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
