use argus_app::commands as app_commands;
use argus_core::connections::Connection;
use argus_core::eventlog::{EventList, EventQuery};
use argus_core::filelock::LockReport;
use argus_core::services::{ServiceAction, ServiceInfo, StartType};
use argus_core::startup::StartupItem;

use super::{HostShellPort, ServicePrivilegeRouter};
use crate::AppState;
use crate::app_command::HostActionError;

pub fn list_services(state: &AppState) -> Result<Vec<ServiceInfo>, HostActionError> {
    app_commands::list_services(&state.services).map_err(Into::into)
}

pub fn control_service(
    state: &AppState,
    name: String,
    action: ServiceAction,
) -> Result<(), HostActionError> {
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
    state: &AppState,
    name: String,
    start_type: StartType,
) -> Result<(), HostActionError> {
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

pub fn list_events(query: EventQuery) -> EventList {
    argus_app::event_log::list_events(query)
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
