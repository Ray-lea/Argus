//! Privileges: running as administrator, the privileged service, the kernel
//! sensors and the task manager replacement, with what each card offers.
use argus_core::hardware::SensorState;
use argus_service::taskmgr::TaskmgrState;
use argus_service::{ManageServiceAction, RepairAction, ServiceState};

use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::widgets::{ButtonExt, ToastKind, Tone, service_connected, service_state};

/// What the kernel sensors card shows: its muted status line, any runtime
/// driver failure with its guide section, whether "Repair driver" is offered,
/// and whether the privileged-service prerequisite row is shown.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::frontend) struct SensorsView {
    pub status: Option<&'static str>,
    pub runtime_error: Option<(&'static str, crate::help::Help)>,
    pub repair: bool,
    pub need_service: bool,
}

pub(in crate::frontend) fn sensors_view(
    enabled: bool,
    busy: bool,
    sensor_state: Option<SensorState>,
    setup_pending: bool,
    service_state: Option<ServiceState>,
    driver_supported: bool,
) -> SensorsView {
    let repair = driver_supported
        && enabled
        && matches!(
            sensor_state,
            Some(SensorState::DriverUnavailable | SensorState::ModuleRejected)
        );
    if busy {
        return SensorsView {
            status: Some(if driver_supported {
                "settings.sensors.preparing"
            } else {
                "settings.sensors.preparingAcpi"
            }),
            runtime_error: None,
            repair,
            need_service: false,
        };
    }
    if !enabled {
        return SensorsView {
            status: Some(match (setup_pending, driver_supported) {
                (true, true) => "settings.sensors.resume",
                (true, false) => "settings.sensors.resumeAcpi",
                (false, _) => "settings.sensors.off",
            }),
            runtime_error: None,
            repair: false,
            need_service: service_state == Some(ServiceState::NotInstalled),
        };
    }
    if !driver_supported
        && matches!(
            sensor_state,
            Some(SensorState::DriverUnavailable | SensorState::ModuleRejected)
        )
    {
        // These PawnIO states cannot occur on ARM64; never show driver
        // repair or PawnIO errors there if an old/foreign reply carries one.
        return SensorsView {
            status: Some("performance.cpu.sensorState.noData"),
            runtime_error: None,
            repair: false,
            need_service: false,
        };
    }
    match sensor_state {
        Some(SensorState::DriverUnavailable) => SensorsView {
            status: None,
            runtime_error: Some((
                "settings.sensors.driverUnavailable",
                crate::help::Help::SensorDevice,
            )),
            repair: true,
            need_service: false,
        },
        Some(SensorState::ModuleRejected) => SensorsView {
            status: None,
            runtime_error: Some((
                "settings.sensors.moduleRejected",
                crate::help::Help::SensorDevice,
            )),
            repair: true,
            need_service: false,
        },
        Some(SensorState::Ready) => SensorsView {
            status: Some("performance.cpu.sensorState.ready"),
            runtime_error: None,
            repair: false,
            need_service: false,
        },
        Some(SensorState::ServiceUnavailable) => SensorsView {
            status: Some("performance.cpu.sensorState.serviceUnavailable"),
            runtime_error: None,
            repair: false,
            need_service: false,
        },
        Some(SensorState::Unsupported) => SensorsView {
            status: Some("performance.cpu.sensorState.unsupported"),
            runtime_error: None,
            repair: false,
            need_service: false,
        },
        Some(SensorState::NoData) => SensorsView {
            status: Some("performance.cpu.sensorState.noData"),
            runtime_error: None,
            repair: false,
            need_service: false,
        },
        Some(SensorState::Pending) | None => SensorsView {
            status: Some("performance.cpu.sensorState.pending"),
            runtime_error: None,
            repair: false,
            need_service: false,
        },
    }
}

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
    status: Option<&argus_service::admin::Status>,
    loading: bool,
    busy: bool,
    onboarding: bool,
) -> AdministratorView {
    let flag = |of: fn(&argus_service::admin::Status) -> bool| status.is_some_and(of);
    let (supported, enabled, ready, eligible) = (
        flag(|s| s.supported),
        flag(|s| s.enabled),
        flag(|s| s.ready),
        flag(|s| s.eligible),
    );
    let failed = status.is_some_and(|s| s.error.is_some());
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
        if flag(|s| s.elevated) {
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
        notes.push("admin.development");
    }
    if supported && !eligible {
        notes.push("admin.standardAccount");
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

    pub(super) fn service_card(&self, cx: &mut Context<Self>) -> SectionCard {
        // Nothing once the status could not be read: the card waits no longer.
        let status = self.held.privilege.get();
        let busy = self.overlay.busy.contains("privilege");
        let checking = !self.held.privilege.came();
        let state = if busy {
            label("settings.privilege.state.busy")
        } else if checking {
            label("settings.privilege.state.checking")
        } else {
            service_state(status)
        };
        let tone = if busy || checking {
            "busy"
        } else {
            match status {
                Some(status) if status.state == ServiceState::NotInstalled => "off",
                Some(status) if service_connected(status) => "ok",
                Some(_) | None => "warn",
            }
        };
        let app = self.held.info.version.as_str();
        let outdated = status
            .and_then(|status| status.version.as_deref())
            .filter(|v| !app.is_empty() && *v != app)
            .map(|v| tr!("settings.privilege.outdated", service = v, app = app));
        let service_error = match status {
            Some(status) if status.incompatible => Some(CardError::new(
                label("settings.privilege.incompatible"),
                Some(crate::help::Help::ServiceUpdate),
            )),
            #[cfg(debug_assertions)]
            Some(status)
                if matches!(
                    status.error,
                    Some(argus_service::ServiceIssue::ClientMismatch)
                ) =>
            {
                Some(CardError::new(
                    label("settings.privilege.devClientMismatch"),
                    Some(crate::help::Help::ServiceUpdate),
                ))
            }
            Some(status) => status.error.as_ref().map(|issue| {
                CardError::new(
                    crate::errors::format_service_issue(issue),
                    crate::errors::service_issue_help(issue),
                )
            }),
            None => None,
        };
        let error = self
            .overlay
            .errors
            .get("privilege")
            .cloned()
            .or(service_error)
            .or(outdated.map(CardError::from))
            // The state could not be read at all.
            .or_else(|| self.overlay.errors.get("privilegeStatus").cloned());
        let error = self.card_error_opt("privilegedService", error, cx);
        // What brings a damaged installation back, where this account may:
        // an update, or a repair that authorizes anew and asks first.
        let repair = status
            .filter(|status| status.state == ServiceState::Broken)
            .and_then(|status| status.repair)
            .map(|repair| match repair {
                RepairAction::Update => ManageServiceAction::Update,
                RepairAction::Repair => ManageServiceAction::Repair,
            });
        let note = label(match status.map(|status| status.state) {
            Some(ServiceState::Broken) if repair.is_some() => "settings.privilege.broken.repair",
            Some(ServiceState::Broken) => "settings.privilege.broken.remove",
            Some(ServiceState::DeletePending) => "settings.privilege.deletePending",
            Some(
                ServiceState::NotInstalled
                | ServiceState::Running
                | ServiceState::Stopped
                | ServiceState::StartPending
                | ServiceState::StopPending
                | ServiceState::Unavailable,
            )
            | None => "settings.privilege.statusDesc",
        });
        let action = |this: &Desktop,
                      id: &str,
                      key: &str,
                      act: ManageServiceAction,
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
                this.held.forget(&Answer::Privilege);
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
        if let Some(status) = status {
            match status.state {
                ServiceState::NotInstalled => controls.push(action(
                    self,
                    "install",
                    "settings.privilege.install.action",
                    ManageServiceAction::Install,
                    cx,
                )),
                ServiceState::Broken => {
                    // Starting or updating cannot work on what is left;
                    // removing the registration always can.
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
                        ManageServiceAction::Uninstall,
                        cx,
                    ));
                }
                ServiceState::DeletePending => {}
                ServiceState::Running
                | ServiceState::Stopped
                | ServiceState::StartPending
                | ServiceState::StopPending
                | ServiceState::Unavailable => {
                    if status.authorized && status.state == ServiceState::Stopped {
                        controls.push(action(
                            self,
                            "start",
                            "settings.privilege.start",
                            ManageServiceAction::Start,
                            cx,
                        ));
                    }
                    if status.authorized {
                        controls.push(action(
                            self,
                            "update",
                            service_update_key(status, app, cfg!(debug_assertions)),
                            ManageServiceAction::Update,
                            cx,
                        ));
                    }
                    controls.push(action(
                        self,
                        "uninstall",
                        "settings.privilege.uninstall.action",
                        ManageServiceAction::Uninstall,
                        cx,
                    ));
                }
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

    /// Secondary button shown in portable-edition warnings to guide users to
    /// the installer download page.
    fn portable_installer_alt(&self) -> Option<(String, widgets::Handler)> {
        self.portable().then(|| {
            (
                label("settings.portable.useInstaller"),
                Rc::new(
                    |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                        this.request(
                            crate::app_command::AppCommand::OpenDownloadPage,
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    },
                ) as widgets::Handler,
            )
        })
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
        let (title, mut body, confirm) = match action {
            argus_service::ManageServiceAction::Install => (
                label("settings.privilege.install.title"),
                label("settings.privilege.install.body"),
                "settings.privilege.install.action",
            ),
            argus_service::ManageServiceAction::Repair => (
                label("settings.privilege.repair.title"),
                label("settings.privilege.repair.body"),
                "settings.privilege.repair.confirm",
            ),
            argus_service::ManageServiceAction::Uninstall => (
                label("settings.privilege.uninstall.title"),
                tr!(
                    "settings.privilege.uninstall.body",
                    lead = label(uninstall_lead(
                        self.held.taskmgr.get().map(|status| status.state),
                    ))
                ),
                "settings.privilege.uninstall.confirm",
            ),
            argus_service::ManageServiceAction::Update
            | argus_service::ManageServiceAction::Start => {
                self.service_action(action, window, cx);
                return;
            }
        };
        let alt = if action == argus_service::ManageServiceAction::Install && self.portable() {
            body.push_str("\n\n");
            body.push_str(&label("settings.privilege.install.portableWarning"));
            self.portable_installer_alt()
        } else {
            None
        };
        let danger = action == argus_service::ManageServiceAction::Uninstall;
        let run = move |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
            this.service_action(action, window, cx)
        };
        self.ask_with_alt(title, body, label(confirm), danger, run, alt, window, cx);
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
    /// "service unavailable" (`before`, then the sample just taken), not
    /// through a service action of this window's, and the service manager
    /// confirms the stop. A request that outlived its time while the service
    /// kept running loses the readings just as well; the service manager's
    /// answer comes off this thread and is taken up at a later sample, while
    /// the sensors still find no service.
    pub(in crate::frontend) fn notice_service_stop(&mut self, before: Option<&str>) {
        use futures_util::FutureExt;
        let now = self
            .snapshot
            .as_ref()
            .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state.as_str()));
        let at = self.snapshot.as_ref().map_or(0, |s| s.timestamp);
        let acted = self.overlay.privilege_acted_at;
        if now != Some("serviceUnavailable")
            || before.is_none()
            || self.overlay.busy.contains("privilege")
            || self.overlay.busy.contains("taskmgr")
            || self.overlay.privilege_stop_noticed
            || !away_from_service_action(acted, at)
        {
            self.overlay.privilege_stop_check = None;
            return;
        }
        let lost = stop_transition(before, now);
        let confirmed = if lost && self.options.fixture.is_some() {
            // A fixture's service state stands for the service manager's.
            stopped(self.held.privilege.get().map(|s| s.state))
        } else {
            if lost {
                self.overlay.privilege_stop_check = Some(smol::unblock(|| {
                    stopped(argus_service::status().ok().map(|status| status.state))
                }));
            }
            let Some(check) = self.overlay.privilege_stop_check.as_mut() else {
                return;
            };
            let Some(confirmed) = check.now_or_never() else {
                return;
            };
            self.overlay.privilege_stop_check = None;
            confirmed
        };
        if !confirmed {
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

    pub(super) fn sensors_card(&self, window: &mut Window, cx: &mut Context<Self>) -> SectionCard {
        let p = self.nav.palette;
        let enabled = self.held.settings.kernel_sensors;
        let busy = self.overlay.busy.contains("sensors");
        let sensor_state = self
            .snapshot
            .as_ref()
            .and_then(|s| s.hardware.cpu_sensors.as_ref().map(|c| c.state));
        let view = sensors_view(
            enabled,
            busy,
            sensor_state,
            self.held.settings.sensor_setup_pending,
            self.held.privilege.get().map(|status| status.state),
            crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED,
        );
        let status = view.status.map(argus_core::i18n::text);
        let error = self.overlay.errors.get("sensors").cloned().or_else(|| {
            view.runtime_error
                .map(|(key, help)| CardError::new(label(key), Some(help)))
        });
        let switch = self.toggle(
            "kernel-sensors",
            label("settings.sensors.title"),
            enabled,
            busy,
            |this, on, window, cx| this.set_sensors(on, window, cx),
            window,
            cx,
        );
        let mut controls = Vec::with_capacity(if view.repair { 3 } else { 2 });
        if view.repair {
            let button = self
                .btn(
                    "sensor-repair",
                    label("settings.sensors.repair"),
                    None,
                    Tone::Plain,
                )
                // Preparing can take minutes: dimmed, it does not look
                // as if it could be clicked meanwhile.
                .inert_dimmed(busy)
                .on_click(cx.listener(|this, _, window, cx| this.set_sensors(true, window, cx)));
            controls.push(if self.options.test {
                div()
                    .relative()
                    .child(button)
                    .child(anchor_probe(
                        "sensor-repair".to_owned(),
                        self.nav.anchors.clone(),
                    ))
                    .into_any_element()
            } else {
                button.into_any_element()
            });
        }
        // Open while the driver is prepared too: the page is where to turn
        // when preparing it takes long or fails, and opening it waits on
        // nothing being prepared. ARM64 sensors use ACPI thermal zones and do
        // not install PawnIO.
        if crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED {
            let driver = self
                .btn(
                    "sensor-driver",
                    label("settings.sensors.driver"),
                    Some("ExternalIcon"),
                    Tone::Plain,
                )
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
            controls.push(driver);
        }
        controls.push(switch);
        // The sensors read through the privileged service: while it is not
        // installed, the step before the switch, where "turn on" leads.
        let first = view.need_service.then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(12.))
                .gap_y(px(6.))
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("settings.sensors.needService")),
                )
                .child(
                    self.btn_small(
                        "sensor-install-service",
                        label("settings.privilege.install.action"),
                        None,
                        Tone::Plain,
                    )
                    .inert(busy || self.overlay.busy.contains("privilege"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.manage_service(ManageServiceAction::Install, window, cx)
                    })),
                )
                .into_any_element()
        });
        let detail = status
            .clone()
            .or_else(|| view.runtime_error.map(|(key, _)| label(key)))
            .unwrap_or_default();
        let desc = if crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED {
            "settings.sensors.desc"
        } else {
            "settings.sensors.descAcpi"
        };
        let element = self.setting_card(
            "kernelSensors",
            self.glyph("BoltIcon"),
            label("settings.sensors.title"),
            Some(
                div()
                    .flex()
                    .flex_col()
                    .child(label(desc))
                    .when_some(status, |d, status| {
                        d.child(div().text_color(p.muted).child(status))
                    })
                    .into_any_element(),
            ),
            self.card_error_opt("kernelSensors", error, cx),
            controls,
            first,
        );
        SectionCard::new(
            element,
            [
                label("settings.sensors.title"),
                label(desc),
                detail,
                if crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED {
                    "PawnIO".to_owned()
                } else {
                    "ACPI".to_owned()
                },
            ],
        )
    }

    pub(in crate::frontend) fn set_sensors(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.portable()
            && enabled
            && !self.held.settings.kernel_sensors
            && crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED
        {
            let alt = self.portable_installer_alt();
            self.ask_with_alt(
                label("settings.sensors.portableConfirm.title"),
                label("settings.sensors.portableConfirm.body"),
                label("settings.sensors.portableConfirm.confirm"),
                false,
                |this, window, cx| this.request_sensors(true, false, window, cx),
                alt,
                window,
                cx,
            );
            return;
        }
        self.request_sensors(enabled, false, window, cx);
    }

    /// After the user agreed to replace the PawnIO registration another
    /// program made (`AppReply::SensorDriverForeign`).
    pub(in crate::frontend) fn replace_sensor_driver(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_sensors(true, true, window, cx);
    }

    fn request_sensors(
        &mut self,
        enabled: bool,
        replace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("sensors") {
            return;
        }
        let command = crate::app_command::AppCommand::SetKernelSensors { enabled, replace };
        if self.options.fixture.is_some() {
            self.request(
                command,
                None,
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            return;
        }
        self.overlay.busy.insert("sensors".into());
        self.overlay.errors.remove("sensors");
        self.request(
            command,
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    pub(super) fn task_manager_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let status = self.held.taskmgr.get();
        let busy = self.overlay.busy.contains("taskmgr");
        let opening = self.overlay.busy.contains("nativeTaskmgr");
        let checking = !self.held.taskmgr.came();
        let state = if busy {
            label("settings.taskManager.busy")
        } else if checking {
            label("settings.taskManager.checking")
        } else {
            match status {
                None => label("settings.taskManager.unknown"),
                Some(status) => label(&format!("settings.taskManager.state.{}", status.state)),
            }
        };
        let tone = if busy || checking {
            "busy"
        } else {
            match status.map(|status| status.state) {
                Some(TaskmgrState::Enabled) => "ok",
                Some(TaskmgrState::Disabled) => "off",
                Some(
                    TaskmgrState::RecoveryNeeded | TaskmgrState::Conflict | TaskmgrState::Revoked,
                )
                | None => "warn",
            }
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
                this.held.forget(&Answer::Taskmgr);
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
        if status.is_some_and(|status| status.can_enable) {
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
        let restorable = status.filter(|status| status.can_restore);
        if restorable.is_some() {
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
        let note = status.map_or_else(
            || label("settings.taskManager.retry"),
            |status| crate::errors::format_taskmgr_detail(&status.detail),
        );
        self.feature(
            "taskManager",
            "KeyboardIcon",
            label("settings.taskManager.title"),
            label("settings.taskManager.desc"),
            state,
            tone,
            note.into_any_element(),
            self.card_error_opt(
                "taskManager",
                self.overlay.errors.get("taskmgr").cloned(),
                cx,
            ),
            controls,
            restorable
                .map(|status| tr!("settings.taskManager.recovery", path = status.recovery_path)),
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
            let mut body = label("settings.taskManager.confirm.body");
            let alt = if self.portable() {
                body.push_str("\n\n");
                body.push_str(&label("settings.taskManager.confirm.portableWarning"));
                self.portable_installer_alt()
            } else {
                None
            };
            self.ask_with_alt(
                label("settings.taskManager.confirm.title"),
                body,
                label("settings.taskManager.enable"),
                false,
                run,
                alt,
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

    /// What the administrator setting shows, its error and its controls, under
    /// `id`: the same on the settings card and in the onboarding.
    fn administrator_parts(
        &self,
        id: &'static str,
        onboarding: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AdministratorView, Option<AnyElement>, Vec<AnyElement>) {
        let status = self.held.administrator.get();
        let busy = self.overlay.busy.contains("administrator");
        let loading = (!self.held.administrator.came()
            && !self.overlay.errors.contains_key("administratorStatus"))
            || self.overlay.busy.contains("administratorStatus");
        let view = administrator_view(status, loading, busy, onboarding);
        let error = self
            .overlay
            .errors
            .get("administrator")
            .cloned()
            .or_else(|| {
                status
                    .and_then(|status| status.error.as_ref())
                    .map(|error| {
                        CardError::new(
                            crate::errors::format_admin_error(error),
                            crate::errors::admin_error_help(error),
                        )
                    })
            })
            .or_else(|| self.overlay.errors.get("administratorStatus").cloned());
        let error = self.card_error_opt(id, error, cx);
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
            id,
            label("settings.administrator.allow"),
            view.checked,
            view.disabled,
            move |this, on, window, cx| this.set_administrator(on, false, onboarding, window, cx),
            window,
            cx,
        ));
        (view, error, controls)
    }

    /// Running Argus as administrator through the one-time grant.
    pub(in crate::frontend) fn administrator_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let (view, error, controls) = self.administrator_parts("administrator", false, window, cx);
        let note = div()
            .flex()
            .flex_col()
            .children(view.notes.iter().map(|key| div().child(label(key))))
            .into_any_element();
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

    /// Compact administrator status row for the onboarding step, avoiding
    /// repeating the step's heading title and description.
    pub(in crate::frontend) fn administrator_onboarding(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let (view, error, controls) =
            self.administrator_parts("onboarding-administrator", true, window, cx);
        let state = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(view.tone == "busy", |d| {
                        d.child(self.spinner(14., p.accent))
                    })
                    .when(view.tone == "ok", |d| {
                        d.child(icon("CheckIcon", p.accent).size(px(14.)))
                    })
                    .child(div().flex_1().min_w_0().child(label(view.state))),
            )
            .child(
                div()
                    .mt(px(2.))
                    .flex()
                    .flex_col()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .children(view.notes.iter().map(|key| div().child(label(key)))),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .min_h(px(56.))
                    .px(px(14.))
                    .py(px(10.))
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(6.))
                    .bg(p.layer)
                    .child(state)
                    .child(div().flex().items_center().gap(px(8.)).children(controls)),
            )
            .when_some(error, |d, error| {
                d.child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.danger)
                        .child(error),
                )
            })
            .into_any_element()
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
        if self.overlay.busy.contains("administrator") {
            return;
        }
        if self.portable() && enabled && !repair {
            let alt = self.portable_installer_alt();
            self.ask_with_alt(
                label("settings.administrator.portableConfirm.title"),
                label("settings.administrator.portableConfirm.body"),
                label("settings.administrator.portableConfirm.confirm"),
                false,
                move |this, window, cx| {
                    this.apply_set_administrator(true, false, onboarding, window, cx);
                },
                alt,
                window,
                cx,
            );
            return;
        }
        self.apply_set_administrator(enabled, repair, onboarding, window, cx);
    }

    fn apply_set_administrator(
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

/// A connected development service may deliberately keep running its
/// earlier build while the UI is rebuilt in the same watcher session.
fn service_update_key(
    status: &argus_service::ServiceStatus,
    app: &str,
    development: bool,
) -> &'static str {
    if development
        && !app.is_empty()
        && status.version.as_deref() == Some(app)
        && !status.incompatible
        && service_connected(status)
    {
        "settings.privilege.manualUpdate"
    } else {
        "settings.privilege.update"
    }
}

/// What the removal's confirmation says about the task manager entry, by the
/// state the card shows: the removal restores Windows Task Manager only where
/// Argus's value is in the entry, and keeps another program's configuration
/// as it is. Unread, it says what is done in either case.
fn uninstall_lead(replacement: Option<TaskmgrState>) -> &'static str {
    match replacement {
        Some(TaskmgrState::Enabled | TaskmgrState::RecoveryNeeded) => {
            "settings.privilege.uninstall.leadRestore"
        }
        Some(TaskmgrState::Disabled | TaskmgrState::Revoked) => {
            "settings.privilege.uninstall.leadNative"
        }
        Some(TaskmgrState::Conflict) => "settings.privilege.uninstall.leadOther",
        None => "settings.privilege.uninstall.leadUnknown",
    }
}

/// How long after a service action of this window's ends the sensors may
/// still go down because of it: the sensor client asks the service about once
/// a second, and a removal stops the service before it finishes.
const SERVICE_ACTION_GRACE_MS: i64 = 10_000;

/// Whether the sample at `at` is away from a service action of this
/// window's that ended at `acted`.
fn away_from_service_action(acted: Option<i64>, at: i64) -> bool {
    acted.is_none_or(|acted| at - acted > SERVICE_ACTION_GRACE_MS)
}

/// Whether the kernel sensors went from readings (`before`) to finding no
/// service (`now`). Sensors turned off have no state, and are not a stop.
fn stop_transition(before: Option<&str>, now: Option<&str>) -> bool {
    before == Some("ready") && now == Some("serviceUnavailable")
}

/// Whether the service manager tells of a stopped service: stopped,
/// stopping or removed. Running, starting or no answer is no stop.
fn stopped(scm: Option<ServiceState>) -> bool {
    matches!(
        scm,
        Some(ServiceState::Stopped | ServiceState::StopPending | ServiceState::NotInstalled)
    )
}

#[cfg(test)]
mod tests {
    use super::{
        AdministratorView, SensorsView, administrator_view, sensors_view, service_update_key,
        stopped, uninstall_lead,
    };
    use crate::help::Help;
    use argus_core::hardware::SensorState;
    use argus_service::ServiceState;

    #[test]
    fn only_a_connected_matching_development_service_has_an_optional_update() {
        let mut status = argus_service::ServiceStatus::default();
        status.state = ServiceState::Running;
        status.authorized = true;
        status.version = Some("1.0.0".into());
        let update = "settings.privilege.update";
        assert_eq!(
            service_update_key(&status, "1.0.0", true),
            "settings.privilege.manualUpdate"
        );
        assert_eq!(service_update_key(&status, "1.0.0", false), update);
        assert_eq!(service_update_key(&status, "1.0.1", true), update);
        status.incompatible = true;
        assert_eq!(service_update_key(&status, "1.0.0", true), update);
        status.incompatible = false;
        status.error = Some(argus_service::ServiceIssue::ClientMismatch);
        assert_eq!(service_update_key(&status, "1.0.0", true), update);
    }

    #[test]
    fn the_removal_says_what_becomes_of_the_task_manager_entry() {
        use argus_service::taskmgr::TaskmgrState::*;
        // Argus's value is in the entry: the removal restores it first.
        for state in [Enabled, RecoveryNeeded] {
            assert_eq!(
                uninstall_lead(Some(state)),
                "settings.privilege.uninstall.leadRestore"
            );
        }
        // Windows Task Manager opens already: nothing to restore.
        for state in [Disabled, Revoked] {
            assert_eq!(
                uninstall_lead(Some(state)),
                "settings.privilege.uninstall.leadNative"
            );
        }
        // Another program's configuration, which the removal keeps.
        assert_eq!(
            uninstall_lead(Some(Conflict)),
            "settings.privilege.uninstall.leadOther"
        );
        // Not read: what is done in either case.
        assert_eq!(
            uninstall_lead(None),
            "settings.privilege.uninstall.leadUnknown"
        );
    }

    #[test]
    fn only_the_service_manager_confirms_a_stop() {
        use argus_service::ServiceState::*;
        // A request that outlived its time while the service kept running.
        for state in [
            Some(Running),
            Some(StartPending),
            Some(Unavailable),
            Some(Broken),
            Some(DeletePending),
            None,
        ] {
            assert!(!stopped(state));
        }
        for state in [Stopped, StopPending, NotInstalled] {
            assert!(stopped(Some(state)));
        }
    }

    #[test]
    fn a_service_stop_is_one_from_readings_to_none_away_from_own_actions() {
        let service_stopped = |before, now, acted: Option<i64>, at| {
            super::stop_transition(before, now) && super::away_from_service_action(acted, at)
        };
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
    use argus_service::AdminError;
    use argus_service::admin::Status;

    fn status(enabled: bool, ready: bool, elevated: bool, error: Option<AdminError>) -> Status {
        Status {
            supported: true,
            enabled,
            ready,
            elevated,
            eligible: true,
            error,
        }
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
            Some(&status(true, true, false, Some(AdminError::Fallback))),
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
        development.supported = false;
        let view = administrator_view(Some(&development), false, false, false);
        assert!(view.disabled);
        assert!(view.notes.contains(&"admin.development"));
        // An enabled grant can still be turned off there, but not repaired.
        development.enabled = true;
        let view = administrator_view(Some(&development), false, false, false);
        assert!(!view.disabled && !view.repair);
        // An account without an administrator identity.
        let mut standard = status(false, false, false, None);
        standard.eligible = false;
        let view = administrator_view(Some(&standard), false, false, false);
        assert!(view.disabled);
        assert!(view.notes.contains(&"admin.standardAccount"));
        // A failed read: no status, nothing to explain beyond the two lines.
        let failed = administrator_view(None, false, false, false);
        assert_eq!(
            (failed.state, failed.disabled, failed.notes.len()),
            ("settings.administrator.off", true, 2)
        );
    }

    #[test]
    fn sensors_card_offers_driver_repair_and_help_when_driver_fails() {
        assert_eq!(
            sensors_view(
                true,
                false,
                Some(SensorState::DriverUnavailable),
                false,
                Some(ServiceState::Running),
                true,
            ),
            SensorsView {
                status: None,
                runtime_error: Some(("settings.sensors.driverUnavailable", Help::SensorDevice)),
                repair: true,
                need_service: false,
            }
        );
        assert_eq!(
            sensors_view(
                true,
                false,
                Some(SensorState::ModuleRejected),
                false,
                Some(ServiceState::Running),
                true,
            ),
            SensorsView {
                status: None,
                runtime_error: Some(("settings.sensors.moduleRejected", Help::SensorDevice)),
                repair: true,
                need_service: false,
            }
        );
        // While preparing a repair, keep the button inert without showing the stale error.
        assert_eq!(
            sensors_view(
                true,
                true,
                Some(SensorState::DriverUnavailable),
                false,
                Some(ServiceState::Running),
                true,
            ),
            SensorsView {
                status: Some("settings.sensors.preparing"),
                runtime_error: None,
                repair: true,
                need_service: false,
            }
        );
        // Ready, unsupported, no-data and service-unavailable states do not offer driver repair.
        for (state, key) in [
            (
                Some(SensorState::Ready),
                "performance.cpu.sensorState.ready",
            ),
            (
                Some(SensorState::Pending),
                "performance.cpu.sensorState.pending",
            ),
            (None, "performance.cpu.sensorState.pending"),
            (
                Some(SensorState::ServiceUnavailable),
                "performance.cpu.sensorState.serviceUnavailable",
            ),
            (
                Some(SensorState::Unsupported),
                "performance.cpu.sensorState.unsupported",
            ),
            (
                Some(SensorState::NoData),
                "performance.cpu.sensorState.noData",
            ),
        ] {
            assert_eq!(
                sensors_view(true, false, state, false, Some(ServiceState::Running), true,),
                SensorsView {
                    status: Some(key),
                    runtime_error: None,
                    repair: false,
                    need_service: false,
                }
            );
        }
        // Turned off: prompt to install the privileged service when missing, or resume setup.
        assert_eq!(
            sensors_view(
                false,
                false,
                None,
                false,
                Some(ServiceState::NotInstalled),
                true,
            ),
            SensorsView {
                status: Some("settings.sensors.off"),
                runtime_error: None,
                repair: false,
                need_service: true,
            }
        );
        assert_eq!(
            sensors_view(false, false, None, true, Some(ServiceState::Running), true,),
            SensorsView {
                status: Some("settings.sensors.resume"),
                runtime_error: None,
                repair: false,
                need_service: false,
            }
        );
    }

    #[test]
    fn acpi_sensors_report_service_resume_and_keep_no_data_and_unsupported_states() {
        // ARM64 has no PawnIO setup to resume; only the privileged service.
        assert_eq!(
            sensors_view(
                false,
                false,
                None,
                true,
                Some(ServiceState::NotInstalled),
                false,
            ),
            SensorsView {
                status: Some("settings.sensors.resumeAcpi"),
                runtime_error: None,
                repair: false,
                need_service: true,
            }
        );
        // ARM64 preparation checks the service only: no driver repair/status.
        assert_eq!(
            sensors_view(
                true,
                true,
                Some(SensorState::DriverUnavailable),
                false,
                Some(ServiceState::Running),
                false,
            ),
            SensorsView {
                status: Some("settings.sensors.preparingAcpi"),
                runtime_error: None,
                repair: false,
                need_service: false,
            }
        );
        for state in [SensorState::DriverUnavailable, SensorState::ModuleRejected] {
            assert_eq!(
                sensors_view(
                    true,
                    false,
                    Some(state),
                    false,
                    Some(ServiceState::Running),
                    false,
                ),
                SensorsView {
                    status: Some("performance.cpu.sensorState.noData"),
                    runtime_error: None,
                    repair: false,
                    need_service: false,
                }
            );
        }
        for (state, key) in [
            (
                Some(SensorState::NoData),
                "performance.cpu.sensorState.noData",
            ),
            (
                Some(SensorState::Unsupported),
                "performance.cpu.sensorState.unsupported",
            ),
            (
                Some(SensorState::ServiceUnavailable),
                "performance.cpu.sensorState.serviceUnavailable",
            ),
        ] {
            assert_eq!(
                sensors_view(
                    true,
                    false,
                    state,
                    false,
                    Some(ServiceState::Running),
                    false,
                ),
                SensorsView {
                    status: Some(key),
                    runtime_error: None,
                    repair: false,
                    need_service: false,
                }
            );
        }
    }
}
