use windows::Win32::Foundation::{NTSTATUS, RtlNtStatusToDosError};
use windows::Win32::System::Services::{
    SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STOPPED,
};

use super::probe::{Inspection, inspect_current_with_trace, open};
use super::{MIN_DEVICE_VERSION, MISSING_DRIVER_IMAGE, NOT_READY, REBOOT_REQUIRED};
use super::{legacy, package};
use crate::util::{self, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Plan {
    Ready,
    Start,
    Install,
    /// A stopped service whose registered driver image (or an intermediate
    /// folder below the verified protected root) is missing on disk: run
    /// the official setup to restore it.
    RepairMissingImage,
    /// A compatible driver whose `Root\PawnIO` node is gone: official
    /// uninstall, then install, recreates it.
    Reinstall,
    MigrateLegacy,
}

pub(super) fn plan(installed: bool, compatible: bool, running: bool) -> Plan {
    if !installed || !compatible {
        Plan::Install
    } else if running {
        Plan::Ready
    } else {
        Plan::Start
    }
}

/// The driver creates its device only for the `Root\PawnIO` node, which a
/// rerun of the pinned setup does not restore: it exits 183 while its version
/// is registered. Its uninstall clears that registration (keeping the service
/// and driver package), after which install recreates the node. A driver newer
/// than the pinned setup belongs to other software and is never downgraded.
pub(super) fn missing_node_plan(
    installed: (u32, u32, u32, u32),
    pinned: Option<(u32, u32, u32, u32)>,
) -> Result<Plan> {
    if pinned.is_some_and(|pinned| installed <= pinned) {
        Ok(Plan::Reinstall)
    } else {
        Err(NOT_READY)
    }
}

/// A stopped registration whose driver image is missing on disk can be
/// repaired by running the official setup, which rewrites `ImagePath` to
/// DriverStore. A driver still loaded in memory is not overwritten while
/// its disk image is gone.
pub(super) fn missing_image_plan(state: SERVICE_STATUS_CURRENT_STATE) -> Result<Plan> {
    if state == SERVICE_STOPPED {
        Ok(Plan::RepairMissingImage)
    } else {
        Err(MISSING_DRIVER_IMAGE)
    }
}

pub(super) fn start_precheck(plan: Plan) -> Result<()> {
    match plan {
        Plan::Ready | Plan::Start => Ok(()),
        Plan::RepairMissingImage => Err(MISSING_DRIVER_IMAGE),
        Plan::Install | Plan::Reinstall | Plan::MigrateLegacy => Err(NOT_READY),
    }
}

pub(super) fn package_version() -> Option<(u32, u32, u32, u32)> {
    parse_version(package::version())
}

pub(super) fn parse_version(text: &str) -> Option<(u32, u32, u32, u32)> {
    let parts = text
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    match parts[..] {
        [a, b, c] => Some((a, b, c, 0)),
        [a, b, c, d] => Some((a, b, c, d)),
        _ => None,
    }
}

pub(super) fn finish_preparation(
    plan: Plan,
    install: impl FnOnce() -> Result<()>,
    start: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if plan == Plan::Ready {
        return Ok(());
    }
    if matches!(
        plan,
        Plan::Install | Plan::RepairMissingImage | Plan::Reinstall | Plan::MigrateLegacy
    ) {
        install()?;
    }
    start()
}

pub(super) fn installer_exit(code: Option<i32>) -> Result<()> {
    match code.map(|code| code as u32) {
        Some(0) => Ok(()),
        Some(code) => Err(code),
        None => Err(31),
    }
}

pub(super) fn reuse_or_inspect(
    running: bool,
    version: Option<u32>,
    trace: &mut Inspection,
    check_running: impl FnOnce(&mut Inspection) -> Result<()>,
    inspect_image: impl FnOnce(&mut Inspection) -> Result<Plan>,
) -> Result<Plan> {
    if running && version.is_some_and(|version| version >= MIN_DEVICE_VERSION) {
        check_running(trace)?;
        Ok(Plan::Ready)
    } else {
        let plan = inspect_image(trace)?;
        // An updated image on disk cannot replace the still-loaded old code.
        if plan == Plan::Ready && version.is_some_and(|version| version < MIN_DEVICE_VERSION) {
            return Err(REBOOT_REQUIRED);
        }
        Ok(plan)
    }
}

/// Check before UAC/download and again under the setup lock. A running
/// device and a start-only plan never depend on the uninstall registry.
pub(super) fn check_registration(
    plan: Plan,
    read: impl FnOnce() -> legacy::Registration,
) -> Result<Plan> {
    if !matches!(
        plan,
        Plan::Install | Plan::Reinstall | Plan::RepairMissingImage
    ) {
        return Ok(plan);
    }
    match read() {
        Ok(Some(v)) if Some(v) > package_version() => Err(super::NEWER_INSTALLED),
        // Missing node: never start with an uninstall on unverifiable data.
        // Setup itself can restore a missing DisplayVersion. For other
        // errors allow setup to inspect the registration, but never remove
        // it without a validated version on an actual 183.
        Err(_) if plan == Plan::Reinstall => Ok(Plan::Install),
        _ => Ok(plan),
    }
}

pub(super) fn current_plan() -> Result<Plan> {
    let Some(service) = util::stage(
        "PawnIO OpenServiceW",
        open(SERVICE_QUERY_CONFIG | SERVICE_QUERY_STATUS),
    )?
    else {
        return check_registration(Plan::Install, legacy::registration);
    };
    let mut trace = Inspection::default();
    let result = inspect_current_with_trace(&service, &mut trace)
        .and_then(|plan| check_registration(plan, legacy::registration));
    if let Err(code) = &result {
        argus_core::diagnostics::warn(
            "PawnIO precheck failed",
            format!(
                "{}; {}",
                argus_core::diagnostics::code(*code),
                trace.summary(&Err(*code))
            ),
        );
    }
    result
}

pub(super) fn normalize_installer_exit(code: Option<i32>, legacy: bool) -> Option<i32> {
    // 2.0.1 returns NTSTATUS, whereas 2.2.0 returns DOS errors.
    code.map(|value| {
        if legacy && value < 0 {
            unsafe { RtlNtStatusToDosError(NTSTATUS(value)) as i32 }
        } else {
            value
        }
    })
}

pub(super) fn migrate_then_install(
    uninstall: impl FnOnce() -> Result<()>,
    removed: impl FnOnce() -> Result<bool>,
    install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    uninstall()?;
    if !removed()? {
        return Err(REBOOT_REQUIRED);
    }
    install()
}

/// Repairs a missing `Root\PawnIO` node (see `missing_node_plan`). The
/// uninstall exits 0 again when nothing is registered, so an interrupted
/// repair can be retried.
pub(super) fn reinstall(
    uninstall: impl FnOnce() -> Result<()>,
    install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    uninstall()?;
    install()
}

const ALREADY_INSTALLED: u32 = 183;

/// The pinned setup exits 183 and changes nothing while its own version is
/// registered, also after other software deleted the `PawnIO` service or
/// pointed it back at its own driver. Its uninstall clears that registration
/// (keeping the driver package), after which install registers the service
/// and node again. A newer registered version belongs to other software and
/// is never downgraded.
pub(super) fn install_or_repair(
    install: impl Fn() -> Result<()>,
    uninstall: impl FnOnce() -> Result<()>,
    registered: impl FnOnce() -> Option<(u32, u32, u32, u32)>,
    pinned: Option<(u32, u32, u32, u32)>,
) -> Result<()> {
    match install() {
        Err(ALREADY_INSTALLED) => {}
        result => return result,
    }
    match (registered(), pinned) {
        (Some(version), Some(limit)) if version > limit => return Err(super::NEWER_INSTALLED),
        (Some(_), Some(_)) => uninstall()?,
        _ => return Err(super::INSTALL_CONFLICT),
    }
    install().map_err(|code| match code {
        ALREADY_INSTALLED => super::INSTALL_CONFLICT,
        other => other,
    })
}
