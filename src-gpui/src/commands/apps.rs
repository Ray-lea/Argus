//! Installed programs listing and launching their own uninstallers.
use argus_core::apps::{InstalledApp, UninstallError};

pub fn list_installed_apps() -> Vec<InstalledApp> {
    argus_core::apps::list_installed_apps()
}

pub fn uninstall_app(id: &str) -> Result<(), UninstallError> {
    argus_core::apps::uninstall_app(id)
}
