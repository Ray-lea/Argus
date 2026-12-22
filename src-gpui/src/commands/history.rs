use argus_app::commands as app_commands;
use argus_core::history;
use argus_core::tr;

use super::HostShellPort;
use super::settings::settings_view;
use crate::HistoryDir;
use crate::native_runtime::Host;
use crate::settings::{HistoryOptionsPatch, SettingsView};

pub(super) fn history_location(dir: &HistoryDir) -> app_commands::HistoryLocation<'_> {
    app_commands::HistoryLocation {
        path: &dir.path,
        default: &dir.default,
        recording_allowed: dir.recording_allowed,
    }
}

/// Unix ms of the first and last recorded frame.
pub fn history_range(dir: &HistoryDir) -> Option<(i64, i64)> {
    app_commands::history_range(&dir.read())
}

pub fn history_points(
    dir: &HistoryDir,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> history::HistorySeries {
    app_commands::history_points(&dir.read(), from, to, bucket, origin, keys)
}

pub fn history_events(
    dir: &HistoryDir,
    from: i64,
    to: i64,
) -> Result<history::HistoryEvents, String> {
    app_commands::history_events(&dir.read(), from, to)
}

pub fn history_channels(dir: &HistoryDir, from: i64, to: i64) -> Vec<history::HistoryChannel> {
    app_commands::history_channels(&dir.read(), from, to)
}

pub fn history_frame(dir: &HistoryDir, ts: i64) -> Option<history::HistoryFrame> {
    app_commands::history_frame(&dir.read(), ts)
}

pub fn history_table(
    dir: &HistoryDir,
    from: i64,
    to: i64,
    trend: String,
    points: usize,
) -> Result<history::HistoryTable, String> {
    app_commands::history_table(&dir.read(), from, to, trend, points)
}

pub fn history_usage(app: &Host) -> app_commands::HistoryUsageView {
    let dir = app.history_dir();
    app_commands::history_usage(app.settings(), &history_location(dir))
}

fn watch_error_message(error: app_commands::WatchCommandError) -> String {
    use argus_core::watch::WatchError;
    match error {
        app_commands::WatchCommandError::Unavailable => tr!("history.watch.error.unavailable"),
        app_commands::WatchCommandError::Watch(err) => match err {
            WatchError::Identity => tr!("history.watch.error.identity"),
            WatchError::Access => tr!("history.watch.error.access"),
            WatchError::Existing => tr!("history.watch.error.existing"),
            WatchError::Missing => tr!("history.watch.error.missing"),
            WatchError::Storage => tr!("history.watch.error.storage"),
            WatchError::Invalid => tr!("history.watch.error.invalid"),
            WatchError::UnsupportedPlatform => tr!("history.watch.error.unavailable"),
        },
    }
}

pub(super) fn history_error_message(error: app_commands::HistoryCommandError) -> String {
    match error {
        app_commands::HistoryCommandError::InvalidRequest => tr!("app.invalidRequest"),
        app_commands::HistoryCommandError::SamplerStalled => tr!("host.samplerStalled"),
        app_commands::HistoryCommandError::Save => tr!("history.error.save"),
        app_commands::HistoryCommandError::Directory => tr!("history.error.directory"),
        app_commands::HistoryCommandError::StandardRights => tr!("history.error.standardRights"),
        app_commands::HistoryCommandError::Move => tr!("history.error.move"),
        app_commands::HistoryCommandError::Open => tr!("history.error.open"),
        app_commands::HistoryCommandError::Clear => tr!("history.error.clear"),
        app_commands::HistoryCommandError::SettingsUnread => tr!("app.settingsUnread"),
    }
}

/// Explicit observation runs on the sampler, where its file and instance handle live.
pub fn watch_process(
    app: &Host,
    action: argus_core::watch::WatchAction,
) -> Result<Option<argus_core::watch::WatchView>, String> {
    // The settings the start could not read name the folder the records go
    // to: nothing is watched this run, and the sampler opens no recorder,
    // not even to say so.
    if app.settings().unread() {
        return match action {
            argus_core::watch::WatchAction::Status => Ok(None),
            _ => Err(tr!("app.settingsUnread")),
        };
    }
    let dir = app.history_dir();
    app_commands::watch_process(&app.app().sampler, &history_location(dir), action)
        .map_err(watch_error_message)
}

/// One observed run's readings over a window, reading directly from the active
/// `WatchRecorder` snapshot or read-only storage without waiting on the sampler.
#[allow(clippy::too_many_arguments)]
pub fn watch_points(
    dir: &HistoryDir,
    pid: u32,
    create_time: i64,
    from: i64,
    to: i64,
    bucket: i64,
    origin: i64,
    keys: Vec<String>,
) -> Result<history::HistorySeries, String> {
    app_commands::watch_points(
        &dir.read(),
        pid,
        create_time,
        from,
        to,
        bucket,
        origin,
        keys,
    )
    .map_err(watch_error_message)
}

/// Starts or stops recording; what is already recorded stays until it expires.
pub fn set_history_enabled(app: &Host, enabled: bool) -> Result<SettingsView, String> {
    let dir = app.history_dir();
    app_commands::set_history_enabled(
        app.settings(),
        &app.app().sampler,
        &history_location(dir),
        enabled,
    )?;
    Ok(settings_view(app))
}

pub fn set_history_options(
    app: &Host,
    options: HistoryOptionsPatch,
) -> Result<SettingsView, String> {
    let dir = app.history_dir();
    app_commands::set_history_options(
        app.settings(),
        &app.app().sampler,
        &history_location(dir),
        options,
    )
    .map_err(history_error_message)?;
    Ok(settings_view(app))
}

/// Attaches any leftovers to [`SettingsView::history_left_behind`]. See
/// [`app_commands::history_move`].
pub fn history_move(app: &Host, dir: String, move_records: bool) -> Result<SettingsView, String> {
    let location = app.history_dir();
    let left_behind = app_commands::history_move(
        app.settings(),
        &app.app().sampler,
        &history_location(location),
        dir,
        move_records,
    )
    .map_err(history_error_message)?;
    let mut view = settings_view(app);
    view.history_left_behind = left_behind;
    Ok(view)
}

pub fn history_reset_dir(app: &Host, move_records: bool) -> Result<SettingsView, String> {
    history_move(app, String::new(), move_records)
}

pub fn history_open_dir(app: &Host) -> Result<(), app_commands::HistoryCommandError> {
    if app.settings().unread() {
        return Err(app_commands::HistoryCommandError::SettingsUnread);
    }
    app_commands::history_open_dir(&HostShellPort(None), &app.history_dir().read())
}

/// Deletes all recorded history, and with it which programs were seen.
pub fn clear_history(app: &Host) -> Result<(), String> {
    let dir = app.history_dir();
    app_commands::clear_history(app.settings(), &app.app().sampler, &history_location(dir))
        .map_err(history_error_message)?;
    // The programs' signatures go with the records; clearing again retries.
    app.app()
        .signatures
        .forget()
        .map_err(|_| history_error_message(app_commands::HistoryCommandError::Clear))
}
