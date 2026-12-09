// The macOS port reuses the Windows host modules while parts of the shell
// (tray, hotkey, desk monitor, autostart) still have stubs that nothing calls.
// Unreferenced helpers are expected until those are wired.
#![cfg_attr(target_os = "macos", allow(dead_code))]
#[cfg(target_os = "windows")]
mod activation;
mod admin;
mod app_command;
mod async_runtime;
#[cfg(target_os = "windows")]
mod automation;
#[cfg(target_os = "macos")]
#[path = "automation_macos.rs"]
mod automation;
#[cfg(target_os = "windows")]
mod autostart;
#[cfg(target_os = "macos")]
#[path = "autostart_macos.rs"]
mod autostart;
mod catalog;
mod commands;

mod diagnostics;
mod disk_reads;
mod errors;
mod explorer;
mod frontend;
mod hotkey;
#[cfg(target_os = "windows")]
mod installer;
#[cfg(target_os = "windows")]
mod instance;
#[cfg(target_os = "macos")]
#[path = "instance_macos.rs"]
mod instance;
#[cfg(target_os = "windows")]
mod leftovers;
mod logging;
#[cfg(target_os = "macos")]
mod macos_native;
#[cfg(target_os = "windows")]
mod memory_pressure;
#[cfg(target_os = "macos")]
#[path = "memory_pressure_macos.rs"]
mod memory_pressure;
mod native_runtime;
#[cfg(target_os = "windows")]
mod packaging;
mod platform;
mod regional;
mod sampler;
mod settings;
#[cfg(target_os = "windows")]
mod shell;
#[cfg(target_os = "macos")]
#[path = "shell_macos.rs"]
mod shell;
#[cfg(target_os = "windows")]
mod subclass;
#[cfg(target_os = "windows")]
mod system_fonts;
#[cfg(target_os = "macos")]
#[path = "system_fonts_macos.rs"]
mod system_fonts;
mod tasks;
mod tray_anchor;
mod update_check;
mod update_signature;
mod update_state;
mod update_transport;
mod updater;
#[cfg(target_os = "windows")]
mod window_motion;
#[cfg(target_os = "macos")]
#[path = "window_motion_macos.rs"]
mod window_motion;
#[cfg(target_os = "windows")]
mod window_picker;
#[cfg(target_os = "windows")]
mod window_state;
#[cfg(target_os = "macos")]
#[path = "window_state_macos.rs"]
mod window_state;

include!(concat!(env!("OUT_DIR"), "/taskmgr-assets.rs"));

#[cfg(any(windows, target_os = "macos"))]
use argus_core::Collector;
use argus_core::{MetaStore, Snapshot, services::ServiceCatalog};
use argus_service::RuleRunner;
use native_runtime::{Channel, Host};
use sampler::{Control, Sampler};
use settings::SettingsStore;
#[cfg(windows)]
use std::sync::OnceLock;
use std::{
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};
static TASKMGR_COMPLETED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static NETWORK_OWNED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static NETWORK_SESSION: OnceLock<String> = OnceLock::new();
pub(crate) fn stop_network_session() {
    #[cfg(windows)]
    if NETWORK_OWNED.swap(false, Ordering::AcqRel)
        && let Some(session) = NETWORK_SESSION.get()
    {
        argus_core::net_process::stop_session(session);
    }
}
pub struct HistoryDir {
    path: RwLock<PathBuf>,
    default: PathBuf,
    recording_allowed: bool,
}
impl HistoryDir {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, PathBuf> {
        self.path.read().unwrap_or_else(|e| e.into_inner())
    }
}
pub struct AppState {
    sampler: Sampler,
    elevated: bool,
    task_manager_start: bool,
    meta: Arc<MetaStore>,
    services: ServiceCatalog,
    rules: Arc<RuleRunner>,
}
#[derive(Default)]
pub struct Latest(pub RwLock<Option<Arc<Snapshot>>>);
#[derive(Clone)]
pub struct Options {
    pub hidden: bool,
    pub identifier: String,
    pub fixture: Option<PathBuf>,
    pub page: String,
    pub stop_after: Option<u64>,
    pub test: bool,
    pub control_stdin: bool,
    pub width: f32,
    pub height: f32,
}
impl Options {
    fn parse() -> Self {
        let args: Vec<_> = std::env::args().collect();
        let value = |name: &str| {
            args.iter()
                .position(|s| s == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let fixture = value("--fixture").map(PathBuf::from);
        let identifier = value("--identifier").unwrap_or_else(default_identifier);
        let window = &argus_app::config::manifest()["window"];
        Self {
            hidden: args.iter().any(|s| s == "--hidden"),
            test: args.iter().any(|s| s == "--test") || fixture.is_some(),
            control_stdin: args.iter().any(|s| s == "--control-stdin"),
            identifier,
            fixture,
            page: value("--page").unwrap_or_default(),
            stop_after: value("--stop-after").and_then(|s| s.parse().ok()),
            width: value("--width")
                .and_then(|s| s.parse().ok())
                .unwrap_or(window["width"].as_f64().expect("configured window width") as f32),
            height: value("--height")
                .and_then(|s| s.parse().ok())
                .unwrap_or(window["height"].as_f64().expect("configured window height") as f32),
        }
    }
}

/// The identifier this program has without `--identifier`.
pub(crate) fn default_identifier() -> String {
    if cfg!(debug_assertions) {
        argus_app::config::development_identifier(env!("CARGO_MANIFEST_DIR"))
    } else {
        argus_app::config::identifier().into()
    }
}

pub fn run() -> anyhow::Result<()> {
    // Development builds never install the per-account administrator grant.
    argus_service::admin::configure_support(!cfg!(debug_assertions));
    for mode in [
        updater::run_mode,
        update_check::run_mode,
        explorer::run_mode,
        tasks::run_mode,
        argus_app::reveal::run_mode,
    ] {
        if let Some(code) = mode() {
            std::process::exit(code);
        }
    }
    #[cfg(windows)]
    for mode in [packaging::run_mode, installer::run_mode] {
        if let Some(code) = mode() {
            std::process::exit(code);
        }
    }
    if let Some(code) = argus_service::taskmgr::run_mode(ASSETS) {
        std::process::exit(code);
    }
    if let Some(code) = argus_service::run_mode() {
        std::process::exit(code);
    }
    let mut options = Options::parse();
    anyhow::ensure!(
        !options.test
            || (!options
                .identifier
                .eq_ignore_ascii_case(argus_app::config::identifier())
                && !options.identifier.eq_ignore_ascii_case(
                    &argus_app::config::development_identifier(env!("CARGO_MANIFEST_DIR"))
                )),
        "tests require an isolated identifier"
    );
    anyhow::ensure!(
        argus_app::config::valid_identifier(&options.identifier),
        "invalid application identifier"
    );
    anyhow::ensure!(
        options.width.is_finite()
            && options.height.is_finite()
            && options.width > 0.
            && options.height > 0.,
        "invalid window dimensions"
    );
    // An AI client's bridge: before the administrator start, which would
    // elevate it, and before the single instance, which it is not.
    if let Some(code) = automation::run_mode(&options.identifier) {
        std::process::exit(code);
    }
    #[cfg(windows)]
    let _ = NETWORK_SESSION.set(format!(
        "{} Network ({})",
        argus_app::config::product_name(),
        options.identifier
    ));
    if let Some(code) = argus_service::admin::run_mode(&options.identifier) {
        std::process::exit(code);
    }
    let paths = native_runtime::Paths::new(options.identifier.clone());
    #[cfg(windows)]
    if std::env::args().any(|a| leftovers::is_close_arg(&a)) {
        leftovers::close_copies(&options.identifier);
        return Ok(());
    }
    let launch_args = std::env::args().collect::<Vec<_>>();
    if admin::route(&options.identifier, &launch_args) {
        return Ok(());
    }
    #[cfg(windows)]
    let _owner = match instance::acquire(&options.identifier, &launch_args) {
        Ok(Some(owner)) => owner,
        Ok(None) => return Ok(()),
        Err(error) => {
            error.report();
            return Err(anyhow::anyhow!(
                "single-instance startup failed: HRESULT={:#x}",
                error.code().0
            ));
        }
    };
    // LaunchServices forwards a second launch of the bundled application
    // itself; the socket covers an executable started from a terminal, which
    // would otherwise become a second process with its own window.
    #[cfg(target_os = "macos")]
    let owner = match instance::acquire(&options.identifier, &launch_args) {
        Ok(Some(owner)) => Some(owner),
        Ok(None) => return Ok(()),
        Err(error) => {
            argus_core::diagnostics::warn("single-instance startup", &error);
            log::warn!("single-instance startup failed; starting anyway: {error}");
            None
        }
    };
    catalog::register();
    platform::register_view_providers();
    // A start that shows no window waits longer for a file another program
    // holds: mostly the start at sign-in, which no one waits for.
    let settings = SettingsStore::load_waiting(
        paths.app_config_dir()?.join("settings.json"),
        SettingsStore::read_patience(options.hidden),
    );
    let initial_settings = settings.get();
    catalog::set_locale(initial_settings.language.resolve());
    // Before the event loop creates the graphics device.
    settings::apply_graphics_settings(&initial_settings);
    // A test instance answers its test controls alone: the pointer of whoever
    // uses the desktop neither hovers, clicks, scrolls nor activates it.
    //
    // macOS applies the platform's own isolation instead: a test instance
    // started hidden is not in front and receives only synthetic events.
    #[cfg(windows)]
    gpui_kit::gpui::set_windows_system_pointer_ignored(options.test);
    #[cfg(not(windows))]
    let _ = options.test;
    logging::init(
        paths.app_log_dir()?.join("diagnostics"),
        std::env::args().any(|arg| arg == "--startup-trace"),
    )?;
    // Read before the log opened, the failure was not logged then.
    if let Some(failure) = settings.start_failure() {
        argus_core::diagnostics::warn("read settings", failure);
        log::warn!("settings: not read at start; this run uses the defaults and saves nothing");
    }
    log::info!(
        "Argus {} started; renderer=GPUI; hardware_acceleration={}; graphics_adapter={}; hidden={}; isolated_test={}",
        env!("ARGUS_VERSION"),
        initial_settings.hardware_acceleration,
        settings::graphics_adapter_log(&initial_settings.graphics_adapter),
        options.hidden,
        options.test
    );
    let elevated = argus_core::privilege::is_elevated();
    diagnostics::log_environment(elevated);
    if let Err(session) = platform::require_interactive_desktop() {
        log::error!(
            "cannot start desktop interface: window station is not interactive; session={}; station_flags={}",
            session.session_label(),
            session.station_flags_label(),
        );
        log::logger().flush();
        return Err(anyhow::anyhow!("{session}"));
    }
    if !options.test {
        diagnostics::log_privileged_state();
    }
    if !options.test {
        argus_core::privilege::raise_self_priority();
        if elevated {
            argus_core::privilege::enable_debug_privilege();
        }
    }
    // Executable metadata (versions, icons) has no macOS source yet: the
    // store stays empty rather than reporting invented values.
    #[cfg(windows)]
    let metrics = argus_core::diagnostics::startup_phase("host.metadata", MetaStore::new);
    #[cfg(not(windows))]
    let metrics = argus_core::diagnostics::startup_phase("host.metadata", MetaStore::inactive);
    let rules = Arc::new(RuleRunner::spawn(elevated));
    let sampler = if options.fixture.is_some() {
        log::info!(target: "argus_startup", "phase=host.sampler; fixture=true; native_collection=false");
        Sampler::inactive()
    } else {
        #[cfg(windows)]
        {
            Sampler::spawn(
                {
                    let meta = metrics.clone();
                    let test = options.test;
                    move || {
                        let mut collector =
                            argus_core::diagnostics::startup_phase("collector.construct", || {
                                Collector::new(meta)
                            });
                        if !test {
                            let owned = collector.enable_process_network(
                                NETWORK_SESSION.get().expect("network identity initialized"),
                            );
                            NETWORK_OWNED.store(owned, Ordering::Release);
                        }
                        collector
                    }
                },
                rules.clone(),
            )
        }
        #[cfg(target_os = "macos")]
        {
            Sampler::spawn(
                {
                    let meta = metrics.clone();
                    move || {
                        argus_core::diagnostics::startup_phase("collector.construct", || {
                            Collector::new(meta)
                        })
                    }
                },
                rules.clone(),
            )
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            // Native collection is not wired up for this platform yet.
            log::warn!("native collection is not available here; this run shows no live data");
            Sampler::inactive()
        }
    };
    let task_manager_start =
        argus_service::taskmgr::ready::queue(&std::env::args().collect::<Vec<_>>());
    options.hidden |= task_manager_start;
    let app_state = AppState {
        sampler,
        elevated,
        task_manager_start,
        meta: metrics,
        services: ServiceCatalog::default(),
        rules,
    };
    let local_data = paths.app_local_data_dir()?;
    let saved = settings.get();
    let default = local_data.join("history");
    let configured = saved.history_dir.as_deref().unwrap_or(&default);
    // Settings that could not be read say where history goes and whether it
    // is recorded: nothing is this run, and no folder is made for the
    // defaults standing in.
    let unread = settings.unread();
    let history = if unread {
        configured.to_owned()
    } else {
        match argus_core::history::prepare_directory(&default, saved.history_dir.as_deref()) {
            Ok(actual) => {
                if actual != configured
                    && let Err(e) = settings.update(|s| s.history_dir = Some(actual.clone()))
                {
                    argus_core::diagnostics::file_failure("history save directory", &actual, &e);
                }
                actual
            }
            Err(e) => {
                argus_core::diagnostics::file_failure("history prepare directory", configured, &e);
                configured.to_owned()
            }
        }
    };
    let record_history = !unread
        && (!options.test || std::env::var_os("ARGUS_TEST_HISTORY").is_some_and(|v| v == "1"));
    // Before the interface restores a disk's details page and reads for it.
    disk_reads::install(&local_data);
    let history_dir = HistoryDir {
        path: RwLock::new(history.clone()),
        default,
        recording_allowed: record_history,
    };
    let (updates, update_worker) = updater::init_updates(&options.identifier, unread);
    let host = Host::new(
        options.identifier.clone(),
        app_state,
        settings,
        hotkey::HotkeyState::default(),
        Latest::default(),
        history_dir,
        updates,
    );
    let state = host.app();
    #[cfg(target_os = "macos")]
    if let Some(owner) = &owner {
        owner.start(host.clone());
    }
    if record_history {
        state.sampler.send(Control::SetHistoryOptions(
            history.clone(),
            saved.history_options(),
        ));
        state
            .sampler
            .send(Control::SetHistoryDir(saved.history.then_some(history)));
    }
    if !options.test {
        state.rules.set_rules(saved.rules.clone());
        if platform::KERNEL_SENSORS_SUPPORTED {
            state
                .sampler
                .send(Control::SetKernelSensors(saved.kernel_sensors));
        }
    }
    state.sampler.send(saved.background_intervals());
    state.sampler.send(Control::Subscribe(Channel::new({
        let host = host.clone();
        let test = options.test;
        move |snapshot: Snapshot| {
            diagnostics::log_hardware_once(&snapshot);
            if !test || shell::test_tray_delay().is_some() {
                let mem = snapshot.system.mem_used as f64 / snapshot.system.mem_total.max(1) as f64
                    * 100.;
                shell::set_tray_reading(f64::from(snapshot.system.cpu), mem);
            }
            *host.latest().0.write().unwrap() = Some(Arc::new(snapshot));
            host.wake();
            Ok(())
        }
    })));
    if saved.ai_access {
        automation::apply(&host, true);
    }
    if task_manager_start && !options.test {
        let host = host.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(15));
            if !TASKMGR_COMPLETED.load(Ordering::Acquire) {
                log::error!("task manager launch timed out before first frame");
                host.exit(1);
            }
        });
    }
    if update_worker {
        updater::start(&host);
    }
    options.hidden |= updater::take_relaunch_hidden(&host);
    if let Some(seconds) = options.stop_after {
        let host = host.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            host.exit(0);
        });
    }
    let output = argus_core::diagnostics::startup_phase("graphics.event-loop", || {
        frontend::run(host.clone(), options)
    });
    shutdown_all(&host);
    stop_network_session();
    output
}

/// Writes the settings changed on the interface thread and not yet saved
/// (they are saved in the background), waiting for a save in progress.
/// Every exit comes here: the quit handlers, the end of `run`, `exit_now`.
pub(crate) fn flush_settings(host: &native_runtime::HostServices) {
    // A failure is logged where the file is written.
    let _ = host.settings().flush();
}

/// Leaves the process at once. `std::process::exit` skips the handlers of an
/// ordinary quit, so what they write and stop is written and stopped here.
pub(crate) fn exit_now(host: &Host) -> ! {
    window_state::flush();
    disk_reads::finish();
    shutdown_all(host);
    stop_network_session();
    frontend::flush_preferences();
    log::logger().flush();
    std::process::exit(0)
}

pub fn shutdown_all(host: &native_runtime::HostServices) {
    automation::shutdown();
    flush_settings(host);
    host.app().sampler.shutdown();
    shell::shutdown(host);
    #[cfg(windows)]
    instance::shutdown(host);
}
