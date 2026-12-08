use argus_app::commands as app_commands;
use argus_core::connections::Connection;
use argus_core::filelock::LockReport;
use argus_core::services::{ServiceAction, ServiceInfo, StartType};
use argus_core::startup::StartupItem;

use super::{HostShellPort, ServicePrivilegeRouter};
use crate::AppState;
use crate::app_command::HostActionError;
use crate::native_runtime::Host;

pub fn list_services(host: &Host) -> Result<Vec<ServiceInfo>, HostActionError> {
    let mut list = app_commands::list_services(&host.app().services)?;
    let policy = host.settings().get().wsl.service_policy();
    let wsl_services = argus_core::wsl::list_services(&policy);
    list.extend(wsl_services);
    Ok(list)
}

pub fn control_service(
    host: &Host,
    name: String,
    action: ServiceAction,
) -> Result<(), HostActionError> {
    if let Some((distro, unit)) = argus_core::wsl::parse_wsl_service_name(&name) {
        let probe = host
            .settings()
            .get()
            .wsl
            .effective_service_probe(distro)
            .as_str();
        return argus_core::wsl::control_service(distro, probe, unit, action)
            .map_err(|e| HostActionError::Message(crate::errors::format_wsl_action_error(e)));
    }
    let state = host.app();
    app_commands::control_service(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        &state.services,
        name,
        action,
    )
    .map_err(Into::into)
}

pub fn set_service_start_type(
    host: &Host,
    name: String,
    start_type: StartType,
) -> Result<(), HostActionError> {
    // WSL init systems have no counterpart to the four Windows start types,
    // so the menus do not offer them for WSL services.
    if argus_core::wsl::parse_wsl_service_name(&name).is_some() {
        return Err(HostActionError::Message(argus_core::tr!(
            "settings.wsl.error.startTypeUnsupported"
        )));
    }
    let state = host.app();
    app_commands::set_service_start_type(
        state.elevated,
        &ServicePrivilegeRouter,
        &state.services,
        name,
        start_type,
    )
    .map_err(Into::into)
}

pub fn delete_service(
    state: &AppState,
    name: String,
) -> Result<app_commands::ServiceDeletion, HostActionError> {
    app_commands::delete_service(
        state.elevated,
        &state.sampler,
        &ServicePrivilegeRouter,
        &state.services,
        name,
    )
    .map_err(Into::into)
}

/// Writes the start type of a packaged service to the registry, after the SCM
/// refused it and the user agreed.
pub fn set_service_start_type_registry(
    state: &AppState,
    name: String,
    start_type: StartType,
) -> Result<(), HostActionError> {
    app_commands::set_service_start_type_registry(
        state.elevated,
        &ServicePrivilegeRouter,
        &state.services,
        name,
        start_type,
    )
    .map_err(Into::into)
}

/// Opens the Windows Services console, for what Argus does not cover.
pub fn open_services_console() -> Result<(), String> {
    app_commands::open_services_console(&HostShellPort(None))
}

pub fn list_startup(state: &AppState) -> Vec<StartupItem> {
    app_commands::list_startup(&state.meta)
}

pub fn set_startup_enabled(id: String, enabled: bool) -> Result<(), HostActionError> {
    app_commands::set_startup_enabled(id, enabled).map_err(Into::into)
}

pub fn delete_startup_item(id: String) -> Result<(), HostActionError> {
    app_commands::delete_startup_item(id).map_err(Into::into)
}

pub fn list_connections() -> Vec<Connection> {
    app_commands::list_connections()
}

pub fn close_connection(
    state: &AppState,
    local_address: String,
    local_port: u16,
    remote_address: String,
    remote_port: u16,
) -> Result<(), HostActionError> {
    app_commands::close_connection(
        state.elevated,
        &ServicePrivilegeRouter,
        local_address,
        local_port,
        remote_address,
        remote_port,
    )
    .map_err(Into::into)
}

pub fn find_lockers(paths: Vec<String>) -> Result<LockReport, HostActionError> {
    app_commands::find_lockers(&ServicePrivilegeRouter, paths).map_err(Into::into)
}
