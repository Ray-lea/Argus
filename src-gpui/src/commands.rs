//! Host command adapters: wires [`argus_app::commands`] to GPUI/Win32 ports
//! (`HostShellPort`, `ServicePrivilegeRouter`, `HostGraphicsPort`) and keeps
//! host-only operations (hotkeys, autostart, updater, admin/taskmgr bridges).

mod apps;
mod cleanup;
mod devices;
mod dispatch;
mod hardware_test;
mod history;
mod process;
mod services;
mod settings;
mod tasks;
mod updates;

use crate::native_runtime::Host;
use crate::settings::{Settings, TaskbarMonitor, Theme};

use argus_app::commands as app_commands;
use argus_app::ports::{
    PrivilegeRouter, PrivilegedOperation, PrivilegedReply, PrivilegedRoute, ShellPort,
};
use argus_core::actions::ActionError;
use argus_core::handles::HandleReport;
use argus_core::{os_message, tr};
use argus_service::{Operation, Reply, Routed};

pub use apps::{list_installed_apps, uninstall_app};
pub use cleanup::{apply_cleanup, scan_cleanup};
pub use devices::{
    device_details, install_driver, list_devices, list_driver_packages, list_volumes,
    open_add_hardware_wizard, open_device_manager, remove_device, rescan_devices, rollback_driver,
    search_driver_updates, set_device_state, set_wake_armed,
};
pub use dispatch::{OnMain, execute, execute_on_main};
pub use hardware_test::run_hardware_test;
pub use history::{
    clear_history, history_channels, history_events, history_frame, history_move, history_open_dir,
    history_points, history_range, history_reset_dir, history_table, history_usage,
    set_history_enabled, set_history_options, watch_points, watch_process,
};
pub use process::{
    app_info, control_process_window, create_dump, debug_process, desktop_shell, disk_details,
    kill_process, kill_process_tree, manage_task_manager, open_native_task_manager,
    open_user_accounts, process_details, registered_debugger, restart_explorer, reveal_in_explorer,
    run_task, set_cpu_sets, set_efficiency_mode, set_interval, set_io_priority,
    set_memory_priority, set_paused, set_priority, set_suspended, sign_out_user,
    task_manager_status,
};
pub(crate) use process::{check_signature, set_extra_counters, set_signature_checks};
pub use services::{
    close_connection, control_service, delete_service, delete_startup_item, find_lockers,
    list_connections, list_services, list_startup, open_services_console, set_service_start_type,
    set_service_start_type_registry, set_startup_enabled,
};
pub use settings::{
    administrator_status, ai_access_status, apply_administrator_mode, apply_imported_settings,
    complete_onboarding, export_config, finish_config_import, finish_hotkey, get_settings,
    manage_privileged_service, note_version_seen, privileged_service_status, read_config_import,
    resume_hotkey, rule_stats, save_change, set_administrator_mode, set_ai_access, set_autostart,
    set_background_intervals, set_close_to_tray, set_desktop_monitor, set_graphics_adapter,
    set_hardware_acceleration, set_hotkey, set_hotkey_enabled, set_kernel_sensors, set_language,
    set_rules, set_taskbar_monitor, set_theme, set_thresholds, set_tray, set_update_notify,
    set_whats_new, suspend_hotkey,
};
pub use tasks::{
    add_program as add_task_program, attach as attach_task, end as end_task, phase as task_phase,
    remove as remove_task, remove_program as remove_task_program, series as task_series,
    set_automation as set_task_automation, start as start_task, status as task_overview,
};
pub use updates::{
    check_update, install_update, open_channel, open_community, open_download_page, open_help,
    open_homepage, open_latest_release, open_project_page, open_release_page, open_repository,
    open_sensor_driver_page, set_update_settings, update_status,
};

use crate::shell;

pub(super) struct HostShellPort<'a>(pub(super) Option<&'a Host>);

impl ShellPort for HostShellPort<'_> {
    fn open_url(&self, url: &str) -> Result<(), String> {
        crate::shell::open_url(url)
    }

    fn open_folder(&self, dir: &std::path::Path) -> Result<(), String> {
        open_folder(dir)
    }

    fn reveal_in_explorer(&self, path: &str) -> Result<(), String> {
        if !std::path::Path::new(path).exists() {
            return Err(tr!("host.fileMissing"));
        }
        // In the file manager that opens folders, File Explorer or a replacement.
        argus_app::reveal::reveal(path).map_err(|e| os_message::io_error(&e))
    }

    fn open_services_console(&self) -> Result<(), String> {
        std::process::Command::new("mmc.exe")
            .arg("services.msc")
            .spawn()
            .map(|_| ())
            .map_err(|e| os_message::io_error(&e))
    }

    fn pick_path(&self, folder: bool, task: Option<bool>) -> Option<String> {
        let dialog = rfd::FileDialog::new().set_title(if folder {
            tr!("host.pickFolder")
        } else if task.unwrap_or(false) {
            tr!("host.pickTask")
        } else {
            tr!("host.pickFile")
        });
        use crate::platform::file_picker::{Pick, show};
        let pick = if folder { Pick::Folder } else { Pick::File };
        // Owned as the interface's other dialogs are, so that it stays
        // above the main window.
        let main = self
            .0
            .and_then(Host::hwnd)
            .map_or(0, |hwnd| hwnd.0 as isize);
        show(dialog, main, argus_core::privilege::is_elevated(), pick)
            .map(|p| p.to_string_lossy().into_owned())
    }

    fn apply_language(&self) {
        if let Some(app) = self.0 {
            shell::apply_language(app);
        }
    }

    fn apply_theme(&self, theme: Theme) {
        if let Some(app) = self.0 {
            shell::apply_theme(app, theme);
        }
    }

    fn apply_tray(&self, settings: &Settings) {
        shell::apply_tray(settings);
    }

    fn apply_taskbar_monitor(&self, monitor: &TaskbarMonitor) {
        if let Some(app) = self.0 {
            shell::apply_taskbar_monitor(app, monitor);
        }
    }

    fn show_main(&self) {
        if let Some(app) = self.0 {
            shell::show_main(app);
        }
    }

    fn quit(&self) {
        if let Some(app) = self.0 {
            app.exit(0);
        }
    }

    fn windows_system_pointer_ignored(&self) -> bool {
        gpui_kit::gpui::windows_system_pointer_ignored()
    }
}

pub(super) struct ServicePrivilegeRouter;

fn to_service_operation(op: &PrivilegedOperation) -> Operation {
    match op {
        PrivilegedOperation::Terminate { pid, create_time } => Operation::Terminate {
            pid: *pid,
            create_time: *create_time,
        },
        PrivilegedOperation::Priority {
            pid,
            create_time,
            priority,
        } => Operation::Priority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::Efficiency {
            pid,
            create_time,
            on,
        } => Operation::Efficiency {
            pid: *pid,
            create_time: *create_time,
            on: *on,
        },
        PrivilegedOperation::IoPriority {
            pid,
            create_time,
            priority,
        } => Operation::IoPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::MemoryPriority {
            pid,
            create_time,
            priority,
        } => Operation::MemoryPriority {
            pid: *pid,
            create_time: *create_time,
            priority: *priority,
        },
        PrivilegedOperation::CpuSets {
            pid,
            create_time,
            sets,
        } => Operation::CpuSets {
            pid: *pid,
            create_time: *create_time,
            sets: *sets,
        },
        PrivilegedOperation::Suspend {
            pid,
            create_time,
            suspend,
        } => Operation::Suspend {
            pid: *pid,
            create_time: *create_time,
            suspend: *suspend,
        },
        PrivilegedOperation::ControlService { name, action } => Operation::ControlService {
            name: name.clone(),
            action: *action,
        },
        PrivilegedOperation::ServiceStartType { name, start_type } => Operation::ServiceStartType {
            name: name.clone(),
            start_type: *start_type,
        },
        PrivilegedOperation::DeleteService { name } => {
            Operation::DeleteService { name: name.clone() }
        }
        PrivilegedOperation::ServiceStartTypeRegistry { name, start_type } => {
            Operation::ServiceStartTypeRegistry {
                name: name.clone(),
                start_type: *start_type,
            }
        }
        PrivilegedOperation::CloseConnection {
            local_address,
            local_port,
            remote_address,
            remote_port,
        } => Operation::CloseConnection {
            local_address: local_address.clone(),
            local_port: *local_port,
            remote_address: remote_address.clone(),
            remote_port: *remote_port,
        },
        PrivilegedOperation::SetDeviceState {
            instance_id,
            enable,
        } => Operation::SetDeviceState {
            instance_id: instance_id.clone(),
            enable: *enable,
        },
        PrivilegedOperation::RemoveDevice {
            instance_id,
            delete_driver,
        } => Operation::RemoveDevice {
            instance_id: instance_id.clone(),
            delete_driver: *delete_driver,
        },
        PrivilegedOperation::RescanDevices { synchronous } => Operation::RescanDevices {
            synchronous: *synchronous,
        },
        PrivilegedOperation::InstallDriver { inf_path } => Operation::InstallDriver {
            inf_path: inf_path.clone(),
        },
        PrivilegedOperation::RollbackDriver { instance_id } => Operation::RollbackDriver {
            instance_id: instance_id.clone(),
        },
        PrivilegedOperation::SetWakeArmed {
            instance_id,
            enable,
        } => Operation::SetWakeArmed {
            instance_id: instance_id.clone(),
            enable: *enable,
        },
    }
}

impl PrivilegeRouter for ServicePrivilegeRouter {
    fn is_own_service(&self, name: &str) -> bool {
        argus_service::is_own_service(name)
    }

    fn validate_operation(&self, op: &PrivilegedOperation) -> Result<(), ActionError> {
        to_service_operation(op).validate()
    }

    fn route(&self, op: &PrivilegedOperation) -> Result<PrivilegedRoute, String> {
        let routed = argus_service::route(to_service_operation(op))
            .map_err(|issue| crate::errors::format_service_issue(&issue))?;
        Ok(match routed {
            Routed::Absent => PrivilegedRoute::Absent,
            Routed::Outdated => PrivilegedRoute::Outdated,
            Routed::Replied(reply) => PrivilegedRoute::Replied(Box::new(match *reply {
                Reply::Done => PrivilegedReply::Done,
                Reply::Priority(p) => PrivilegedReply::Priority(p),
                Reply::DeviceOp(outcome) => PrivilegedReply::DeviceOp(outcome),
                Reply::Error(e) => PrivilegedReply::Error(e),
                _ => PrivilegedReply::Error(ActionError::UnexpectedReply),
            })),
        })
    }

    fn ensure_kernel_sensors_ready(
        &self,
        replace: bool,
    ) -> Result<(), argus_app::ports::KernelSensorError> {
        argus_service::driver::ensure_ready(replace).map_err(|error| {
            argus_app::ports::KernelSensorError {
                message: crate::errors::format_driver_error(&error),
                reboot_required: matches!(error, argus_service::driver::DriverError::Reboot { .. }),
                replaceable: error.replaceable(),
                help: crate::errors::driver_error_help(&error).map(crate::help::Help::name),
            }
        })
    }

    fn kernel_sensors_diagnostic_status(&self) -> String {
        argus_service::driver::diagnostic_status()
    }

    fn find_handle_lockers(&self, paths: Vec<String>) -> HandleReport {
        argus_service::find_handle_lockers(paths)
    }
}

fn open_folder(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| os_message::io_error(&e))?;
    let explorer = argus_app::explorer::system_explorer().map_err(|_| tr!("host.fileMissing"))?;
    let quote = argus_app::tasks::quote;
    let command = format!(
        "{} {}",
        quote(&explorer),
        quote(dir.to_str().ok_or_else(|| tr!("host.fileMissing"))?)
    );
    argus_app::tasks::launch(0, command, false)
        .map_err(|e| os_message::io_error(&std::io::Error::from_raw_os_error(e.code as i32)))
}

pub fn quit(app: &Host) {
    app_commands::quit(&HostShellPort(Some(app)));
}

/// Opens the folder with `argus.log`, for attaching to bug reports.
pub fn open_log_dir(app: &Host) -> Result<(), String> {
    let dir = app
        .path()
        .app_log_dir()
        .map_err(|_| tr!("host.noLogFolder"))?;
    app_commands::open_log_dir(&HostShellPort(None), &dir)
}

/// Native file or folder picker, kept above the main window
/// (`platform::file_picker`).
pub fn pick_path(app: &Host, folder: bool, task: Option<bool>) -> Option<String> {
    app_commands::pick_path(&HostShellPort(Some(app)), folder, task)
}

/// Native picker limited to INF driver packages.
pub fn pick_driver_inf(_app: &Host) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(tr!("host.pickFile"))
        .add_filter("INF", &["inf"])
        .pick_file()
        .map(|path| path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_command::{AppCommand, AppReply, HostActionError};
    use crate::native_runtime::Host;
    use crate::settings::SettingsView;
    use crate::{AppState, updater};
    use argus_core::history as core_history;
    use std::time::Duration;

    fn unwrap_series(reply: AppReply) -> core_history::HistorySeries {
        match reply {
            AppReply::Series(series) => series,
            _ => panic!("expected Series reply"),
        }
    }

    fn unwrap_settings(reply: AppReply) -> SettingsView {
        match reply {
            AppReply::Settings(settings) => settings,
            _ => panic!("expected Settings reply"),
        }
    }

    #[test]
    fn history_dispatch_serves_page_contracts() {
        use serde_json::json;
        let base = 1_800_000_000_000i64;
        let dir =
            std::env::temp_dir().join(format!("argus-history-dispatch-{}", std::process::id()));
        core_history::prepare_directory(&dir, None).unwrap();
        let host = Host::for_test("dev.argus.taskmanager.test.history-dispatch", &dir);
        let mut rec = core_history::HistoryRecorder::new(dir.clone());
        for n in 0..10 {
            rec.record(&argus_core::Snapshot {
                seq: n as u64,
                timestamp: base + n * 1000,
                system: argus_core::SystemStats {
                    cpu: 25.,
                    mem_used: 85,
                    mem_total: 100,
                    ..Default::default()
                },
                hardware: Default::default(),
                processes: Vec::new(),
                sessions: Vec::new(),
                leaks: Vec::new(),
                windows: Vec::new(),
                process_network: false,
                local_network: Default::default(),
            });
        }
        let live = unwrap_series(
            execute(
                &host,
                AppCommand::HistoryPoints {
                    from: base,
                    to: base + 9000,
                    bucket: 1000,
                    origin: base,
                    keys: vec!["cpu".into(), "absent".into()],
                },
            )
            .unwrap(),
        );
        assert_eq!(live.ts.len(), 10);
        assert_eq!(live.series["cpu"].mean[0], Some(25.));
        assert!(live.series["absent"].mean[0].is_none());
        drop(rec);
        assert_eq!(
            serde_json::to_value(
                execute(
                    &host,
                    AppCommand::HistoryEvents {
                        from: base,
                        to: base + 10_000,
                    }
                )
                .unwrap()
                .into_value()
            )
            .unwrap(),
            json!({"events":[], "truncated":false})
        );
        assert_eq!(
            execute(
                &host,
                AppCommand::HistoryEvents {
                    from: base,
                    to: base + 60_000,
                }
            )
            .unwrap()
            .into_value(),
            json!({"events":[{"kind":"mem","from":base,"to":base+60_000,"peak":85.0,"peakAt":base,"top":null}],"truncated":false})
        );
        for invalid in [
            json!({"from":base,"to":base}),
            json!({"from":2,"to":1}),
            json!({"from":0,"to":34_560_000_001i64}),
            json!({"from":i64::MIN,"to":i64::MAX}),
            json!({"from":"0","to":1}),
            json!({"to":1}),
        ] {
            let parsed = AppCommand::from_test_control("history_events", &invalid)
                .and_then(|(cmd, _)| execute(&host, cmd));
            assert!(parsed.is_err());
        }
        assert!(
            execute(
                &host,
                AppCommand::HistoryEvents {
                    from: 0,
                    to: 34_560_000_000i64,
                }
            )
            .is_ok()
        );
        assert_eq!(
            execute(&host, AppCommand::HistoryRange)
                .unwrap()
                .into_value(),
            json!([base, base + 5000])
        );
        let series = unwrap_series(
            execute(
                &host,
                AppCommand::HistoryPoints {
                    from: base,
                    to: base + 10_000,
                    bucket: 5000,
                    origin: base,
                    keys: vec!["cpu".into(), "cpuPeak".into()],
                },
            )
            .unwrap(),
        );
        assert_eq!(series.series["cpuPeak"].mean, vec![Some(25.0), Some(25.0)]);
        let frame = execute(&host, AppCommand::HistoryFrame { ts: base })
            .unwrap()
            .into_value();
        assert_eq!(frame["system"]["cpuKernel"], 0.);
        assert_eq!(frame["system"]["cpuPeak"], 25.);
        assert!(
            execute(
                &host,
                AppCommand::HistoryChannels {
                    from: base,
                    to: base + 10_000,
                }
            )
            .unwrap()
            .into_value()
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["key"] == "cpuVoltage" && v["service"] == true)
        );
        assert_eq!(
            execute(
                &host,
                AppCommand::HistoryTable {
                    from: base,
                    to: base + 10_000,
                    trend: "cpu".into(),
                    points: 4,
                }
            )
            .unwrap()
            .into_value()["recorded"],
            10_000
        );
        let usage = execute(&host, AppCommand::HistoryUsage)
            .unwrap()
            .into_value();
        assert_eq!(usage["days"], 1);
        assert_eq!(usage["breakdown"]["watch"], 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn history_settings_move_clear_and_reset_through_sampler_and_dispatch() {
        use serde_json::json;
        use std::sync::{Arc, mpsc};
        let root = std::env::temp_dir().join(format!(
            "argus-history-host-{:?}",
            unsafe { windows::Win32::System::Com::CoCreateGuid() }.unwrap()
        ));
        let default = root.join("default");
        let other = root.join("other");
        core_history::prepare_directory(&default, None).unwrap();
        let meta = argus_core::MetaStore::new();
        let rules = Arc::new(argus_service::RuleRunner::spawn(false));
        let sampler = crate::sampler::Sampler::spawn(
            {
                let meta = meta.clone();
                move || argus_core::Collector::new(meta)
            },
            rules.clone(),
        );
        let (tx, rx) = mpsc::channel();
        sampler.send(crate::sampler::Control::Subscribe(
            argus_app::channel::Channel::new(move |s: argus_core::Snapshot| {
                tx.send(
                    s.processes
                        .iter()
                        .find(|p| p.pid == std::process::id())
                        .map(|p| p.create_time),
                )?;
                Ok(())
            }),
        ));
        let host = Host::for_test_with(
            "dev.argus.taskmanager.test.history-options",
            &root.join("settings.json"),
            &default,
            true,
            AppState {
                meta,
                rules,
                sampler,
                elevated: false,
                task_manager_start: false,
                signatures: argus_core::SignatureStore::inactive(),
                signature_checks: false,
                services: Default::default(),
                tasks: std::sync::Arc::new(std::sync::Mutex::new(
                    argus_app::tasks_timeline::TaskTimeline::default(),
                )),
            },
        );
        let ask = |cmd: AppCommand| execute(&host, cmd).unwrap();
        ask(AppCommand::SetHistoryEnabled { enabled: true });
        let options: crate::settings::HistoryOptionsPatch = serde_json::from_value(
            json!({"keepDays":null,"keepBytes":null,"record":{"cpuExtra":false},"processes":40}),
        )
        .unwrap();
        let v = unwrap_settings(ask(AppCommand::SetHistoryOptions { options }));
        assert_eq!(v.settings.history_processes, 40);
        assert!(!v.settings.history_record.cpu_extra);
        assert!(v.settings.history_dir.is_none() && v.settings.history_keep_days.is_none());
        let bad_options: crate::settings::HistoryOptionsPatch =
            serde_json::from_value(json!({"processes":2})).unwrap();
        assert!(
            execute(
                &host,
                AppCommand::SetHistoryOptions {
                    options: bad_options
                }
            )
            .is_err()
        );
        let sample = || rx.recv_timeout(Duration::from_secs(25)).unwrap();
        sample();
        let created = sample().unwrap();
        ask(AppCommand::WatchProcess {
            action: argus_core::watch::WatchAction::Start {
                pid: std::process::id(),
                create_time: created,
                name: "test".into(),
            },
        });
        core_history::prepare_directory(&default, Some(&other)).unwrap();
        let existing = std::fs::read_dir(&default)
            .unwrap()
            .flatten()
            .find(|f| f.path().extension().is_some_and(|ext| ext == "hist"))
            .unwrap()
            .file_name();
        std::fs::write(other.join(&existing), b"existing").unwrap();
        assert!(
            execute(
                &host,
                AppCommand::HistoryMove {
                    dir: other.display().to_string(),
                    move_records: true,
                }
            )
            .is_err()
        );
        assert!(host.settings().get().history_dir.is_none());
        assert_eq!(
            ask(AppCommand::WatchProcess {
                action: argus_core::watch::WatchAction::Status,
            })
            .into_value()["liveRuns"],
            1
        );
        assert_eq!(std::fs::read(other.join(&existing)).unwrap(), b"existing");
        std::fs::remove_file(other.join(existing)).unwrap();
        // The move barrier flushes the just-observed frame and closes its writer.
        let v = ask(AppCommand::HistoryMove {
            dir: other.display().to_string(),
            move_records: true,
        })
        .into_value();
        assert_eq!(v["historyDir"], json!(other));
        assert_eq!(
            ask(AppCommand::WatchProcess {
                action: argus_core::watch::WatchAction::Status,
            })
            .into_value()["liveRuns"],
            1
        );
        assert!(other.join("program-watch.v2.bin").is_file());
        assert_eq!(std::fs::read_dir(&default).unwrap().count(), 1);
        let range = ask(AppCommand::HistoryRange).into_value();
        let frame = ask(AppCommand::HistoryFrame {
            ts: range[1].as_i64().unwrap(),
        })
        .into_value();
        assert!(frame["system"].get("cpuKernel").is_none());
        assert!(frame["system"]["cpu"].is_number());
        let usage = ask(AppCommand::HistoryUsage).into_value();
        assert_eq!(usage["limit"], json!({"days":null,"bytes":null}));
        assert!(usage["estimate"]["bytesPerDay"].as_u64().unwrap() > 0);
        assert!(
            execute(
                &host,
                AppCommand::HistoryMove {
                    dir: other.join("child").display().to_string(),
                    move_records: true,
                }
            )
            .is_err()
        );
        ask(AppCommand::SetHistoryEnabled { enabled: false });
        let v = unwrap_settings(ask(AppCommand::HistoryResetDir {
            move_records: false,
        }));
        assert!(v.settings.history_dir.is_none());
        assert!(ask(AppCommand::HistoryRange).into_value().is_null());
        ask(AppCommand::HistoryMove {
            dir: other.display().to_string(),
            move_records: false,
        });
        assert!(ask(AppCommand::HistoryRange).into_value().is_array());
        assert!(ask(AppCommand::ClearHistory).into_value().is_null());
        assert_eq!(ask(AppCommand::HistoryUsage).into_value()["bytes"], 0);
        let expired = other.join("2001-01-01.hist");
        std::fs::write(&expired, b"ARGH\x03").unwrap();
        let opt2: crate::settings::HistoryOptionsPatch =
            serde_json::from_value(json!({"keepDays":1})).unwrap();
        ask(AppCommand::SetHistoryOptions { options: opt2 });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while expired.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!expired.exists());
        let shared = root.join("shared");
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join("notes"), b"keep").unwrap();
        let view = ask(AppCommand::HistoryMove {
            dir: shared.display().to_string(),
            move_records: false,
        })
        .into_value();
        let actual = shared.join("Argus History");
        assert_eq!(view["historyDir"], json!(actual));
        assert_eq!(
            ask(AppCommand::HistoryUsage).into_value()["dir"],
            json!(actual)
        );
        assert_eq!(
            crate::settings::SettingsStore::load(root.join("settings.json"))
                .get()
                .history_dir,
            Some(actual)
        );
        host.app().sampler.shutdown();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A deletion that fails comes back with its cause, which the log keeps
    /// too, with the stage that failed but not the entry's name.
    #[test]
    fn a_failed_deletion_is_logged_with_its_cause() {
        argus_core::diagnostics::capture_helper_failures();
        let name = format!("Argus missing entry {}", std::process::id());
        let result = delete_startup_item(format!("hklmRun|{name}"));
        let log = argus_core::diagnostics::take_helper_failures();
        // Nothing of that name is there, so nothing is deleted either way:
        // without administrator rights the key does not open.
        if argus_core::privilege::is_elevated() {
            assert!(matches!(
                result,
                Err(HostActionError::Action(ActionError::NotFound))
            ));
        } else {
            assert!(matches!(
                result,
                Err(HostActionError::Action(ActionError::AccessDenied))
            ));
            assert!(
                log.iter()
                    .any(|line| line.contains("startup delete RegOpenKeyExW: ")
                        && line.contains("(0x80070005)")),
                "{log:#?}"
            );
        }
        assert!(
            log.iter()
                .any(|line| line.contains("delete startup item: source=local; ")),
            "{log:#?}"
        );
        assert!(log.iter().all(|line| !line.contains(&name)));
    }

    #[test]
    fn the_download_page_follows_the_interface_language() {
        use argus_core::i18n::Locale;
        // The website keeps Simplified Chinese at its root.
        assert_eq!(
            app_commands::website_page("https://argustask.com", Locale::ZhCn, "/download/"),
            "https://argustask.com/download/"
        );
        assert_eq!(
            app_commands::website_page("https://argustask.com/", Locale::ZhTw, "/download/"),
            "https://argustask.com/zh-TW/download/"
        );
        // The website has no Hebrew pages: Hebrew opens the English ones.
        assert_eq!(
            app_commands::website_page("https://argustask.com", Locale::HeIl, "/download/"),
            app_commands::website_page("https://argustask.com", Locale::EnUs, "/download/")
        );
        // Every language the website offers has its own address.
        let pages = Locale::ALL
            .iter()
            .filter(|locale| !matches!(locale, Locale::PtBr | Locale::HeIl | Locale::ArSa))
            .map(|locale| {
                app_commands::website_page("https://argustask.com", *locale, "/download/")
            })
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(pages.len(), Locale::ALL.len() - 3);
        assert_eq!(
            app_commands::website_page("https://argustask.com", Locale::KoKr, "/download/"),
            "https://argustask.com/ko/download/"
        );
    }

    #[test]
    fn the_link_cards_open_only_their_own_pages() {
        use argus_core::i18n::Locale;
        let page = |locale, name| {
            app_commands::project_page("https://argustask.com/", updater::REPO, locale, name)
        };
        assert_eq!(
            page(Locale::EnUs, "changelog").as_deref(),
            Some("https://argustask.com/en/changelog/")
        );
        assert_eq!(
            page(Locale::ZhCn, "download").as_deref(),
            Some("https://argustask.com/download/")
        );
        // The guide is offered in Chinese and English, as `help` routes it.
        assert_eq!(
            page(Locale::ZhCn, "guide").as_deref(),
            Some("https://argustask.com/docs/guide/")
        );
        assert_eq!(
            page(Locale::ZhTw, "guide").as_deref(),
            Some("https://argustask.com/docs/guide/")
        );
        assert_eq!(
            page(Locale::JaJp, "guide").as_deref(),
            Some("https://argustask.com/en/docs/guide/")
        );
        assert_eq!(
            page(Locale::EnUs, "aiAccess").as_deref(),
            Some("https://argustask.com/en/docs/guide/settings/ai-access/")
        );
        for name in ["issues", "discussions", "releases"] {
            let address = page(Locale::DeDe, name).expect("repository page");
            assert!(
                address.starts_with(&format!("{}/", updater::REPO)),
                "{address}"
            );
        }
        // Nothing else, so a request cannot name an address of its own.
        assert_eq!(page(Locale::ZhCn, "https://example.com"), None);
        assert_eq!(page(Locale::ZhCn, ""), None);
    }

    /// The saved settings cannot be read at start: what they decide is held
    /// back for the run, and the settings say why (`unread`). Nothing is
    /// watched, not even asked about of the sampler; the history folder
    /// standing in neither moves nor is cleared; the hotkey does not change;
    /// no update is looked for; and the file is left as it was. With
    /// settings that read, the same requests go through.
    #[cfg(windows)]
    #[test]
    fn settings_unread_at_start_hold_back_what_they_decide() {
        use crate::settings::SettingsStore;
        use argus_core::watch::WatchAction;
        use std::os::windows::fs::OpenOptionsExt;

        let root = std::env::temp_dir().join(format!(
            "argus-settings-unread-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let history = root.join("history");
        let moved = root.join("moved");
        core_history::prepare_directory(&history, None).unwrap();
        let file = root.join("settings.json");
        let configured = root.join("configured");
        core_history::prepare_directory(&history, Some(&configured)).unwrap();
        let day = "2026-01-01.hist";
        std::fs::write(history.join(day), b"default").unwrap();
        std::fs::write(configured.join(day), b"configured").unwrap();
        let before = serde_json::to_vec(&serde_json::json!({
            "theme": "light", "hotkeyEnabled": false, "historyDir": configured, "historyKeepDays": 365
        })).unwrap();
        std::fs::write(&file, &before).unwrap();
        let host = |store: SettingsStore| {
            let unread = store.unread();
            let active = store.get().history_dir.unwrap_or_else(|| history.clone());
            let (updates, update_worker) =
                updater::init_updates("dev.argus.taskmanager.test.settings-unread", unread);
            if unread {
                assert!(!update_worker);
            }
            Host::new(
                "dev.argus.taskmanager.test.settings-unread".into(),
                AppState {
                    sampler: crate::sampler::Sampler::inactive(),
                    elevated: false,
                    task_manager_start: false,
                    meta: argus_core::meta::MetaStore::inactive(),
                    signatures: argus_core::SignatureStore::inactive(),
                    signature_checks: false,
                    services: argus_core::services::ServiceCatalog::default(),
                    rules: std::sync::Arc::new(argus_service::RuleRunner::inactive()),
                    tasks: std::sync::Arc::new(std::sync::Mutex::new(
                        argus_app::tasks_timeline::TaskTimeline::default(),
                    )),
                },
                store,
                crate::hotkey::HotkeyState::default(),
                crate::Latest::default(),
                crate::HistoryDir {
                    path: std::sync::RwLock::new(active),
                    default: history.clone(),
                    recording_allowed: false,
                },
                updates,
            )
        };
        let watch = |host: &Host, action| execute(host, AppCommand::WatchProcess { action });
        let move_history = |host: &Host| {
            execute(
                host,
                AppCommand::HistoryMove {
                    dir: moved.display().to_string(),
                    move_records: true,
                },
            )
        };

        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        let unread = host(SettingsStore::load_waiting(file.clone(), Duration::ZERO));
        let view = unwrap_settings(execute(&unread, AppCommand::GetSettings).unwrap());
        assert!(view.unread);
        assert!(
            !view.history,
            "the settings page reports that history is recording"
        );
        assert!(
            !view.hotkey_enabled,
            "the settings page reports an active global hotkey"
        );
        assert!(
            !view.update_check,
            "the settings page reports automatic checks are enabled"
        );
        assert!(matches!(
            watch(&unread, WatchAction::Status),
            Ok(AppReply::WatchProcess(None))
        ));
        assert!(watch(&unread, WatchAction::Delete).is_err());
        assert!(move_history(&unread).is_err());
        assert!(execute(&unread, AppCommand::ClearHistory).is_err());
        assert!(!moved.exists());
        assert!(matches!(
            crate::shell::hotkey::set(&unread, "Ctrl+Alt+KeyK"),
            Err(crate::hotkey::HotkeyError::SaveFailed)
        ));
        crate::async_runtime::block_on(updater::check(&unread));
        let status = updater::status(&unread);
        assert!(matches!(status.state, updater::UpdatePhase::Disabled));
        assert!(status.checked_at.is_none());
        drop(held);
        // A confirmation or retention choice made from the defaults may
        // arrive after the file becomes readable.
        assert!(execute(&unread, AppCommand::ClearHistory).is_err());
        let options = serde_json::from_value(serde_json::json!({"keepDays": 90})).unwrap();
        assert!(execute(&unread, AppCommand::SetHistoryOptions { options }).is_err());
        assert!(
            watch(
                &unread,
                WatchAction::Start {
                    pid: 42,
                    create_time: argus_core::ProcessBirthMs::from_raw(1),
                    name: "example.exe".into()
                }
            )
            .is_err()
        );
        assert_eq!(std::fs::read(history.join(day)).unwrap(), b"default");
        assert_eq!(std::fs::read(configured.join(day)).unwrap(), b"configured");
        assert_eq!(std::fs::read(&file).unwrap(), before);

        let read = host(SettingsStore::load(file.clone()));
        let view = unwrap_settings(execute(&read, AppCommand::GetSettings).unwrap());
        assert!(!view.unread && view.history && !view.hotkey_enabled);
        assert_eq!(view.history_keep_days, Some(365));
        assert_eq!(view.history_dir.as_ref(), Some(&configured));
        // Asked of the sampler, which is not running here.
        assert!(watch(&read, WatchAction::Status).is_err());
        move_history(&read).unwrap();
        assert_eq!(*read.history_dir().read(), moved);
        assert_eq!(std::fs::read(moved.join(day)).unwrap(), b"configured");
        execute(&read, AppCommand::ClearHistory).unwrap();
        assert!(!moved.join(day).exists());
        assert_eq!(std::fs::read(history.join(day)).unwrap(), b"default");
        // A regular file as the parent keeps Explorer off the test desktop.
        use argus_app::commands::HistoryCommandError;
        for (host, expected) in [
            (&unread, HistoryCommandError::SettingsUnread),
            (&read, HistoryCommandError::Open),
        ] {
            *host.history_dir().path.write().unwrap() = file.join("history");
            assert_eq!(history_open_dir(host), Err(expected));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
