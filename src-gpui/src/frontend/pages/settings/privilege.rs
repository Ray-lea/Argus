//! Privileges: running as administrator, the privileged service, the kernel
//! sensors and the task manager replacement, with what each card offers.
use super::*;
use crate::frontend::widgets::{ButtonExt, ToastKind, Tone, service_connected, service_state};

/// What the administrator card shows: locale keys for its state and notes,
/// the state's tone and its controls.
#[derive(Debug, PartialEq)]
pub(in crate::frontend) struct AdministratorView {
    pub state: &'static str,
    pub tone: &'static str,
    pub notes: Vec<&'static str>,
    /// Whether "Repair authorization" is offered.
    pub repair: bool,
    pub checked: bool,
    pub disabled: bool,
}

/// `status` is the host's `admin::Status` (none before it arrives or after it
/// failed); `loading` while it is being read, `busy` while a change runs.
pub(in crate::frontend) fn administrator_view(
    status: Option<&Value>,
    loading: bool,
    busy: bool,
    onboarding: bool,
) -> AdministratorView {
    let flag = |key: &str| status.is_some_and(|s| boolean(s, key));
    let (supported, enabled, ready, eligible) = (
        flag("supported"),
        flag("enabled"),
        flag("ready"),
        flag("eligible"),
    );
    let failed = status.is_some_and(|s| !s["error"].is_null());
    let working = busy || loading;
    let state = if working {
        "settings.administrator.busy"
    } else if enabled && ready {
        "settings.administrator.authorized"
    } else if enabled {
        "settings.administrator.repair"
    } else {
        "settings.administrator.off"
    };
    let tone = if working {
        "busy"
    } else if ready {
        "ok"
    } else if enabled {
        "warn"
    } else {
        "off"
    };
    let mut notes = vec![
        if flag("elevated") {
            "settings.administrator.currentAdmin"
        } else {
            "settings.administrator.currentStandard"
        },
        if onboarding {
            "settings.administrator.afterOnboarding"
        } else {
            "settings.administrator.restart"
        },
    ];
    if status.is_some() && !supported {
        notes.push("settings.administrator.development");
    }
    if supported && !eligible {
        notes.push("settings.administrator.standardAccount");
    }
    AdministratorView {
        state,
        tone,
        notes,
        repair: supported && enabled && (!ready || failed),
        checked: enabled,
        disabled: working || !eligible || (!supported && !enabled),
    }
}

impl Desktop {
    // ---- Privileges -----------------------------------------------------------

    pub(super) fn service_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self
            .data
            .get(&Answer::Privilege)
            .cloned()
            .unwrap_or(Value::Null);
        let busy = self.overlay.busy.contains("privilege");
        let checking = !self.data.contains_key(&Answer::Privilege);
        let state = if busy {
            label("settings.privilege.state.busy")
        } else if checking {
            label("settings.privilege.state.checking")
        } else {
            service_state(&status)
        };
        let tone = if busy || checking {
            "busy"
        } else if text(&status, "state") == "notInstalled" {
            "off"
        } else if service_connected(&status) {
            "ok"
        } else {
            "warn"
        };
        let app = text(&self.data[&Answer::Info], "version");
        let outdated = status["version"]
            .as_str()
            .filter(|v| !app.is_empty() && *v != app)
            .map(|v| tr!("settings.privilege.outdated", service = v, app = app));
        let service_error = if boolean(&status, "incompatible") {
            Some(label("settings.privilege.incompatible"))
        } else {
            crate::errors::format_service_issue_value(&status["error"])
        };
        let error = self
            .overlay
            .errors
            .get("privilege")
            .cloned()
            .or(service_error)
            .or(outdated)
            // The state could not be read at all.
            .or_else(|| self.overlay.errors.get("privilegeStatus").cloned());
        // What brings a damaged installation back, where this account may:
        // an update, or a repair that authorizes anew and asks first.
        let state_name = text(&status, "state");
        let repair = match (state_name, status["repair"].as_str()) {
            ("broken", Some("update")) => Some(argus_service::ManageServiceAction::Update),
            ("broken", Some("repair")) => Some(argus_service::ManageServiceAction::Repair),
            _ => None,
        };
        let note = label(match state_name {
            "broken" if repair.is_some() => "settings.privilege.broken.repair",
            "broken" => "settings.privilege.broken.remove",
            "deletePending" => "settings.privilege.deletePending",
            _ => "settings.privilege.statusDesc",
        });
        let action = |this: &Desktop,
                      id: &str,
                      key: &str,
                      act: argus_service::ManageServiceAction,
                      cx: &mut Context<Desktop>| {
            this.btn(format!("privilege-{id}"), label(key), None, Tone::Plain)
                .inert(busy || checking)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.manage_service(act, window, cx);
                }))
                .into_any_element()
        };
        let mut controls = vec![
            self.btn(
                "privilege-refresh",
                label("settings.refreshStatus"),
                None,
                Tone::Plain,
            )
            .inert(busy || checking)
            .on_click(cx.listener(|this, _, window, cx| {
                this.overlay.errors.remove("privilege");
                this.overlay.errors.remove("privilegeStatus");
                this.data.remove(&Answer::Privilege);
                this.request(
                    crate::app_command::AppCommand::PrivilegedServiceStatus,
                    Some(Answer::Privilege),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }))
            .into_any_element(),
        ];
        if !status.is_null() {
            if state_name == "notInstalled" {
                controls.push(action(
                    self,
                    "install",
                    "settings.privilege.install.action",
                    argus_service::ManageServiceAction::Install,
                    cx,
                ));
            } else if state_name == "broken" {
                // Starting or updating cannot work on what is left; removing
                // the registration always can.
                if let Some(repair) = repair {
                    controls.push(action(
                        self,
                        "repair",
                        "settings.privilege.repair.action",
                        repair,
                        cx,
                    ));
                }
                controls.push(action(
                    self,
                    "uninstall",
                    "settings.privilege.uninstall.action",
                    argus_service::ManageServiceAction::Uninstall,
                    cx,
                ));
            } else if state_name != "deletePending" {
                if boolean(&status, "authorized") && text(&status, "state") == "stopped" {
                    controls.push(action(
                        self,
                        "start",
                        "settings.privilege.start",
                        argus_service::ManageServiceAction::Start,
                        cx,
                    ));
                }
                if boolean(&status, "authorized") {
                    controls.push(action(
                        self,
                        "update",
                        "settings.privilege.update",
                        argus_service::ManageServiceAction::Update,
                        cx,
                    ));
                }
                controls.push(action(
                    self,
                    "uninstall",
                    "settings.privilege.uninstall.action",
                    argus_service::ManageServiceAction::Uninstall,
                    cx,
                ));
            }
        }
        self.feature(
            "privilegedService",
            "ShieldIcon",
            label("common.privilegedService"),
            label("settings.privilege.desc"),
            state,
            tone,
            note.into_any_element(),
            error,
            controls,
            None,
        )
    }

    /// Installs, starts, updates, repairs or removes the service. Installing
    /// and removing ask first, and so does a repair: it authorizes this
    /// account anew, which is confirmed with what an installation grants.
    pub(in crate::frontend) fn manage_service(
        &mut self,
        action: argus_service::ManageServiceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("privilege") {
            return;
        }
        let (title, body, confirm) = match action {
            argus_service::ManageServiceAction::Install => (
                label("settings.privilege.install.title"),
                label("settings.privilege.install.body"),
                "settings.privilege.install.action",
            ),
            argus_service::ManageServiceAction::Repair => (
                label("settings.privilege.repair.title"),
                format!(
                    "{}\n\n{}",
                    label("settings.privilege.repair.body"),
                    label("settings.privilege.install.body")
                ),
                "settings.privilege.repair.confirm",
            ),
            argus_service::ManageServiceAction::Uninstall => (
                label("settings.privilege.uninstall.title"),
                label("settings.privilege.uninstall.body"),
                "settings.privilege.uninstall.confirm",
            ),
            argus_service::ManageServiceAction::Update
            | argus_service::ManageServiceAction::Start => {
                self.service_action(action, window, cx);
                return;
            }
        };
        let danger = action == argus_service::ManageServiceAction::Uninstall;
        let run = move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            this.service_action(action, window, cx)
        };
        self.ask(title, body, label(confirm), danger, run, window, cx);
    }

    /// Says once per run that the service is registered but damaged, with a
    /// way to its card. A crash or an update that was cut short leaves it so,
    /// and Windows then fails to start it at every boot until it is repaired
    /// or removed. The onboarding shows the state itself.
    pub(in crate::frontend) fn notice_service_damage(
        &mut self,
        status: &argus_service::ServiceStatus,
    ) {
        if status.state != argus_service::ServiceState::Broken
            || self.overlay.privilege_damage_noticed
            || self
                .overlay
                .modal
                .iter()
                .chain(&self.overlay.below)
                .any(|modal| modal.kind == dialogs::ModalKind::Onboarding)
        {
            return;
        }
        self.overlay.privilege_damage_noticed = true;
        self.toast_with(
            ToastKind::Error,
            label("settings.privilege.broken.notice"),
            12000,
            vec![(
                label("settings.privilege.broken.view"),
                Rc::new(
                    |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                        this.locate_setting("privilege", "privilegedService", window, cx)
                    },
                ),
            )],
        );
    }

    /// Says once per run that the privileged service stopped while Argus used
    /// it, with a way to its card: the kernel sensors went from readings to
    /// "service unavailable" (`before`, then the sample just taken), and not
    /// through a service action of this window's. Otherwise only readings
    /// that end show it, as when security software stops the service or
    /// refuses to start it again.
    pub(in crate::frontend) fn notice_service_stop(&mut self, before: Option<&str>) {
        let acted = self.overlay.privilege_acted_at;
        if !service_stopped(
            before,
            self.snapshot
                .as_ref()
                .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state.as_str())),
            acted,
            self.snapshot.as_ref().map_or(0, |s| s.timestamp),
        ) || self.overlay.busy.contains("privilege")
            || self.overlay.busy.contains("taskmgr")
            || self.overlay.privilege_stop_noticed
        {
            return;
        }
        self.overlay.privilege_stop_noticed = true;
        self.toast_with(
            ToastKind::Error,
            label("settings.privilege.stopped"),
            12000,
            vec![(
                label("settings.privilege.broken.view"),
                Rc::new(
                    |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                        this.locate_setting("privilege", "privilegedService", window, cx)
                    },
                ),
            )],
        );
    }

    /// Notes when a service action of this window's ended, in sample time:
    /// the sensors that go with it a moment later are its doing.
    pub(super) fn note_service_action_end(&mut self) {
        if let Some(at) = self.snapshot.as_ref().map(|s| s.timestamp) {
            self.overlay.privilege_acted_at = Some(at);
        }
    }

    /// Runs a service action without asking (the onboarding acts in place).
    pub(in crate::frontend) fn service_action(
        &mut self,
        action: argus_service::ManageServiceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("privilege") || self.options.fixture.is_some() {
            return;
        }
        self.overlay.busy.insert("privilege".into());
        self.overlay.errors.remove("privilege");
        self.overlay.privilege_action = Some(action);
        self.request(
            crate::app_command::AppCommand::ManagePrivilegedService { action },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn sensors_card(
        &self,
        settings: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let enabled = boolean(settings, "kernelSensors");
        let busy = self.overlay.busy.contains("sensors");
        let status = if busy {
            label("settings.sensors.preparing")
        } else if enabled {
            argus_core::i18n::text(&format!(
                "performance.cpu.sensorState.{}",
                self.snapshot
                    .as_ref()
                    .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state.as_str()))
                    .unwrap_or("pending")
            ))
        } else {
            label("settings.sensors.off")
        };
        let driver = self
            .btn(
                "sensor-driver",
                label("settings.sensors.driver"),
                Some("ExternalIcon"),
                Tone::Plain,
            )
            .inert(busy)
            .on_click(cx.listener(|this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::OpenSensorDriverPage,
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }))
            .into_any_element();
        let switch = self.toggle(
            "kernel-sensors",
            label("settings.sensors.title"),
            enabled,
            busy,
            |this, on, window, cx| this.set_sensors(on, window, cx),
            window,
            cx,
        );
        self.setting(
            "kernelSensors",
            self.glyph("BoltIcon"),
            label("settings.sensors.title"),
            Some(
                div()
                    .flex()
                    .flex_col()
                    .child(label("settings.sensors.desc"))
                    .child(div().text_color(p.muted).child(status))
                    .into_any_element(),
            ),
            self.overlay.errors.get("sensors").cloned(),
            vec![driver, switch],
        )
    }

    pub(in crate::frontend) fn set_sensors(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("sensors") || self.options.fixture.is_some() {
            return;
        }
        self.overlay.busy.insert("sensors".into());
        self.overlay.errors.remove("sensors");
        self.request(
            crate::app_command::AppCommand::SetKernelSensors { enabled },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn task_manager_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let status = self
            .data
            .get(&Answer::Taskmgr)
            .cloned()
            .unwrap_or(Value::Null);
        let busy = self.overlay.busy.contains("taskmgr");
        let opening = self.overlay.busy.contains("nativeTaskmgr");
        let checking = !self.data.contains_key(&Answer::Taskmgr);
        let state_name = text(&status, "state");
        let state = if busy {
            label("settings.taskManager.busy")
        } else if checking {
            label("settings.taskManager.checking")
        } else if status.is_null() {
            label("settings.taskManager.unknown")
        } else {
            label(&format!("settings.taskManager.state.{state_name}"))
        };
        let tone = if busy || checking {
            "busy"
        } else if state_name == "enabled" {
            "ok"
        } else if state_name == "disabled" {
            "off"
        } else {
            "warn"
        };
        let mut controls = vec![
            self.btn(
                "taskmgr-refresh",
                label("settings.refreshStatus"),
                None,
                Tone::Plain,
            )
            .inert(busy || checking || opening)
            .on_click(cx.listener(|this, _, window, cx| {
                this.overlay.errors.remove("taskmgr");
                this.data.remove(&Answer::Taskmgr);
                this.request(
                    crate::app_command::AppCommand::TaskManagerStatus,
                    Some(Answer::Taskmgr),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }))
            .into_any_element(),
        ];
        if boolean(&status, "canEnable") {
            controls.push(
                self.btn(
                    "taskmgr-enable",
                    label("settings.taskManager.enable"),
                    None,
                    Tone::Plain,
                )
                .inert(busy || checking || opening)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.manage_task_manager(
                        argus_service::taskmgr::ManageTaskmgrAction::Enable,
                        window,
                        cx,
                    )
                }))
                .into_any_element(),
            );
        }
        if boolean(&status, "canRestore") {
            controls.push(
                self.btn(
                    "taskmgr-restore",
                    label("settings.taskManager.restore"),
                    None,
                    Tone::Plain,
                )
                .inert(busy || checking || opening)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.manage_task_manager(
                        argus_service::taskmgr::ManageTaskmgrAction::Restore,
                        window,
                        cx,
                    )
                }))
                .into_any_element(),
            );
        }
        let open_label = label(if opening {
            "settings.taskManager.openingNative"
        } else {
            "settings.taskManager.openNative"
        });
        controls.push(
            self.btn("taskmgr-open-native", "", None, Tone::Plain)
                .accessibility_label(open_label.clone())
                .child(div().flex_shrink_0().child(self.glyph("ExternalLinkIcon")))
                .child(div().min_w_0().whitespace_normal().child(open_label))
                .max_w_full()
                .h_auto()
                .min_h(px(32.))
                .py(px(6.))
                .whitespace_normal()
                .inert(busy || opening)
                .tooltip(|window, cx| {
                    widgets::tooltip(label("settings.taskManager.openNativeHint"), window, cx)
                })
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.options.fixture.is_some()
                        || this.overlay.busy.contains("taskmgr")
                        || !this.overlay.busy.insert("nativeTaskmgr".into())
                    {
                        return;
                    }
                    this.overlay.errors.remove("taskmgr");
                    this.request(
                        crate::app_command::AppCommand::OpenNativeTaskManager,
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element(),
        );
        let note = crate::errors::format_taskmgr_detail_value(&status["detail"])
            .unwrap_or_else(|| label("settings.taskManager.retry"));
        self.feature(
            "taskManager",
            "KeyboardIcon",
            label("settings.taskManager.title"),
            label("settings.taskManager.desc"),
            state,
            tone,
            note.into_any_element(),
            self.overlay.errors.get("taskmgr").cloned(),
            controls,
            boolean(&status, "canRestore").then(|| {
                tr!(
                    "settings.taskManager.recovery",
                    path = text(&status, "recoveryPath")
                )
            }),
        )
    }

    /// Enables the replacement after asking; restoring asks nothing.
    pub(in crate::frontend) fn manage_task_manager(
        &mut self,
        action: argus_service::taskmgr::ManageTaskmgrAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("taskmgr") {
            return;
        }
        let enable = action == argus_service::taskmgr::ManageTaskmgrAction::Enable;
        let run = move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            this.task_manager_action(action, window, cx)
        };
        if enable {
            self.ask(
                label("settings.taskManager.confirm.title"),
                label("settings.taskManager.confirm.body"),
                label("settings.taskManager.enable"),
                false,
                run,
                window,
                cx,
            );
        } else {
            run(self, window, cx);
        }
    }

    /// Enables or restores the replacement without asking.
    pub(in crate::frontend) fn task_manager_action(
        &mut self,
        action: argus_service::taskmgr::ManageTaskmgrAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("taskmgr")
            || self.overlay.busy.contains("nativeTaskmgr")
            || self.options.fixture.is_some()
        {
            return;
        }
        self.overlay.busy.insert("taskmgr".into());
        self.overlay.errors.remove("taskmgr");
        self.overlay.taskmgr_action = Some(action);
        self.request(
            crate::app_command::AppCommand::ManageTaskManager { action },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// Running Argus as administrator through the one-time grant
    ///; the onboarding shows the same
    /// card and defers the restart to its end.
    pub(in crate::frontend) fn administrator_card(
        &self,
        onboarding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = self.data.get(&Answer::Administrator);
        let busy = self.overlay.busy.contains("administrator");
        let loading = (status.is_none()
            && !self.overlay.errors.contains_key("administratorStatus"))
            || self.overlay.busy.contains("administratorStatus");
        let view = administrator_view(status, loading, busy, onboarding);
        let note = div()
            .flex()
            .flex_col()
            .children(view.notes.iter().map(|key| div().child(label(key))))
            .into_any_element();
        let error = self
            .overlay
            .errors
            .get("administrator")
            .cloned()
            .or_else(|| status.and_then(|s| crate::errors::format_admin_error_value(&s["error"])))
            .or_else(|| self.overlay.errors.get("administratorStatus").cloned());
        let mut controls = vec![];
        if view.repair {
            controls.push(
                self.btn(
                    "administrator-repair",
                    label("settings.administrator.repair"),
                    None,
                    Tone::Plain,
                )
                .inert(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_administrator(true, true, onboarding, window, cx)
                }))
                .into_any_element(),
            );
        }
        controls.push(self.toggle(
            if onboarding {
                "onboarding-administrator"
            } else {
                "administrator"
            },
            label("settings.administrator.allow"),
            view.checked,
            view.disabled,
            move |this, on, window, cx| this.set_administrator(on, false, onboarding, window, cx),
            window,
            cx,
        ));
        self.feature(
            "administrator",
            "ShieldIcon",
            label("settings.administrator.title"),
            label("settings.administrator.desc"),
            label(view.state),
            view.tone,
            note,
            error,
            controls,
            None,
        )
    }

    /// Turns the administrator start on or off, or repairs it. Outside the
    /// onboarding the host restarts Argus at once with the new permissions.
    fn set_administrator(
        &mut self,
        enabled: bool,
        repair: bool,
        onboarding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("administrator") || self.options.fixture.is_some() {
            return;
        }
        self.overlay.busy.insert("administrator".into());
        self.overlay.errors.remove("administrator");
        self.request(
            crate::app_command::AppCommand::SetAdministratorMode {
                enabled,
                defer: onboarding,
                repair: Some(repair),
            },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        cx.notify();
    }
}

/// How long after a service action of this window's ends the sensors may
/// still go down because of it: the sensor client asks the service about once
/// a second, and a removal stops the service before it finishes.
const SERVICE_ACTION_GRACE_MS: i64 = 10_000;

/// Whether the sample at `at` says the privileged service stopped under
/// Argus: the kernel sensors gave readings (`before`) and now find no service
/// (`now`), and no service action of this window's ended (`acted`) shortly
/// before. Sensors turned off have no state, and are not a stop.
fn service_stopped(before: Option<&str>, now: Option<&str>, acted: Option<i64>, at: i64) -> bool {
    before == Some("ready")
        && now == Some("serviceUnavailable")
        && acted.is_none_or(|acted| at - acted > SERVICE_ACTION_GRACE_MS)
}

#[cfg(test)]
mod tests {
    use super::{AdministratorView, administrator_view, service_stopped};

    #[test]
    fn a_service_stop_is_one_from_readings_to_none_away_from_own_actions() {
        let ready = Some("ready");
        let gone = Some("serviceUnavailable");
        assert!(service_stopped(ready, gone, None, 50_000));
        assert!(service_stopped(ready, gone, Some(20_000), 50_000));
        // Its own removal or update a moment ago.
        assert!(!service_stopped(ready, gone, Some(45_000), 50_000));
        // Not a change, never ready, sensors turned off, another failure.
        assert!(!service_stopped(gone, gone, None, 50_000));
        assert!(!service_stopped(Some("pending"), gone, None, 50_000));
        assert!(!service_stopped(ready, None, None, 50_000));
        assert!(!service_stopped(
            ready,
            Some("driverUnavailable"),
            None,
            50_000
        ));
    }
    use serde_json::{Value, json};

    fn status(enabled: bool, ready: bool, elevated: bool, error: Option<&str>) -> Value {
        json!({
            "supported": true,
            "enabled": enabled,
            "ready": ready,
            "elevated": elevated,
            "eligible": true,
            "error": error,
        })
    }

    #[test]
    fn administrator_card_follows_the_grant() {
        // Off: the switch is free, nothing to repair.
        let off = administrator_view(
            Some(&status(false, false, false, None)),
            false,
            false,
            false,
        );
        assert_eq!(
            off,
            AdministratorView {
                state: "settings.administrator.off",
                tone: "off",
                notes: vec![
                    "settings.administrator.currentStandard",
                    "settings.administrator.restart"
                ],
                repair: false,
                checked: false,
                disabled: false,
            }
        );
        // Authorized and running elevated.
        let on = administrator_view(Some(&status(true, true, true, None)), false, false, false);
        assert_eq!(
            (on.state, on.tone, on.repair, on.checked, on.disabled),
            (
                "settings.administrator.authorized",
                "ok",
                false,
                true,
                false
            )
        );
        assert_eq!(on.notes[0], "settings.administrator.currentAdmin");
        // Enabled but not ready: the state asks for a repair, which is offered.
        let broken =
            administrator_view(Some(&status(true, false, false, None)), false, false, false);
        assert_eq!(
            (broken.state, broken.tone, broken.repair),
            ("settings.administrator.repair", "warn", true)
        );
        // Ready, but this start fell back: repair stays offered.
        let fallback = administrator_view(
            Some(&status(true, true, false, Some("fallback"))),
            false,
            false,
            false,
        );
        assert_eq!(
            (fallback.state, fallback.tone, fallback.repair),
            ("settings.administrator.authorized", "ok", true)
        );
    }

    #[test]
    fn administrator_card_waits_and_explains() {
        // Before the status arrives, and while a change runs.
        let loading = administrator_view(None, true, false, false);
        assert_eq!(
            (
                loading.state,
                loading.tone,
                loading.disabled,
                loading.checked
            ),
            ("settings.administrator.busy", "busy", true, false)
        );
        let busy = administrator_view(Some(&status(false, false, false, None)), false, true, true);
        assert_eq!(
            (busy.state, busy.disabled),
            ("settings.administrator.busy", true)
        );
        assert_eq!(busy.notes[1], "settings.administrator.afterOnboarding");
        // A development build: off and locked, with the reason.
        let mut development = status(false, false, false, None);
        development["supported"] = json!(false);
        let view = administrator_view(Some(&development), false, false, false);
        assert!(view.disabled);
        assert!(view.notes.contains(&"settings.administrator.development"));
        // An enabled grant can still be turned off there, but not repaired.
        development["enabled"] = json!(true);
        let view = administrator_view(Some(&development), false, false, false);
        assert!(!view.disabled && !view.repair);
        // An account without an administrator identity.
        let mut standard = status(false, false, false, None);
        standard["eligible"] = json!(false);
        let view = administrator_view(Some(&standard), false, false, false);
        assert!(view.disabled);
        assert!(
            view.notes
                .contains(&"settings.administrator.standardAccount")
        );
        // A failed read: no status, nothing to explain beyond the two lines.
        let failed = administrator_view(None, false, false, false);
        assert_eq!(
            (failed.state, failed.disabled, failed.notes.len()),
            ("settings.administrator.off", true, 2)
        );
    }
}
