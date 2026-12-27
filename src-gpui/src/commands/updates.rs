use argus_app::commands as app_commands;

use super::HostShellPort;
use super::settings::settings_view;
use crate::native_runtime::Host;
use crate::settings::{SettingsView, UpdateChannel, UpdateRoute};
use crate::updater::{self, UpdateStatus};

pub fn update_status(app: &Host) -> UpdateStatus {
    updater::status(app)
}

/// Starts a check; progress arrives as `update-status` events.
pub fn check_update(app: &Host) -> UpdateStatus {
    let handle = app.clone();
    crate::async_runtime::spawn(async move { updater::check(&handle).await });
    updater::status(app)
}

/// Runs the downloaded installer; Argus exits and the installer relaunches it.
pub fn install_update(app: &Host) -> Result<(), updater::InstallError> {
    updater::install(app)
}

pub fn set_update_settings(
    app: &Host,
    check: bool,
    channel: UpdateChannel,
    route: UpdateRoute,
    proxy: String,
) -> Result<SettingsView, String> {
    let proxy = updater::normalize_proxy(&proxy)?;
    let store = app.settings();
    let previous = store.get();
    let changed_route =
        previous.update_route != route || (route.uses_proxy() && previous.update_proxy != proxy);
    store
        .update(|s| {
            s.update_check = check;
            s.update_channel = channel;
            s.update_route = route;
            s.update_proxy = proxy;
        })
        .map_err(|e| argus_core::os_message::io_error(&e))?;
    // A downloaded update, and what a check under way finds, belong to the
    // old channel. Look at the new one now only where checks unasked for
    // may run (automatic checks on, onboarding behind); otherwise "Check
    // now" is the request.
    if previous.update_channel != channel {
        updater::reset(app);
        if updater::unasked_checks_allowed(check, store.get().onboarding) {
            let handle = app.clone();
            crate::async_runtime::spawn(async move { updater::check(&handle).await });
        }
    } else if changed_route {
        updater::reroute(app);
    }
    Ok(settings_view(app))
}

pub fn open_release_page(
    app: &Host,
    version: String,
    portable_download: bool,
) -> Result<(), String> {
    updater::open_release_page(
        &version,
        portable_download && app.settings().get().update_route == UpdateRoute::Official,
    )
}

pub fn open_sensor_driver_page() -> Result<(), String> {
    app_commands::open_sensor_driver_page(&HostShellPort(None))
}

/// Opens the same project homepage shown in Settings and the installer.
pub fn open_homepage() -> Result<(), String> {
    app_commands::open_homepage(&HostShellPort(None))
}

/// Opens the source repository, where releases and issues are too.
pub fn open_repository() -> Result<(), String> {
    app_commands::open_repository(&HostShellPort(None), updater::REPO)
}

/// Opens the website's download page in the interface language: where a
/// portable copy is sent for the installer.
pub fn open_download_page() -> Result<(), String> {
    app_commands::open_download_page(&HostShellPort(None))
}

/// Opens one of the project's pages named by `argus_app::commands::project_page`.
pub fn open_project_page(page: String) -> Result<(), String> {
    app_commands::open_project_page(&HostShellPort(None), updater::REPO, page)
}

/// Opens the hardware support form with its title and code filled in.
pub fn open_hardware_issue(title: &str, code: &str) -> Result<(), String> {
    app_commands::open_hardware_issue(&HostShellPort(None), updater::REPO, title, code)
}

/// Opens the guide's section on resolving an error, in the interface's
/// language where the guide has it.
pub fn open_help(help: crate::help::Help) -> Result<(), String> {
    use argus_app::ports::ShellPort as _;
    HostShellPort(None).open_url(&help.url(app_commands::homepage(), argus_core::i18n::locale()))
}

/// Opens the newest release on GitHub, with the installer among its files.
pub fn open_latest_release() -> Result<(), String> {
    app_commands::open_latest_release(&HostShellPort(None), updater::REPO)
}

/// Opens the group invitation in the default browser, which hands it to QQ.
pub fn open_community() -> Result<(), String> {
    app_commands::open_community(&HostShellPort(None))
}

/// Opens the Telegram channel in the default browser, which offers to hand it
/// to Telegram.
pub fn open_channel() -> Result<(), String> {
    app_commands::open_channel(&HostShellPort(None))
}
