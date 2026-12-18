//! Device manager queries and writes: the tree, one device's details and
//! the volume list come from the configuration manager without elevation;
//! writes go through the privileged service when Argus is not elevated.
use super::ServicePrivilegeRouter;
use crate::AppState;
use crate::app_command::HostActionError;
use argus_app::commands as app_commands;
use argus_service::DeviceOpOutcome;

pub fn list_devices(include_hidden: bool) -> argus_core::devices::DeviceTree {
    argus_core::devices::enumerate_devices(include_hidden)
}

pub fn device_details(id: &str) -> Option<argus_core::devices::DeviceDetails> {
    argus_core::devices::device_details(id)
}

/// The fixed local volumes with their free and total space.
pub fn list_volumes() -> Vec<argus_core::volumes::VolumeSpace> {
    argus_core::volumes::list_volumes()
}

pub fn set_device_state(
    state: &AppState,
    instance_id: String,
    enable: bool,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::set_device_state(state.elevated, &ServicePrivilegeRouter, instance_id, enable)
        .map_err(Into::into)
}

pub fn remove_device(
    state: &AppState,
    instance_id: String,
    delete_driver: bool,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::remove_device(
        state.elevated,
        &ServicePrivilegeRouter,
        instance_id,
        delete_driver,
    )
    .map_err(Into::into)
}

pub fn rescan_devices(
    state: &AppState,
    synchronous: bool,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::rescan_devices(state.elevated, &ServicePrivilegeRouter, synchronous)
        .map_err(Into::into)
}

/// The third-party driver packages installed on the machine.
pub fn list_driver_packages() -> Vec<argus_core::device_drivers::DriverPackage> {
    argus_core::device_drivers::list_driver_packages()
}

/// Searches Windows Update for driver updates.
pub fn search_driver_updates() -> argus_core::device_drivers::DriverUpdateSearch {
    argus_core::device_drivers::search_driver_updates()
}

pub fn install_driver(
    state: &AppState,
    inf_path: String,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::install_driver(state.elevated, &ServicePrivilegeRouter, inf_path)
        .map_err(Into::into)
}

pub fn rollback_driver(
    state: &AppState,
    instance_id: String,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::rollback_driver(state.elevated, &ServicePrivilegeRouter, instance_id)
        .map_err(Into::into)
}

pub fn set_wake_armed(
    state: &AppState,
    instance_id: String,
    enable: bool,
) -> Result<DeviceOpOutcome, HostActionError> {
    app_commands::set_wake_armed(state.elevated, &ServicePrivilegeRouter, instance_id, enable)
        .map_err(Into::into)
}

/// Opens the system Device Manager; only called on a user's click.
pub fn open_device_manager() -> Result<(), String> {
    open_system_tool("devmgmt.msc")
}

/// Opens the system "Add legacy hardware" wizard; only on a user's click.
pub fn open_add_hardware_wizard() -> Result<(), String> {
    open_system_tool("hdwwiz.cpl")
}

#[cfg(windows)]
fn open_system_tool(target: &str) -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::PCWSTR;
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(argus_core::tr!(
            "host.openSystemToolFailed",
            target = target
        ))
    }
}

#[cfg(not(windows))]
fn open_system_tool(_target: &str) -> Result<(), String> {
    Err(argus_core::tr!(
        "host.openSystemToolFailed",
        target = _target
    ))
}
