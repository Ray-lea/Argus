//! What the host's answers to settings commands change on the cards, and
//! where a settings command's failure is shown.
use super::*;
use crate::frontend::recorder;
use crate::frontend::widgets::{HotkeyMessage, HotkeyMode, ToastKind, service_connected};

impl Desktop {
    // ---- Command results --------------------------------------------------------

    pub(in crate::frontend) fn settings_completed(
        &mut self,
        command: &str,
        reply: &crate::app_command::AppReply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{AppCommand, AppReply, RequestMeta};
        if matches!(command, "set_history_enabled" | "set_history_options")
            && matches!(reply, AppReply::Settings(_))
        {
            crate::shell::sync_history_power();
        }
        match command {
            "manage_privileged_service" => {
                self.overlay.busy.remove("privilege");
                self.note_service_action_end();
                self.overlay.errors.remove("privilegeStatus");
                self.held.keep(&Answer::Privilege, reply);
                let status = match reply {
                    AppReply::PrivilegedServiceStatus(status) => Some(status),
                    _ => None,
                };
                let action = self.overlay.privilege_action.take();
                if action == Some(argus_service::ManageServiceAction::Uninstall) {
                    // A registration another program still holds is on its
                    // way out: the card says what it waits for.
                    if status.is_some_and(|status| {
                        status.state == argus_service::ServiceState::NotInstalled
                    }) {
                        self.notify_toast(
                            ToastKind::Success,
                            label("settings.privilege.uninstalled"),
                        );
                    }
                } else if status.is_some_and(service_connected) {
                    self.notify_toast(ToastKind::Success, label("settings.privilege.ready"));
                }
                self.request(
                    AppCommand::TaskManagerStatus,
                    Some(Answer::Taskmgr),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "open_native_task_manager" => {
                self.overlay.busy.remove("nativeTaskmgr");
            }
            "manage_task_manager" => {
                self.overlay.busy.remove("taskmgr");
                self.held.keep(&Answer::Taskmgr, reply);
                let action = self.overlay.taskmgr_action.take();
                self.notify_toast(
                    ToastKind::Success,
                    label(
                        if action == Some(argus_service::taskmgr::ManageTaskmgrAction::Restore) {
                            "settings.taskManager.restored"
                        } else {
                            "settings.taskManager.enabled"
                        },
                    ),
                );
            }
            "set_kernel_sensors" => {
                self.overlay.busy.remove("sensors");
                // Another program registered PawnIO outside the official
                // folders: the card says so, and only a confirmed request
                // lets the official setup take that registration over.
                if let AppReply::SensorDriverForeign(message) = reply {
                    self.overlay
                        .errors
                        .insert("sensors".into(), message.clone().into());
                    self.ask(
                        label("sensorSetup.replaceTitle"),
                        label("sensorSetup.replaceBody"),
                        label("sensorSetup.replaceConfirm"),
                        true,
                        |this, window, cx| this.replace_sensor_driver(window, cx),
                        window,
                        cx,
                    );
                }
            }
            // The pipe opened or closed: its state follows at once.
            "set_ai_access" => self.request(
                AppCommand::AiAccessStatus,
                Some(Answer::AiAccess),
                RequestMeta::default(),
                window,
                cx,
            ),
            "administrator_status" => {
                self.overlay.busy.remove("administratorStatus");
                self.overlay.errors.remove("administratorStatus");
            }
            "set_administrator_mode" => {
                self.overlay.busy.remove("administrator");
                self.held.keep(&Answer::Administrator, reply);
            }
            "clear_history" => {
                self.overlay.busy.remove("clearHistory");
                // What the programs seen were goes with the records.
                self.history_forget_kinds();
                self.perf.watch_generation = Some(self.perf.watch_generation.unwrap_or(0) + 1);
                self.held.process_watch = crate::frontend::held::Heard::Nothing;
                self.perf.watch_error = None;
                self.notify_toast_for(
                    ToastKind::Success,
                    label("settings.data.history.cleared"),
                    2500,
                );
                self.held.forget(&Answer::HistoryUsage);
                self.request(
                    AppCommand::HistoryUsage,
                    Some(Answer::HistoryUsage),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            // What a day takes and what is kept follow the options.
            "set_history_options" => {
                self.request(
                    AppCommand::HistoryUsage,
                    Some(Answer::HistoryUsage),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "history_move" | "history_reset_dir" => {
                self.overlay.busy.remove("historyMove");
                self.perf.history_move_to = None;
                // Copies the folder given up could not delete are left to
                // the user, who needs to hear where they are.
                let left = match reply {
                    AppReply::Settings(view) => view.history_left_behind.as_ref(),
                    _ => None,
                };
                match left {
                    Some(left) => self.notify_toast_for(
                        ToastKind::Info,
                        theme::counted(
                            "settings.data.history.place.leftBehind",
                            left.files as u64,
                            &[("dir", &left.dir)],
                        ),
                        15000,
                    ),
                    None => self.notify_toast(
                        ToastKind::Success,
                        label("settings.data.history.place.moved"),
                    ),
                }
                self.request(
                    AppCommand::HistoryUsage,
                    Some(Answer::HistoryUsage),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "set_hotkey" => {
                if self.overlay.hotkey.mode == HotkeyMode::Saving
                    && let AppReply::Settings(view) = reply
                {
                    let saved = view.settings.hotkey.clone();
                    self.succeed_hotkey(false, saved, window, cx);
                }
            }
            "set_hotkey_enabled" => {
                self.overlay.hotkey.switching = false;
                if std::mem::take(&mut self.overlay.hotkey_off) {
                    self.succeed_hotkey(true, String::new(), window, cx);
                }
            }
            "install_update" => {
                self.overlay.busy.remove("install");
            }
            "set_update_settings" => {
                if let AppReply::Settings(view) = reply {
                    let proxy = view.settings.update_proxy.as_str();
                    if crate::updater::PROXY_PRESETS.contains(&proxy) {
                        self.overlay.proxy_draft = None;
                        self.overlay.inputs.remove("proxyDraft");
                    }
                }
            }
            "export_config" => {
                self.overlay.busy.remove("configTransfer");
                self.notify_toast(ToastKind::Success, label("settings.transfer.exported"));
            }
            "read_config_import" => {
                self.overlay.busy.remove("configTransfer");
                if let AppReply::ImportedConfig(imported) = reply {
                    self.confirm_import_config((**imported).clone(), window, cx);
                }
            }
            "apply_imported_settings" => {
                let (AppReply::SettingsBackup(previous_settings), Some(prefs)) =
                    (reply, self.overlay.pending_import_prefs.take())
                else {
                    self.overlay.busy.remove("configTransfer");
                    self.overlay.import_prefs_backup = None;
                    return;
                };
                // What the history page learned of the programs run here stays.
                let prefs =
                    argus_app::settings::transfer::merge_preferences(&prefs, self.prefs.values());
                let prefs_write = self.prefs.replace(prefs);
                self.request(
                    AppCommand::FinishConfigImport {
                        previous_settings: previous_settings.clone(),
                        prefs_write,
                    },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "finish_config_import" => {
                self.overlay.busy.remove("configTransfer");
                self.overlay.import_prefs_backup = None;
            }
            _ => {}
        }
    }

    /// A change that took effect at once (theme, language) was not saved:
    /// told as the failure of the command that made it, as when the save ran
    /// before the command answered.
    pub(in crate::frontend) fn settings_not_saved(
        &mut self,
        command: &str,
        error: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let failure = crate::app_command::HostActionError::Message(error.clone());
        if !self.settings_failed(command, &failure, &error, window, cx) {
            self.notify_toast(ToastKind::Error, error);
        }
        window.refresh();
        cx.notify();
    }

    /// Shows a settings command's failure on its card; false when it is not one.
    pub(in crate::frontend) fn settings_failed(
        &mut self,
        command: &str,
        error: &crate::app_command::HostActionError,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::app_command::{AppCommand, HostActionError, RequestMeta};
        let wrapped = |key: &str| argus_core::i18n::format(key, &[("error", &message)]);
        // As the card shows it, with the guide's section on resolving it.
        let failure = || CardError::new(message.to_owned(), error.help());
        match command {
            "manage_privileged_service" => {
                self.overlay.busy.remove("privilege");
                self.note_service_action_end();
                self.overlay.privilege_action = None;
                self.overlay.errors.insert("privilege".into(), failure());
                self.held.forget(&Answer::Privilege);
                self.request(
                    AppCommand::PrivilegedServiceStatus,
                    Some(Answer::Privilege),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            // Read in the background every half minute, for the badge: a
            // failure belongs on the card, which stops waiting for an answer,
            // not in a notice each time.
            "privileged_service_status" => {
                self.held.privilege = crate::frontend::held::Heard::Nothing;
                self.overlay
                    .errors
                    .insert("privilegeStatus".into(), failure());
            }
            // As the service's: the card and the portable cleanup stop
            // waiting, and show the state as unknown.
            "task_manager_status" => {
                self.held.taskmgr = crate::frontend::held::Heard::Nothing;
                self.notify_toast(ToastKind::Error, message.to_owned());
            }
            "open_native_task_manager" => {
                self.overlay.busy.remove("nativeTaskmgr");
                self.overlay.errors.insert(
                    "taskmgr".into(),
                    tr!("settings.taskManager.openNativeFailed", error = message).into(),
                );
            }
            "manage_task_manager" => {
                self.overlay.busy.remove("taskmgr");
                self.overlay.taskmgr_action = None;
                self.overlay.errors.insert("taskmgr".into(), failure());
                self.held.forget(&Answer::Taskmgr);
                self.request(
                    AppCommand::TaskManagerStatus,
                    Some(Answer::Taskmgr),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "set_kernel_sensors" => {
                self.overlay.busy.remove("sensors");
                self.overlay.errors.insert("sensors".into(), failure());
            }
            "administrator_status" => {
                self.overlay.busy.remove("administratorStatus");
                self.overlay
                    .errors
                    .insert("administratorStatus".into(), failure());
            }
            "set_administrator_mode" => {
                // The card reads the state again, showing it as busy meanwhile.
                self.overlay.busy.remove("administrator");
                self.overlay
                    .errors
                    .insert("administrator".into(), failure());
                self.overlay.busy.insert("administratorStatus".into());
                self.request(
                    AppCommand::AdministratorStatus,
                    Some(Answer::Administrator),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "complete_onboarding" | "apply_administrator_mode" => {
                self.overlay.busy.remove("onboarding");
                self.notify_toast(ToastKind::Error, wrapped("onboarding.saveFailed"));
            }
            "clear_history" => {
                self.overlay.busy.remove("clearHistory");
                self.notify_toast(
                    ToastKind::Error,
                    wrapped("settings.data.history.clearError"),
                );
                self.request(
                    AppCommand::HistoryUsage,
                    Some(Answer::HistoryUsage),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "set_hotkey" | "set_hotkey_enabled" => {
                self.overlay.hotkey.switching = false;
                let off = std::mem::take(&mut self.overlay.hotkey_off);
                let kind = error.kind().to_owned();
                self.overlay.hotkey.message = Some(HotkeyMessage::Error(error.to_value()));
                if command == "set_hotkey"
                    && self.overlay.hotkey.mode == HotkeyMode::Saving
                    && matches!(kind.as_str(), "taken" | "failed" | "invalid")
                {
                    // Try another combination, with the modifiers still down kept.
                    let held = &self.overlay.hotkey.recording;
                    let from = recorder::Recording {
                        mods: held.mods,
                        chord: held
                            .chord
                            .iter()
                            .filter(|k| matches!(k, recorder::ChordKey::Modifier(_)))
                            .cloned()
                            .collect(),
                        ..Default::default()
                    };
                    self.listen_hotkey(Some(from), window, cx);
                } else if self.overlay.hotkey.mode != HotkeyMode::Idle || off {
                    self.finish_hotkey(true, true, window, cx);
                }
            }
            "install_update" => {
                self.overlay.busy.remove("install");
                if matches!(error, HostActionError::Install(err) if err.cancelled) {
                    self.notify_toast_for(ToastKind::Info, message.to_owned(), 4000);
                } else {
                    self.overlay
                        .errors
                        .insert("install".into(), message.to_owned().into());
                }
            }
            // Both take effect before they are saved (`OnMain::Saving`): a
            // failure here is the save alone, the switch stands.
            "set_language" | "set_language_plugin" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.language.notSaved"))
            }
            "set_theme" => self.notify_toast(ToastKind::Error, wrapped("settings.theme.notSaved")),
            "set_autostart" => self.notify_toast(
                ToastKind::Error,
                wrapped("settings.startup.autostart.error"),
            ),
            "set_close_to_tray" => self.notify_toast(
                ToastKind::Error,
                wrapped("settings.startup.closeToTray.error"),
            ),
            "set_ai_access" => self.notify_toast(ToastKind::Error, wrapped("settings.ai.error")),
            "set_background_intervals" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.data.background.error"))
            }
            "set_history_enabled" | "set_history_options" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.data.history.error"))
            }
            // The host's message says what to check.
            "history_move" | "history_reset_dir" => {
                self.overlay.busy.remove("historyMove");
                self.notify_toast(ToastKind::Error, message.to_owned());
                self.request(
                    AppCommand::HistoryUsage,
                    Some(Answer::HistoryUsage),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "history_open_dir" => self.notify_toast(ToastKind::Error, message.to_owned()),
            "set_rules" => {
                self.rules_refused(wrapped("settings.rules.error"), cx);
                self.notify_toast(ToastKind::Error, wrapped("settings.rules.error"));
            }
            "set_update_settings" | "set_whats_new" | "set_update_notify" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.update.error"))
            }
            "set_hardware_acceleration" => self.notify_toast(
                ToastKind::Error,
                wrapped("settings.motion.acceleration.error"),
            ),
            "set_graphics_adapter" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.motion.gpu.error"))
            }
            "export_config" | "read_config_import" | "apply_imported_settings" => {
                self.overlay.busy.remove("configTransfer");
                self.overlay.pending_import_prefs = None;
                self.overlay.import_prefs_backup = None;
                self.notify_toast(ToastKind::Error, message.to_owned());
            }
            "finish_config_import" => {
                self.overlay.busy.remove("configTransfer");
                self.overlay.pending_import_prefs = None;
                if let Some(backup) = self.overlay.import_prefs_backup.take()
                    && matches!(
                        error,
                        HostActionError::Transfer {
                            op: argus_app::settings::transfer::TransferOp::ImportApply,
                            ..
                        }
                    )
                {
                    self.prefs.restore_in_memory(backup);
                }
                self.notify_toast(ToastKind::Error, message.to_owned());
            }
            _ => return false,
        }
        cx.notify();
        true
    }
}
