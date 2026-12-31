use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use argus_app::commands as app_commands;
use argus_app::preferences::Preferences;
use argus_app::settings::transfer::{ImportedConfig, TransferError, TransferOp};
use argus_core::rules::{ProcessRule, RuleStats};
use argus_service::ServiceStatus;

use super::{HostShellPort, ServicePrivilegeRouter};
use crate::AppState;
use crate::app_command::HostActionError;
use crate::autostart;
use crate::help::Guided;
use crate::hotkey::HotkeyError;
use crate::native_runtime::{Host, HostEvent};
use crate::settings::{
    DesktopMonitorPatch, GraphicsAdapter, HostGraphicsPort, Language, Settings, SettingsView,
    TaskbarMonitorPatch, Theme, ThresholdsPatch, TrayPatch, Unsaved, graphics_adapter_log,
};
use crate::shell::hotkey::{HotkeyChange, HotkeyFinish};

pub(super) fn settings_view(app: &Host) -> SettingsView {
    settings_view_with(app, false)
}

fn settings_view_with(app: &Host, refresh_gpus: bool) -> SettingsView {
    let store = app.settings();
    let mut settings = store.get();
    if store.unread() {
        settings.history = false;
        settings.hotkey_enabled = false;
        settings.update_check = false;
    }
    SettingsView {
        settings,
        autostart: autostart::enabled(&app.package_info().name),
        hotkey_error: crate::shell::hotkey::error(app),
        default_hotkey: crate::settings::DEFAULT_HOTKEY,
        graphics_adapters: crate::settings::list_graphics_adapters(refresh_gpus),
        unread: store.unread(),
        history_left_behind: None,
    }
}

pub fn get_settings(app: &Host) -> SettingsView {
    settings_view_with(app, true)
}

pub fn privileged_service_status() -> Result<ServiceStatus, Guided> {
    argus_service::status().map_err(|issue| crate::errors::service_failure(&issue))
}

pub fn manage_privileged_service(
    state: &AppState,
    action: argus_service::ManageServiceAction,
) -> Result<ServiceStatus, Guided> {
    let status = argus_service::manage(action)
        .inspect_err(|issue| {
            log::warn!(
                "privileged service {} failed: {}",
                argus_core::diagnostics::action(action.as_str()),
                issue.diagnostic()
            );
        })
        .map_err(|issue| crate::errors::service_failure(&issue))?;
    if matches!(
        action,
        argus_service::ManageServiceAction::Start | argus_service::ManageServiceAction::Install
    ) {
        state.sampler.send(crate::sampler::Control::Refresh);
    }
    Ok(status)
}

/// Updates the catalog locale and returns the new view; save with
/// [`save_change`]. See [`app_commands::set_language`].
pub fn set_language(app: &Host, language: Language) -> (SettingsView, Unsaved) {
    let unsaved =
        app_commands::set_language(app.settings(), &HostShellPort(Some(app)), language, |loc| {
            crate::language_plugins::leave(loc);
        });
    // The offered release's notes, in the new language where it has them.
    crate::updater::language_changed(app);
    (settings_view(app), unsaved)
}

/// Makes the language plugin with this id, whose texts already show, the one
/// Argus starts with; none goes back to the built-in language. Save with
/// [`save_change`].
pub fn set_language_plugin(app: &Host, id: Option<String>) -> (SettingsView, Unsaved) {
    let stop = id.is_none();
    let unsaved = app
        .settings()
        .change(move |s| s.language_plugin.clone_from(&id));
    if stop {
        crate::language_plugins::show(app, None);
    }
    (settings_view(app), unsaved)
}

/// Applies the theme and returns the new view; save with [`save_change`].
/// See [`app_commands::set_theme`].
pub fn set_theme(app: &Host, theme: Theme) -> (SettingsView, Unsaved) {
    let unsaved = app_commands::set_theme(app.settings(), &HostShellPort(Some(app)), theme);
    (settings_view(app), unsaved)
}

/// Saves a change the interface thread made, off that thread. A failure
/// reaches the interface as the failure of `command`, the command that made
/// the change (`HostEvent::SettingsNotSaved`); the change stays in effect,
/// and the next save writes it.
pub fn save_change(app: &Host, unsaved: &Unsaved, command: &'static str) {
    if let Err(error) = app.settings().save(unsaved) {
        app.emit(HostEvent::SettingsNotSaved {
            command,
            error: argus_core::os_message::io_error(&error),
        });
    }
}

/// The administrator start's state, for settings and onboarding.
pub fn administrator_status(app: &Host) -> argus_service::admin::Status {
    crate::admin::status(app)
}

/// Turns the administrator start on or off (`admin::set_mode`).
pub fn set_administrator_mode(
    app: &Host,
    enabled: bool,
    defer: bool,
    repair: Option<bool>,
) -> Result<argus_service::admin::Status, Guided> {
    crate::admin::set_mode(app, enabled, defer, repair)
}

/// Applies a deferred administrator start change.
pub fn apply_administrator_mode(app: &Host) -> Result<(), Guided> {
    crate::admin::apply_mode(app)
}

/// Records that the onboarding of `version` was completed or skipped.
pub fn complete_onboarding(app: &Host, version: u32) -> Result<SettingsView, String> {
    app_commands::complete_onboarding(app.settings(), version)?;
    Ok(settings_view(app))
}

/// Whether the first start of a new version shows what it changed.
pub fn set_whats_new(app: &Host, enabled: bool) -> Result<SettingsView, String> {
    app_commands::set_whats_new(app.settings(), enabled)?;
    Ok(settings_view(app))
}

/// Whether a Windows notification says that an update waits.
pub fn set_update_notify(app: &Host, enabled: bool) -> Result<SettingsView, String> {
    app_commands::set_update_notify(app.settings(), enabled)?;
    Ok(settings_view(app))
}

/// Saves the factor Argus multiplies its measured CPU power readings by; the
/// readings follow from the next sample. See
/// [`app_commands::set_power_calibration`].
pub fn set_power_calibration(app: &Host, factor: f32) -> Result<SettingsView, String> {
    app_commands::set_power_calibration(app.settings(), &app.app().sampler, factor)?;
    Ok(settings_view(app))
}

/// Draws the interface with the graphics card or, turned off, with the
/// system's software rasterizer. The open windows change renderer in place.
pub fn set_hardware_acceleration(app: &Host, enabled: bool) -> Result<SettingsView, String> {
    app_commands::set_hardware_acceleration(app.settings(), &HostGraphicsPort, enabled)?;
    Ok(settings_view_with(app, true))
}

/// Selects which hardware graphics adapter draws the interface while hardware
/// acceleration on. The open windows move to the selected adapter in place.
pub fn set_graphics_adapter(app: &Host, adapter: GraphicsAdapter) -> Result<SettingsView, String> {
    let log_id = graphics_adapter_log(&adapter);
    app_commands::set_graphics_adapter(app.settings(), &HostGraphicsPort, adapter, &log_id)?;
    Ok(settings_view_with(app, true))
}

/// Records that the first start of this version has been dealt with, so what
/// it changed does not show again.
pub fn note_version_seen(app: &Host) -> Result<SettingsView, String> {
    app_commands::note_version_seen(app.settings(), env!("CARGO_PKG_VERSION"))?;
    Ok(settings_view(app))
}

pub fn set_close_to_tray(app: &Host, value: bool) -> Result<SettingsView, String> {
    app_commands::set_close_to_tray(app.settings(), value)?;
    Ok(settings_view(app))
}

/// Updates AI access and toggles the automation pipe. See
/// [`app_commands::set_ai_access`].
pub fn set_ai_access(app: &Host, value: bool) -> Result<SettingsView, String> {
    app_commands::set_ai_access(app.settings(), value, |on| {
        crate::automation::apply(app, on)
    })?;
    Ok(settings_view(app))
}

pub fn ai_access_status(app: &Host) -> argus_app::automation::AccessStatus {
    crate::automation::status(app)
}

/// See [`app_commands::set_tray`].
pub fn set_tray(app: &Host, patch: TrayPatch) -> Result<SettingsView, String> {
    app_commands::set_tray(app.settings(), &HostShellPort(Some(app)), patch)?;
    Ok(settings_view(app))
}

/// The desktop monitor's settings; each one given changes. The interface
/// shows, hides or rearranges the monitor's window from the settings
/// returned.
pub fn set_desktop_monitor(app: &Host, patch: DesktopMonitorPatch) -> Result<SettingsView, String> {
    app_commands::set_desktop_monitor(app.settings(), patch)?;
    Ok(settings_view(app))
}

/// The taskbar monitor's settings; each one given changes, and the monitor
/// follows at once.
pub fn set_taskbar_monitor(app: &Host, patch: TaskbarMonitorPatch) -> Result<SettingsView, String> {
    app_commands::set_taskbar_monitor(app.settings(), &HostShellPort(Some(app)), patch)?;
    Ok(settings_view(app))
}

/// The limits that colour the monitors' readings and the tray icon. The
/// interface colours the monitors from the settings returned; the tray
/// icon follows with its next sample.
pub fn set_thresholds(app: &Host, patch: ThresholdsPatch) -> Result<SettingsView, String> {
    app_commands::set_thresholds(app.settings(), patch)?;
    crate::shell::apply_thresholds(&app.settings().get().thresholds);
    Ok(settings_view(app))
}

/// How often to sample while minimized and while in the tray, ms; takes
/// effect at once.
pub fn set_background_intervals(
    app: &Host,
    minimized: u64,
    tray: u64,
) -> Result<SettingsView, String> {
    app_commands::set_background_intervals(app.settings(), &app.app().sampler, minimized, tray)?;
    Ok(settings_view(app))
}

/// Replaces the show/hide hotkey and turns it on: registers it, and leaves
/// the change to save off the interface thread and then to complete on it
/// ([`finish_hotkey`]). On failure the old one stays.
pub fn set_hotkey(app: &Host, hotkey: String) -> Result<HotkeyChange, HotkeyError> {
    crate::shell::hotkey::set(app, &hotkey)
}

/// Turns the hotkey on or off, keeping the combination; completed as
/// [`set_hotkey`].
pub fn set_hotkey_enabled(app: &Host, enabled: bool) -> Result<HotkeyChange, HotkeyError> {
    crate::shell::hotkey::set_enabled(app, enabled)
}

/// Completes a hotkey change on the interface thread once its save is over:
/// the settings it answers with, or why it failed, and the change back
/// that a failure made, to save in turn.
pub fn finish_hotkey(
    app: &Host,
    finish: HotkeyFinish,
    saved: std::io::Result<()>,
) -> (Result<SettingsView, HotkeyError>, Option<Unsaved>) {
    let (result, undo) = finish.run(app, saved);
    (result.map(|()| settings_view(app)), undo)
}

/// Frees the hotkey while the settings page records a new one.
pub fn suspend_hotkey(app: &Host) {
    crate::shell::hotkey::suspend(app);
}

/// Registers the saved hotkey again: after recording, or to retry one that
/// another program held.
pub fn resume_hotkey(app: &Host) -> SettingsView {
    crate::shell::hotkey::resume(app);
    settings_view(app)
}

pub fn set_autostart(app: &Host, enabled: bool) -> Result<SettingsView, String> {
    let product = &app.package_info().name;
    if !enabled {
        autostart::disable(product)?;
    } else if let Some(path) = argus_service::admin::launcher(&app.config().identifier) {
        autostart::enable_admin(app, &path)?;
    } else if autostart::running_as_copy() {
        // Enabling as usual would name this copy of the task manager replacement.
        autostart::enable_installed(product)?;
    } else {
        autostart::enable_current(product)?;
    }
    Ok(settings_view(app))
}

/// Replaces the process rules and applies them to running processes at once.
pub fn set_rules(app: &Host, rules: Vec<ProcessRule>) -> Result<SettingsView, String> {
    app_commands::set_rules(app.settings(), &app.app().sampler, rules, |rules| {
        app.app().rules.set_rules(rules);
    })?;
    Ok(settings_view(app))
}

pub fn rule_stats(state: &AppState) -> HashMap<String, RuleStats> {
    state.rules.stats()
}

/// The explicit switch action may request UAC; startup never does. Persist
/// only after the driver is ready, so cancellation/failure leaves it off.
/// `replace`: the user agreed to replace a PawnIO registration other software
/// made, after a replaceable failure.
pub fn set_kernel_sensors(
    app: &Host,
    enabled: bool,
    replace: bool,
) -> Result<SettingsView, argus_app::ports::KernelSensorError> {
    app_commands::set_kernel_sensors(
        app.settings(),
        &app.app().sampler,
        &ServicePrivilegeRouter,
        enabled,
        replace,
    )?;
    Ok(settings_view(app))
}

/// Stamps local time and exports settings and preferences. See
/// [`app_commands::export_config`].
pub fn export_config(
    app: &Host,
    path: PathBuf,
    preferences: Preferences,
) -> Result<(), HostActionError> {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    app_commands::export_config(
        app.settings(),
        &preferences,
        env!("CARGO_PKG_VERSION"),
        now,
        &path,
    )
    .map_err(|(op, error)| HostActionError::Transfer { op, error })
}

/// See [`app_commands::read_config_import`].
pub fn read_config_import(path: PathBuf) -> Result<ImportedConfig, HostActionError> {
    app_commands::read_config_import(&path)
        .map_err(|(op, error)| HostActionError::Transfer { op, error })
}

/// Flushes pending host settings before applying imported ones. See
/// [`app_commands::apply_imported_settings`].
pub fn apply_imported_settings(
    app: &Host,
    imported: Settings,
) -> Result<Settings, HostActionError> {
    crate::flush_settings(app);
    app_commands::apply_imported_settings(app.settings(), &imported)
        .map_err(|(op, error)| HostActionError::Transfer { op, error })
}

/// Waits for queued preference replacement to reach disk (rolling back
/// `previous_settings` if it fails), then relaunches Argus.
pub fn finish_config_import(
    app: &Host,
    previous_settings: Settings,
    prefs_write: Receiver<std::io::Result<()>>,
) -> Result<(), HostActionError> {
    let outcome = match prefs_write.recv_timeout(Duration::from_secs(10)) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(std::io::Error::from(std::io::ErrorKind::TimedOut)),
        Err(RecvTimeoutError::Disconnected) => {
            Err(std::io::Error::other("preference writer disconnected"))
        }
    };
    argus_view_logic::prefs::flush(Duration::from_secs(2));
    if let Err(error) = outcome {
        app_commands::rollback_imported_settings(app.settings(), previous_settings);
        return Err(HostActionError::Transfer {
            op: TransferOp::ImportApply,
            error: TransferError::from(error),
        });
    }
    crate::restart::relaunch(app).map_err(|error| HostActionError::Transfer {
        op: TransferOp::Restart,
        error: TransferError::from(error),
    })
}
