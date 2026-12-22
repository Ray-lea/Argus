//! Command completion/failure routing and shared task/service/process metadata helpers.
use super::super::*;
use super::ModalKind;
use widgets::ToastKind;

/// Whether a service's command runs a program in the Windows folder, which
/// a service of Windows's own does.
pub(in crate::frontend::dialogs) fn runs_from_windows(command: &str) -> bool {
    let command = command.trim();
    let binary = command
        .strip_prefix('"')
        .and_then(|rest| rest.split('"').next())
        .or_else(|| command.split_whitespace().next())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let root = std::env::var("SystemRoot")
        .unwrap_or_else(|_| r"C:\Windows".into())
        .to_ascii_lowercase();
    binary.starts_with(&format!("{}\\", root.trim_end_matches('\\')))
        || binary.starts_with(r"\systemroot\")
        || binary.starts_with(r"system32\")
}

/// The name a deletion's notices give what it deleted: a service by its
/// display name where it has one, a startup entry by the name it shows.
pub(in crate::frontend) fn deleted_name(
    command: &str,
    meta: &crate::app_command::RequestMeta,
) -> String {
    if command == "delete_service"
        && let Some(title) = meta.title.as_deref().filter(|t| !t.is_empty())
    {
        title.to_owned()
    } else {
        meta.target_name.clone().unwrap_or_default()
    }
}

pub(in crate::frontend::dialogs) const PRIORITIES: [&str; 6] = [
    "idle",
    "belowNormal",
    "normal",
    "aboveNormal",
    "high",
    "realtime",
];

/// Executables that host other programs; a rule on one reaches them all.
pub(in crate::frontend::dialogs) const SHARED_HOSTS: [&str; 21] = [
    "msedgewebview2.exe",
    "svchost.exe",
    "dllhost.exe",
    "rundll32.exe",
    "conhost.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "taskhostw.exe",
    "taskhost.exe",
    "wudfhost.exe",
    "node.exe",
    "python.exe",
    "pythonw.exe",
    "java.exe",
    "javaw.exe",
    "dotnet.exe",
    "wscript.exe",
    "cscript.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
];

pub(in crate::frontend::dialogs) fn valid_task(command: &str) -> bool {
    !command.trim().is_empty() && command.len() <= 8192 && !command.contains(['\0', '\r', '\n'])
}

pub(in crate::frontend::dialogs) fn hex_code(code: &Value) -> Option<String> {
    code.as_i64().filter(|code| *code != 0).map(|code| {
        let code = code as u32;
        let hresult = if code <= u32::from(u16::MAX) {
            argus_core::os_message::win32_to_hresult(code)
        } else {
            code
        };
        tr!("tasks.code", code = format!("0x{hresult:08X}"))
    })
}

/// The executable name as the processes report it, else as given.
pub(in crate::frontend::dialogs) fn name_of(same: &[&argus_core::ProcessRow]) -> Option<String> {
    same.first().map(|p| p.name.to_string())
}

impl Desktop {
    pub(in crate::frontend) fn command_completed(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        meta: &crate::app_command::RequestMeta,
        reply: &crate::app_command::AppReply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{AppReply, PendingCommand};
        match pending {
            PendingCommand::Unit("delete_service") => {
                let name = deleted_name("delete_service", meta);
                let pending_delete = matches!(reply, AppReply::ServiceDeletion(del) if del.pending);
                self.notify_toast(
                    ToastKind::Success,
                    if pending_delete {
                        tr!("services.delete.pending", name = name)
                    } else {
                        tr!("services.delete.done", name = name)
                    },
                );
                self.poll_page(window, cx);
            }
            PendingCommand::Unit("delete_startup_item") => {
                let name = deleted_name("delete_startup_item", meta);
                self.notify_toast(ToastKind::Success, tr!("startup.delete.done", name = name));
                self.poll_page(window, cx);
            }
            PendingCommand::Unit("complete_onboarding") => self.onboarding_saved(window, cx),
            PendingCommand::Unit("portable_cleanup") => {
                if let AppReply::PortableCleanup(report) = reply {
                    self.portable_cleanup_finished(report.clone(), window, cx);
                }
            }
            PendingCommand::Unit("batch") => {
                if let AppReply::Batch(batch) = reply {
                    self.batch_done(batch);
                }
            }
            PendingCommand::Unit("pick_path") => {
                self.overlay.busy.remove("pick");
                let AppReply::OptionalText(Some(path)) = reply else {
                    return;
                };
                let path = path.as_str();
                match self.overlay.modal.as_ref().map(|m| m.kind) {
                    Some(ModalKind::Task) => {
                        if let Some(input) = self.overlay.forms.get("value") {
                            let quoted = format!("\"{path}\"");
                            input.update(cx, |state, cx| {
                                state.set_value(quoted, window, cx);
                                state.focus(window, cx);
                            });
                        }
                        if let Some(modal) = &mut self.overlay.modal {
                            modal.args["failure"] = Value::Null;
                        }
                    }
                    Some(ModalKind::FileLock) => {
                        self.search_lockers(vec![path.to_owned()], window, cx)
                    }
                    _ => {}
                }
            }
            PendingCommand::Unit("pick_driver_inf") => {
                if let AppReply::OptionalText(Some(path)) = reply {
                    self.driver_inf_picked(path.clone());
                    cx.notify();
                }
            }
            PendingCommand::Unit("run_task") => {
                self.overlay.busy.remove("task");
                self.close_overlay(window, cx);
                self.notify_toast(ToastKind::Success, label("tasks.started"));
            }
            PendingCommand::Unit("sign_out_user") => self.signed_out(None),
            PendingCommand::CreateDump { pid, create_time } => {
                if let AppReply::Text(path) = reply {
                    self.dump_finished(
                        *pid,
                        *create_time,
                        meta.target_name.as_deref().unwrap_or(""),
                        Ok(path),
                    );
                }
            }
            PendingCommand::Pid {
                command: "debug_process",
                ..
            } => self.notify_toast_for(
                ToastKind::Success,
                tr!(
                    "actions.debug.started",
                    name = meta.target_name.as_deref().unwrap_or(""),
                    debugger = meta.debugger.as_deref().unwrap_or("")
                ),
                2500,
            ),
            PendingCommand::Unit("restart_explorer") => {
                let from_lockers = self.overlay.explorer_locker;
                self.explorer_finished(None);
                if from_lockers {
                    self.recheck_lockers(window, cx);
                }
            }
            PendingCommand::Unit("set_tray") if meta.tray_hidden => {
                self.notify_toast_for(ToastKind::Info, label("components.tray.hide.toast"), 4500)
            }
            // Closing the window asked to keep Argus running: it closes now
            // as it would have with the setting on.
            PendingCommand::Unit("set_close_to_tray") if meta.keep_running => {
                if let Some(main) = self.host.get_window("main") {
                    crate::shell::hide_main(&main);
                }
            }
            PendingCommand::Unit("set_theme") => {
                let saved = self.host.settings().get();
                theme::set_eye(saved.theme == crate::settings::Theme::Eye);
                self.set_theme(crate::platform::is_dark(saved.theme), window, cx);
            }
            PendingCommand::Unit("privileged_service_status") => {
                if let AppReply::PrivilegedServiceStatus(status) = reply {
                    self.overlay.errors.remove("privilegeStatus");
                    self.notice_service_damage(status);
                }
            }
            PendingCommand::Pid {
                command: "kill_process",
                ..
            } => {
                if let Some(name) = self.overlay.locker_end_name.take() {
                    self.notify_toast_for(
                        ToastKind::Success,
                        tr!("actions.end.done", name = name),
                        2500,
                    );
                    self.recheck_lockers(window, cx);
                }
            }
            PendingCommand::Unit(
                "control_service" | "set_startup_enabled" | "close_connection",
            )
            | PendingCommand::ServiceStartType { .. } => self.poll_page(window, cx),
            PendingCommand::Unit("set_service_start_type_registry") => {
                self.notify_toast(ToastKind::Success, label("services.packaged.done"));
                self.poll_page(window, cx);
            }
            _ => self.settings_completed(pending.command_name(), reply, window, cx),
        }
    }

    /// A failed command: shown where it belongs (a card, the open dialog), or
    /// as a notice.
    pub(in crate::frontend) fn command_failed(
        &mut self,
        pending: &crate::app_command::PendingCommand,
        meta: &crate::app_command::RequestMeta,
        error: &crate::app_command::HostActionError,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app_command::{HostActionError, PendingCommand};
        match pending {
            PendingCommand::Unit(
                "set_device_state" | "remove_device" | "rescan_devices" | "install_driver"
                | "rollback_driver" | "set_wake_armed",
            ) => {
                self.device_action_failed(error, &message);
                self.notify_toast(ToastKind::Error, message);
            }
            PendingCommand::Unit(
                "pick_driver_inf" | "open_device_manager" | "open_add_hardware_wizard",
            ) => {
                self.notify_toast(ToastKind::Error, message);
            }
            PendingCommand::Unit("run_task") => {
                self.overlay.busy.remove("task");
                let err_kind = error.kind();
                let target_field = match err_kind {
                    "logonFailed" => "taskPassword",
                    "emptyUser" => "taskUser",
                    _ => "value",
                };
                if let Some(input) = self
                    .overlay
                    .forms
                    .get(target_field)
                    .or_else(|| self.overlay.forms.get("value"))
                {
                    input.update(cx, |state, cx| state.focus(window, cx));
                }
                self.show_task_failure(if matches!(error, HostActionError::Message(_)) {
                    json!({"kind": "os"})
                } else {
                    error.to_value()
                });
            }
            PendingCommand::Unit("pick_path") => {
                self.overlay.busy.remove("pick");
                self.notify_toast(ToastKind::Error, message);
            }
            PendingCommand::Unit("find_lockers") => {
                let text_error = if error.kind() == "notFound" {
                    label("fileLock.error.notFound")
                } else if error.cause().is_some() {
                    message
                } else {
                    tr!("fileLock.error.failed", error = message)
                };
                if let Some(modal) = &mut self.overlay.modal
                    && modal.kind == ModalKind::FileLock
                {
                    modal.error = Some(text_error);
                }
            }
            PendingCommand::Unit("restart_explorer") => self.explorer_finished(Some(error)),
            PendingCommand::CreateDump { pid, create_time } => self.dump_finished(
                *pid,
                *create_time,
                meta.target_name.as_deref().unwrap_or(""),
                Err(error),
            ),
            PendingCommand::Pid {
                command: "debug_process",
                pid,
            } => {
                let message = self.single_error(
                    "debug",
                    "debug_process",
                    Some(*pid),
                    meta.target_name.as_deref().unwrap_or(""),
                    error,
                );
                self.notify_toast_for(ToastKind::Error, message, 8000);
            }
            PendingCommand::Unit("sign_out_user") => self.signed_out(Some((error, &message))),
            PendingCommand::Unit("portable_cleanup") => self.portable_cleanup_failed(message),
            // The host's message is Windows's words alone: say what failed.
            PendingCommand::Unit("reveal_in_explorer") => {
                self.notify_toast(
                    ToastKind::Error,
                    tr!("common.openFileLocationFailed", error = message.trim()),
                );
            }
            PendingCommand::Unit("open_user_accounts") => {
                self.notify_toast(ToastKind::Error, label("processes.user.manageFailed"));
            }
            PendingCommand::Pid {
                command: "kill_process",
                ..
            } if meta.locker => {
                self.overlay.locker_end_name = None;
                self.notify_toast(ToastKind::Error, message);
            }
            // A packaged service's security descriptor keeps the SCM from
            // changing it even for administrators: offer its registry value,
            // which takes the same rights. The host says whether it acted with
            // them (`accessDeniedPrivileged`); without them the usual guidance shows.
            PendingCommand::ServiceStartType { name, start_type }
                if meta.registry_start_type_allowed
                    && matches!(error, HostActionError::AccessDeniedPrivileged) =>
            {
                self.offer_registry_start_type(
                    name.clone(),
                    *start_type,
                    meta.display.clone(),
                    window,
                    cx,
                );
            }
            _ => {
                if !self.settings_failed(pending.command_name(), error, &message, window, cx) {
                    self.notify_toast(ToastKind::Error, message);
                }
            }
        }
        window.refresh();
    }

    /// A preference write finished: when saving starts to fail, says so once
    ///.
    pub(in crate::frontend) fn preferences_written(
        &mut self,
        saved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prefs.record(saved) {
            self.notify_toast(ToastKind::Error, label("settings.appearance.saveFailed"));
            window.refresh();
            cx.notify();
        }
    }
}

#[cfg(test)]
mod delete_tests {
    use super::runs_from_windows;

    #[test]
    fn task_codes_normalize_win32_and_preserve_hresult() {
        use super::hex_code;
        use serde_json::json;
        crate::catalog::register();
        let hresult = |bits: u32| {
            Some(argus_core::tr!(
                "tasks.code",
                code = format!("0x{bits:08X}")
            ))
        };
        assert_eq!(hex_code(&json!(2)), hresult(0x8007_0002));
        assert_eq!(hex_code(&json!(0x8000_4005u32)), hresult(0x8000_4005));
        assert_eq!(hex_code(&json!(-2147467259i32)), hresult(0x8000_4005));
        assert_eq!(hex_code(&json!(0)), None);
    }

    #[test]
    fn services_of_windows_are_told_by_their_program() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(runs_from_windows(&format!(
            r"{root}\system32\svchost.exe -k netsvcs -p"
        )));
        assert!(runs_from_windows(&format!(
            r#""{}\System32\spoolsv.exe""#,
            root.to_uppercase()
        )));
        assert!(runs_from_windows(r"\SystemRoot\System32\drivers\x.sys"));
        assert!(runs_from_windows(r"System32\drivers\x.sys"));
        assert!(!runs_from_windows(
            r#""C:\Program Files\Vendor\Windows Helper\agent.exe" /service"#
        ));
        assert!(!runs_from_windows(&format!(r"{root}Old\x.exe")));
        assert!(!runs_from_windows(""));
    }
}
