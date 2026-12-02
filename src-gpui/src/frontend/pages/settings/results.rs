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
        match command {
            "manage_privileged_service" => {
                self.overlay.busy.remove("privilege");
                self.note_service_action_end();
                self.overlay.errors.remove("privilegeStatus");
                let value = reply.cache_value().unwrap_or(Value::Null);
                self.data.insert("privilege".into(), value.clone());
                let action = self.overlay.privilege_action.take();
                if action == Some(argus_service::ManageServiceAction::Uninstall) {
                    // A registration another program still holds is on its
                    // way out: the card says what it waits for.
                    if text(&value, "state") == "notInstalled" {
                        self.notify_toast(
                            ToastKind::Success,
                            label("settings.privilege.uninstalled"),
                        );
                    }
                } else if service_connected(&value) {
                    self.notify_toast(ToastKind::Success, label("settings.privilege.ready"));
                }
                self.request(
                    AppCommand::TaskManagerStatus,
                    Some("taskmgr"),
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
                if let Some(value) = reply.cache_value() {
                    self.data.insert("taskmgr".into(), value);
                }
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
            }
            "administrator_status" => {
                self.overlay.busy.remove("administratorStatus");
                self.overlay.errors.remove("administratorStatus");
            }
            "set_administrator_mode" => {
                self.overlay.busy.remove("administrator");
                if let Some(value) = reply.cache_value() {
                    self.data.insert("administrator".into(), value);
                }
            }
            "clear_history" => {
                self.overlay.busy.remove("clearHistory");
                // What the programs seen were goes with the records.
                self.history_forget_kinds();
                let generation = self
                    .data
                    .get("watchGeneration")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    + 1;
                self.data
                    .insert("watchGeneration".into(), json!(generation));
                self.data.insert("processWatch".into(), Value::Null);
                self.data.remove("watchError");
                self.notify_toast_for(
                    ToastKind::Success,
                    label("settings.data.history.cleared"),
                    2500,
                );
                self.data.remove("historyUsage");
                self.request(
                    AppCommand::HistoryUsage,
                    Some("historyUsage"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            // What a day takes and what is kept follow the options.
            "set_history_options" => {
                self.request(
                    AppCommand::HistoryUsage,
                    Some("historyUsage"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "history_move" | "history_reset_dir" => {
                self.overlay.busy.remove("historyMove");
                self.data.remove("historyMoveTo");
                self.notify_toast(
                    ToastKind::Success,
                    label("settings.data.history.place.moved"),
                );
                self.request(
                    AppCommand::HistoryUsage,
                    Some("historyUsage"),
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
            _ => {}
        }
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
        match command {
            "manage_privileged_service" => {
                self.overlay.busy.remove("privilege");
                self.note_service_action_end();
                self.overlay.privilege_action = None;
                self.overlay
                    .errors
                    .insert("privilege".into(), message.to_owned());
                self.data.remove("privilege");
                self.request(
                    AppCommand::PrivilegedServiceStatus,
                    Some("privilege"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            // Read in the background every half minute, for the badge: a
            // failure belongs on the card, which stops waiting for an answer,
            // not in a notice each time.
            "privileged_service_status" => {
                self.data.insert("privilege".into(), Value::Null);
                self.overlay
                    .errors
                    .insert("privilegeStatus".into(), message.to_owned());
            }
            "open_native_task_manager" => {
                self.overlay.busy.remove("nativeTaskmgr");
                self.overlay.errors.insert(
                    "taskmgr".into(),
                    tr!("settings.taskManager.openNativeFailed", error = message),
                );
            }
            "manage_task_manager" => {
                self.overlay.busy.remove("taskmgr");
                self.overlay.taskmgr_action = None;
                self.overlay
                    .errors
                    .insert("taskmgr".into(), message.to_owned());
                self.data.remove("taskmgr");
                self.request(
                    AppCommand::TaskManagerStatus,
                    Some("taskmgr"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "set_kernel_sensors" => {
                self.overlay.busy.remove("sensors");
                self.overlay
                    .errors
                    .insert("sensors".into(), message.to_owned());
            }
            "administrator_status" => {
                self.overlay.busy.remove("administratorStatus");
                self.overlay
                    .errors
                    .insert("administratorStatus".into(), message.to_owned());
            }
            "set_administrator_mode" => {
                // The card reads the state again, showing it as busy meanwhile.
                self.overlay.busy.remove("administrator");
                self.overlay
                    .errors
                    .insert("administrator".into(), message.to_owned());
                self.overlay.busy.insert("administratorStatus".into());
                self.request(
                    AppCommand::AdministratorStatus,
                    Some("administrator"),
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
                    Some("historyUsage"),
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
                        .insert("install".into(), message.to_owned());
                }
            }
            "set_language" => {
                self.notify_toast(ToastKind::Error, wrapped("settings.language.error"))
            }
            "set_theme" => self.notify_toast(ToastKind::Error, wrapped("settings.theme.error")),
            "set_autostart" => self.notify_toast(
                ToastKind::Error,
                wrapped("settings.startup.autostart.error"),
            ),
            "set_close_to_tray" => self.notify_toast(
                ToastKind::Error,
                wrapped("settings.startup.closeToTray.error"),
            ),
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
                    Some("historyUsage"),
                    RequestMeta::default(),
                    window,
                    cx,
                );
            }
            "history_open_dir" => self.notify_toast(ToastKind::Error, message.to_owned()),
            "set_rules" => self.notify_toast(ToastKind::Error, wrapped("settings.rules.error")),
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
            _ => return false,
        }
        cx.notify();
        true
    }
}
