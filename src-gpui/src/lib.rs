mod activation;
mod admin;
mod app_command;
mod async_runtime;
mod automation;
mod autostart;
mod catalog;
mod commands;

mod diagnostics;
mod disk_reads;
mod errors;
mod explorer;
mod frontend;
mod graphics_startup;
mod help;
mod hotkey;
mod installer;
mod instance;
mod language_plugins;
mod leftovers;
mod logging;
mod memory_pressure;
mod memory_report;
pub use memory_report::allocator::CountingAllocator;
mod native_runtime;
mod packaging;
mod platform;
mod portable_cleanup;
mod regional;
mod restart;
mod sampler;
mod settings;
mod shell;
mod startup_timeline;
mod subclass;
#[cfg(target_os = "windows")]
mod system_fonts;
mod task_manager_start;
mod tasks;
mod tray_anchor;
mod ui_stall;
mod update_check;
mod update_signature;
mod update_state;
mod update_transport;
mod updater;
mod window_motion;
mod window_picker;
mod window_state;

include!(concat!(env!("OUT_DIR"), "/taskmgr-assets.rs"));

use argus_core::{Collector, MetaStore, SignatureStore, Snapshot, services::ServiceCatalog};
use argus_service::RuleRunner;
use native_runtime::{Channel, Host, HostEvent};
use sampler::{Control, Sampler};
use settings::SettingsStore;
use startup_timeline::Step;
use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

static NETWORK_OWNED: AtomicBool = AtomicBool::new(false);
static NETWORK_SESSION: OnceLock<String> = OnceLock::new();
/// The name of the network ETW session. Such names are the machine's, while
/// Argus runs once in each logon session: without the session in the name, two
/// elevated instances would each take the other's for one left behind by a
/// crash (`net_process`) and stop it.
fn network_session_name(product: &str, identifier: &str, logon_session: Option<u32>) -> String {
    match logon_session {
        Some(session) => format!("{product} Network ({identifier}; session {session})"),
        None => format!("{product} Network ({identifier})"),
    }
}
pub(crate) fn stop_network_session() {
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
    signatures: Arc<SignatureStore>,
    /// Whether signatures may be checked in the background: not in a test
    /// instance, which would read the desktop's programs beside every check.
    signature_checks: bool,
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
    let started = std::time::Instant::now();
    #[cfg(windows)]
    if let Some(code) = graphics_startup::presentation::run_mode() {
        std::process::exit(code);
    }
    // Development builds never install the per-account administrator grant.
    argus_service::admin::configure_support(!cfg!(debug_assertions));
    for mode in [
        updater::run_mode,
        update_check::run_mode,
        packaging::run_mode,
        installer::run_mode,
        explorer::run_mode,
        tasks::run_mode,
        portable_cleanup::run_mode,
        argus_app::reveal::run_mode,
    ] {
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
    restart::record_identity(&options);
    // An AI client's bridge: before the administrator start, which would
    // elevate it, and before the single instance, which it is not.
    if let Some(code) = automation::run_mode(&options.identifier) {
        std::process::exit(code);
    }
    let _ = NETWORK_SESSION.set(network_session_name(
        argus_app::config::product_name(),
        &options.identifier,
        platform::logon_session(),
    ));
    if let Some(code) = argus_service::admin::run_mode(&options.identifier) {
        std::process::exit(code);
    }
    let paths = native_runtime::Paths::new(options.identifier.clone());
    if std::env::args().any(|a| leftovers::is_close_arg(&a)) {
        leftovers::close_copies(&options.identifier);
        return Ok(());
    }
    if !options.test {
        // Elevate scheduling priority at the start of GUI launch so
        // admin/instance/settings steps do not starve under 100% CPU load.
        argus_core::privilege::raise_self_priority();
    }
    let launch_args = std::env::args().collect::<Vec<_>>();
    restart::wait_for_previous(&launch_args);
    if !restart::has_after_exit(&launch_args) && admin::route(&options.identifier, &launch_args) {
        return Ok(());
    }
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
    let entry = argus_service::taskmgr::ready::queue_start(&launch_args);
    let task_manager_start = entry.is_some();
    task_manager_start::start(entry);
    options.hidden |= task_manager_start;
    settings::apply_graphics_settings(&initial_settings);
    // A test instance answers its test controls alone: the pointer of whoever
    // uses the desktop neither hovers, clicks, scrolls nor activates it.
    gpui_kit::gpui::set_windows_system_pointer_ignored(options.test);
    logging::init(
        paths.app_log_dir()?.join("diagnostics"),
        std::env::args().any(|arg| arg == "--startup-trace"),
    )?;
    let _startup = startup_timeline::start(started, entry);
    let local_data = paths.app_local_data_dir()?;
    let language_plugin =
        language_plugins::begin(&local_data, initial_settings.language_plugin.as_deref());
    #[cfg(windows)]
    graphics_startup::presentation::register(&local_data);
    // Read before the log opened, the failure was not logged then.
    if let Some(failure) = settings.start_failure() {
        argus_core::diagnostics::warn("read settings", failure);
        log::warn!("settings: not read at start; this run uses the defaults and saves nothing");
    }
    let log_start = |hidden: bool| {
        log::info!(
            "Argus {} started; renderer=GPUI; hardware_acceleration={}; graphics_adapter={}; hidden={hidden}; entry={}; isolated_test={}",
            env!("ARGUS_VERSION"),
            initial_settings.hardware_acceleration,
            settings::graphics_adapter_log(&initial_settings.graphics_adapter),
            startup_timeline::label(entry),
            options.test
        );
    };
    let elevated = argus_core::privilege::is_elevated();
    diagnostics::log_environment(elevated);
    if let Err(session) = platform::require_interactive_desktop() {
        log_start(options.hidden);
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
    if !options.test && elevated {
        argus_core::privilege::enable_debug_privilege();
    }
    let meta = argus_core::diagnostics::startup_phase("host.metadata", MetaStore::new);
    // A fixture's programs are made up: there is nothing to check.
    let signatures = if options.fixture.is_some() {
        SignatureStore::inactive()
    } else {
        SignatureStore::new(Some(local_data.join("signatures.json")))
    };
    let signature_checks =
        !options.test || std::env::var_os("ARGUS_TEST_SIGNATURES").is_some_and(|v| v == "1");
    let rules = Arc::new(RuleRunner::spawn(elevated));
    let sampler = if options.fixture.is_some() {
        log::info!(target: "argus_startup", "phase=host.sampler; fixture=true; native_collection=false");
        Sampler::inactive()
    } else {
        Sampler::spawn(
            {
                let meta = meta.clone();
                let signatures = signatures.clone();
                let test = options.test;
                move || {
                    let mut collector =
                        argus_core::diagnostics::startup_phase("collector.construct", || {
                            if task_manager_start {
                                Collector::for_task_manager(meta)
                            } else {
                                Collector::new(meta)
                            }
                        });
                    collector.set_signatures(signatures);
                    startup_timeline::mark(Step::CollectorBuilt);
                    if !test {
                        collector.defer_process_network(
                            NETWORK_SESSION.get().expect("network identity initialized"),
                            elevated,
                            |owned| {
                                NETWORK_OWNED.store(owned, Ordering::Release);
                                if owned {
                                    startup_timeline::mark(Step::NetworkReady);
                                }
                            },
                        );
                    }
                    collector
                }
            },
            rules.clone(),
        )
    };
    let app_state = AppState {
        sampler,
        elevated,
        task_manager_start,
        meta,
        signatures,
        signature_checks,
        services: ServiceCatalog::default(),
        rules,
    };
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
        // Failures the window has heard of: the sampler records history
        // before it sends the sample on, so a new one shows here.
        let failures_heard = AtomicU64::new(argus_core::history::write_failures_begun());
        let failure_changes_heard = AtomicU64::new(argus_core::history::write_failures_changed());
        move |snapshot: Snapshot| {
            startup_timeline::mark(Step::FirstSnapshotSent);
            diagnostics::log_hardware_once(&snapshot);
            if !test || shell::test_tray_delay().is_some() {
                let mem = snapshot.system.mem_used as f64 / snapshot.system.mem_total.max(1) as f64
                    * 100.;
                shell::set_tray_reading(f64::from(snapshot.system.cpu), mem);
            }
            *host.latest().0.write().unwrap() = Some(Arc::new(snapshot));
            let begun = argus_core::history::write_failures_begun();
            let changed = argus_core::history::write_failures_changed();
            let began = failures_heard.swap(begun, Ordering::AcqRel) != begun;
            let moved = failure_changes_heard.swap(changed, Ordering::AcqRel) != changed;
            match argus_core::history::latest_write_failure() {
                Some(failure) if began => host.emit(HostEvent::HistoryNotSaved(failure)),
                _ if began || moved => host.emit(HostEvent::HistorySavingChanged),
                _ => {}
            }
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
            if let Some(failed) = task_manager_start::timeout() {
                if matches!(failed, task_manager_start::Timeout::Probe { .. }) {
                    log::error!("task manager probe timed out before acknowledgement");
                } else {
                    log::error!("task manager launch timed out before first frame");
                }
                startup_timeline::finish(true);
                if matches!(failed, task_manager_start::Timeout::Probe { keep: true }) {
                    return;
                }
                host.exit(1);
                // Hard-exit backstop in case DirectX/UI thread init is wedged
                // before the GPUI event loop can drain `host.exit(1)`.
                std::thread::sleep(std::time::Duration::from_secs(2));
                stop_network_session();
                log::logger().flush();
                std::process::exit(1);
            }
        });
    }
    if update_worker {
        updater::start(&host);
    }
    admin::follow_layout(&host, options.test);
    options.hidden |= updater::take_relaunch_hidden(&host);
    log_start(options.hidden);
    memory_report::start(started, {
        let host = host.clone();
        move || memory_report::HostStats {
            metadata: host.app().meta.cache_sizes(),
            services: host.app().services.config_memory(),
            taskbar: shell::taskbar_window_count(),
        }
    });
    if let Some(seconds) = options.stop_after {
        let host = host.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(seconds));
            host.exit(0);
        });
    }
    if initial_settings.hardware_acceleration && graphics_startup::begin(&local_data) {
        log::warn!("previous graphics startup interrupted; using software rendering this session");
        let mut recovery = initial_settings;
        recovery.hardware_acceleration = false;
        settings::apply_graphics_settings(&recovery);
    }
    ui_stall::install();
    let output = argus_core::diagnostics::startup_phase("graphics.event-loop", || {
        frontend::run(host.clone(), options, language_plugin)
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
    memory_report::finish();
    graphics_startup::finish();
    language_plugins::finish();
    automation::shutdown();
    flush_settings(host);
    host.app().sampler.shutdown();
    shell::shutdown(host);
    instance::shutdown(host);
}

#[cfg(test)]
mod tests {
    use super::network_session_name;

    /// Two users signed in at once may both run Argus as administrator; each
    /// start stops the ETW session it finds under its own name.
    #[test]
    fn each_logon_session_has_a_network_session_name_of_its_own() {
        let name = |session| network_session_name("Argus", "dev.argus.taskmanager", session);
        assert_ne!(name(Some(1)), name(Some(2)));
        assert_ne!(name(Some(1)), name(Some(11)));
        assert_ne!(name(Some(1)), name(None));
        assert_eq!(name(Some(2)), name(Some(2)), "a restart finds its leftover");
        assert_ne!(
            name(Some(1)),
            network_session_name("Argus", "dev.argus.taskmanager.test.x", Some(1))
        );
    }
}
