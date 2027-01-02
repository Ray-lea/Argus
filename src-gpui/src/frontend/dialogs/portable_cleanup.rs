//! Guided cleanup before removing a portable executable (`ModalKind::PortableCleanup`)
//! and the settings/about entry cards that open it.
use super::super::*;
use super::Modal;
use crate::frontend::layout::anchor_probe;
use crate::frontend::pages::section_rail::SectionCard;
use crate::portable_cleanup::{PortableCleanupReport, format_leftover_paths};
use argus_service::ServiceState;
use argus_service::taskmgr::TaskmgrState;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Tone};

/// Status of an individual system integration item in the cleanup checklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) enum ItemStatus {
    /// Asked, and not answered yet.
    Checking,
    /// The status could not be read: it may still be enabled.
    Unknown,
    NotEnabled,
    WillRestore,
    WillUninstall,
    WillRemove,
    DeletePending,
}

impl ItemStatus {
    pub(in crate::frontend) const fn needs_action(self) -> bool {
        matches!(
            self,
            Self::WillRestore | Self::WillUninstall | Self::WillRemove
        )
    }

    pub(in crate::frontend) const fn label_key(self) -> &'static str {
        match self {
            Self::Checking => "settings.portableCleanup.statusChecking",
            Self::Unknown => "settings.portableCleanup.statusUnknown",
            Self::NotEnabled => "settings.portableCleanup.statusNotEnabled",
            Self::WillRestore => "settings.portableCleanup.statusWillRestore",
            Self::WillUninstall => "settings.portableCleanup.statusWillUninstall",
            Self::WillRemove => "settings.portableCleanup.statusWillRemove",
            Self::DeletePending => "settings.portableCleanup.statusDeletePending",
        }
    }
}

/// Snapshot of system-level integrations relevant before deleting a portable EXE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::frontend) struct PortableIntegrationState {
    pub taskmgr: ItemStatus,
    pub service: ItemStatus,
    pub admin: ItemStatus,
    pub autostart: ItemStatus,
    pub pawnio_note: bool,
}

impl PortableIntegrationState {
    /// For `taskmgr`, `service` and `admin_enabled`: `None` while the status
    /// is still loading, `Some(None)` when it could not be read.
    pub(in crate::frontend) fn inspect(
        taskmgr: Option<Option<TaskmgrState>>,
        service: Option<Option<ServiceState>>,
        admin_enabled: Option<Option<bool>>,
        autostart: bool,
        pawnio_note: bool,
    ) -> Self {
        let taskmgr_status = match taskmgr {
            None => ItemStatus::Checking,
            Some(None) => ItemStatus::Unknown,
            Some(Some(TaskmgrState::Enabled | TaskmgrState::RecoveryNeeded)) => {
                ItemStatus::WillRestore
            }
            Some(Some(_)) => ItemStatus::NotEnabled,
        };
        let service_status = match service {
            None => ItemStatus::Checking,
            Some(None) => ItemStatus::Unknown,
            Some(Some(ServiceState::NotInstalled)) => ItemStatus::NotEnabled,
            Some(Some(ServiceState::DeletePending)) => ItemStatus::DeletePending,
            Some(Some(_)) => ItemStatus::WillUninstall,
        };
        let admin_status = match admin_enabled {
            None => ItemStatus::Checking,
            Some(None) => ItemStatus::Unknown,
            Some(Some(true)) => ItemStatus::WillRemove,
            Some(Some(false)) => ItemStatus::NotEnabled,
        };
        let autostart_status = if autostart {
            ItemStatus::WillRemove
        } else {
            ItemStatus::NotEnabled
        };
        Self {
            taskmgr: taskmgr_status,
            service: service_status,
            admin: admin_status,
            autostart: autostart_status,
            pawnio_note,
        }
    }

    /// Whether at least one system integration currently requires cleanup.
    pub(in crate::frontend) const fn needs_cleanup(self) -> bool {
        self.taskmgr.needs_action()
            || self.service.needs_action()
            || self.admin.needs_action()
            || self.autostart.needs_action()
    }

    const fn items(self) -> [ItemStatus; 4] {
        [self.taskmgr, self.service, self.admin, self.autostart]
    }

    /// Whether a status is still being read.
    pub(in crate::frontend) fn checking(self) -> bool {
        self.items().contains(&ItemStatus::Checking)
    }

    /// Whether a status could not be read: cleanup checks it again itself.
    pub(in crate::frontend) fn uncertain(self) -> bool {
        self.items().contains(&ItemStatus::Unknown)
    }

    /// Whether every status is known and none needs cleanup: only then may
    /// the program file simply be deleted.
    pub(in crate::frontend) fn settled_clean(self) -> bool {
        !self.needs_cleanup() && !self.checking() && !self.uncertain()
    }

    /// Whether cleanup has something to do, or to check again: with
    /// `delete_data`, there is always the data.
    pub(in crate::frontend) fn can_run(self, delete_data: bool) -> bool {
        self.needs_cleanup() || self.uncertain() || delete_data
    }

    /// Whether what is cleaned up serves every account on the computer: the
    /// Task Manager replacement and the privileged service.
    pub(in crate::frontend) const fn affects_all_accounts(self) -> bool {
        self.taskmgr.needs_action() || self.service.needs_action()
    }

    /// Title keys of currently active system integrations, in safe cleanup order.
    pub(in crate::frontend) fn active_title_keys(self) -> Vec<&'static str> {
        let mut keys = Vec::new();
        if self.taskmgr.needs_action() {
            keys.push("settings.taskManager.title");
        }
        if self.service.needs_action() {
            keys.push("common.privilegedService");
        }
        if self.admin.needs_action() {
            keys.push("settings.administrator.title");
        }
        if self.autostart.needs_action() {
            keys.push("settings.startup.autostart.title");
        }
        keys
    }
}

impl Desktop {
    pub(in crate::frontend) fn portable_integration_state(&self) -> PortableIntegrationState {
        let pawnio_note = crate::platform::PAWNIO_SENSOR_DRIVER_SUPPORTED
            && self.kernel_sensors_supported()
            && (self.held.settings.kernel_sensors || self.held.settings.sensor_setup_pending);
        PortableIntegrationState::inspect(
            self.held
                .taskmgr
                .came()
                .then(|| self.held.taskmgr.get().map(|s| s.state)),
            self.held
                .privilege
                .came()
                .then(|| self.held.privilege.get().map(|s| s.state)),
            self.held.administrator.came().then(|| {
                // A grant it could not check may be there all the same.
                self.held
                    .administrator
                    .get()
                    .filter(|status| status.enabled || status.error.is_none())
                    .map(|status| status.enabled)
            }),
            self.held.settings.autostart,
            pawnio_note,
        )
    }

    /// Entry card in Settings -> Permissions (shown for portable builds only).
    pub(in crate::frontend) fn portable_cleanup_card(&self, cx: &mut Context<Self>) -> SectionCard {
        let p = self.nav.palette;
        let state = self.portable_integration_state();
        let active = state.active_title_keys();
        let title = label("settings.portableCleanup.title");
        let desc = label("settings.portableCleanup.desc");
        // Only statuses all read and all off let the file simply go.
        let warn = state.needs_cleanup() || state.uncertain();
        let summary = if !active.is_empty() {
            let names: Vec<String> = active.into_iter().map(label).collect();
            tr!(
                "settings.portableCleanup.activeSummary",
                items = names.join(" / ")
            )
        } else if state.uncertain() {
            label("settings.portableCleanup.uncertain")
        } else if state.checking() {
            label("settings.portableCleanup.statusChecking")
        } else {
            label("settings.portableCleanup.cleanSummary")
        };
        let open_label = label("settings.portableCleanup.open");
        let button = self
            .btn(
                "portable-cleanup-open",
                open_label.clone(),
                None,
                if warn { Tone::Danger } else { Tone::Plain },
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_portable_cleanup(window, cx);
            }));
        let button = if self.options.test {
            div()
                .relative()
                .child(button)
                .child(anchor_probe(
                    "portable-cleanup-open".to_owned(),
                    self.nav.anchors.clone(),
                ))
                .into_any_element()
        } else {
            button.into_any_element()
        };
        let summary_el = if warn {
            div()
                .mt(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(icon("WarningIcon", p.heat).size(px(14.)).flex_shrink_0())
                .child(div().flex_1().min_w_0().child(summary.clone()))
                .into_any_element()
        } else {
            div()
                .mt(px(2.))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(summary.clone())
                .into_any_element()
        };
        let element = self.setting(
            "portableCleanup",
            self.glyph("TrashIcon"),
            title.clone(),
            Some(
                div()
                    .flex()
                    .flex_col()
                    .child(desc.clone())
                    .child(summary_el)
                    .into_any_element(),
            ),
            None,
            vec![button],
        );
        SectionCard::new(element, [title, desc, summary, open_label])
    }

    /// Opens the portable cleanup dialog and refreshes system integration states.
    pub(in crate::frontend) fn open_portable_cleanup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_dialog(
            "portableCleanup",
            json!({"deleteData": false, "done": false}),
            window,
            cx,
        );
        if self.options.fixture.is_none() {
            use crate::app_command::{AppCommand, RequestMeta};
            // What was read before may be stale: the dialog waits for the
            // answers to these requests before it says nothing is left.
            for answer in [Answer::Privilege, Answer::Administrator, Answer::Taskmgr] {
                self.held.forget(&answer);
            }
            self.request(
                AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::AdministratorStatus,
                Some(Answer::Administrator),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::TaskManagerStatus,
                Some(Answer::Taskmgr),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::GetSettings,
                Some(Answer::Settings),
                RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    /// Starts the single-UAC cleanup command from the dialog.
    pub(in crate::frontend) fn run_portable_cleanup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("portableCleanup") {
            return;
        }
        let delete_data = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == super::ModalKind::PortableCleanup)
            .and_then(|m| m.args["deleteData"].as_bool())
            .unwrap_or(false);
        if !self.portable_integration_state().can_run(delete_data) {
            return;
        }
        if let Some(modal) = &mut self.overlay.modal
            && modal.kind == super::ModalKind::PortableCleanup
        {
            modal.error = None;
        }
        if self.options.fixture.is_some() {
            self.request(
                crate::app_command::AppCommand::PortableCleanup { delete_data },
                None,
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            return;
        }
        self.overlay.busy.insert("portableCleanup".into());
        self.request(
            crate::app_command::AppCommand::PortableCleanup { delete_data },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        cx.notify();
    }

    pub(in crate::frontend) fn portable_cleanup_finished(
        &mut self,
        report: PortableCleanupReport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlay.busy.remove("portableCleanup");
        if let Some(modal) = &mut self.overlay.modal
            && modal.kind == super::ModalKind::PortableCleanup
        {
            modal.error = None;
            modal.args["done"] = json!(true);
            modal.args["report"] = serde_json::to_value(&report).unwrap_or_else(|_| json!({}));
        }
        if self.options.fixture.is_none() {
            use crate::app_command::{AppCommand, RequestMeta};
            self.request(
                AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::AdministratorStatus,
                Some(Answer::Administrator),
                RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                AppCommand::TaskManagerStatus,
                Some(Answer::Taskmgr),
                RequestMeta::default(),
                window,
                cx,
            );
        }
    }

    pub(in crate::frontend) fn portable_cleanup_failed(&mut self, message: String) {
        self.overlay.busy.remove("portableCleanup");
        if let Some(modal) = &mut self.overlay.modal
            && modal.kind == super::ModalKind::PortableCleanup
        {
            modal.error = Some(tr!("settings.portableCleanup.failed", error = message));
        }
    }

    pub(super) fn portable_cleanup_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let busy = self.overlay.busy.contains("portableCleanup");
        let done = modal.args["done"].as_bool().unwrap_or(false);
        let delete_data = modal.args["deleteData"].as_bool().unwrap_or(false);
        let state = self.portable_integration_state();
        let tinted =
            |color: Hsla, light: f32, dark: f32| color.opacity(if p.dark { dark } else { light });

        let pawnio_banner = state.pawnio_note.then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .child(icon("WarningIcon", p.heat).size(px(14.)).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(label("settings.portableCleanup.pawnioNote")),
                )
                .child(
                    self.btn_small(
                        format!("modal-{id}-open-apps"),
                        label("settings.portableCleanup.openApps"),
                        Some("ExternalIcon"),
                        Tone::Plain,
                    )
                    .inert(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.request(
                            crate::app_command::AppCommand::OpenWindowsAppsSettings,
                            None,
                            crate::app_command::RequestMeta::default(),
                            window,
                            cx,
                        );
                    })),
                )
        });

        let wrap_anchor = |el: AnyElement, name: &str| {
            if self.options.test {
                div()
                    .relative()
                    .child(el)
                    .child(anchor_probe(name.to_owned(), self.nav.anchors.clone()))
                    .into_any_element()
            } else {
                el
            }
        };

        if done {
            let report: PortableCleanupReport =
                serde_json::from_value(modal.args["report"].clone()).unwrap_or_default();
            let done_body = if report.copy_locked {
                label("settings.portableCleanup.doneCopyLocked")
            } else if report.delete_pending {
                label("settings.portableCleanup.doneDeletePending")
            } else {
                label("settings.portableCleanup.doneBody")
            };
            let badge = div()
                .size(px(40.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .border_1()
                .border_color(tinted(p.accent, 0.34, 0.44))
                .bg(tinted(p.accent, 0.12, 0.18))
                .child(icon("CheckIcon", p.accent).size(px(20.)));
            let header = div().flex().items_start().gap(px(14.)).child(badge).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(self.dialog_title(label("settings.portableCleanup.doneTitle")))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .line_height(relative(1.5))
                            .text_color(p.muted)
                            .child(done_body),
                    ),
            );
            let leftover = (!report.data_left.is_empty()).then(|| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(tinted(p.heat, 0.34, 0.44))
                    .bg(tinted(p.heat, 0.08, 0.12))
                    .child(
                        icon("WarningIcon", p.heat)
                            .size(px(14.))
                            .mt(px(2.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(12.))
                            .text_color(p.ink)
                            .child(tr!(
                                "settings.portableCleanup.doneDataLeft",
                                paths = format_leftover_paths(&report.data_left)
                            )),
                    )
            });
            let reveal_btn = self
                .btn(
                    format!("modal-{id}-reveal-quit"),
                    label("settings.portableCleanup.revealAndQuit"),
                    Some("FolderOpenIcon"),
                    Tone::Accent,
                )
                .track_focus(&self.primary_focus(id, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request(
                        crate::app_command::AppCommand::RevealPortableAndQuit,
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element();
            let quit_btn = self
                .btn(
                    format!("modal-{id}-quit"),
                    label("settings.portableCleanup.quitOnly"),
                    None,
                    Tone::Plain,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request(
                        crate::app_command::AppCommand::Quit,
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element();
            return dialog
                .child(
                    self.dialog_body(id).child(
                        div()
                            .pt(px(22.))
                            .px(px(24.))
                            .pb(px(20.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .child(header)
                            .children(leftover)
                            .children(pawnio_banner),
                    ),
                )
                .footer(
                    self.measure(id, 1).child(
                        self.dialog_footer()
                            .flex_wrap()
                            .child(wrap_anchor(reveal_btn, "portable-cleanup-reveal-quit"))
                            .child(wrap_anchor(quit_btn, "portable-cleanup-quit")),
                    ),
                );
        }

        let badge_color = if state.needs_cleanup() || state.uncertain() {
            p.heat
        } else {
            p.accent
        };
        let badge = div()
            .size(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .border_1()
            .border_color(tinted(badge_color, 0.34, 0.44))
            .bg(tinted(badge_color, 0.12, 0.18))
            .child(icon("TrashIcon", badge_color).size(px(20.)));
        let header = div().flex().items_start().gap(px(14.)).child(badge).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(self.dialog_title(label("settings.portableCleanup.dialogTitle")))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .line_height(relative(1.5))
                        .text_color(p.muted)
                        .child(label("settings.portableCleanup.dialogLead")),
                ),
        );

        let rows = [
            ("settings.taskManager.title", state.taskmgr),
            ("common.privilegedService", state.service),
            ("settings.administrator.title", state.admin),
            ("settings.startup.autostart.title", state.autostart),
        ];
        let checklist = div()
            .flex()
            .flex_col()
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(idx, (title_key, item))| {
                        let status_color = if item.needs_action() || item == ItemStatus::Unknown {
                            p.heat
                        } else if item == ItemStatus::DeletePending {
                            p.io
                        } else {
                            p.muted
                        };
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_x(px(12.))
                            .gap_y(px(2.))
                            .px(px(12.))
                            .py(px(9.))
                            .when(idx > 0, |d| d.border_t_1().border_color(p.stroke))
                            .child(
                                div()
                                    .text_size(theme::font(13.))
                                    .text_color(p.ink)
                                    .child(label(title_key)),
                            )
                            .child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(status_color)
                                    .child(label(item.label_key())),
                            )
                    }),
            );

        let delete_toggle = self.toggle(
            "portable-cleanup-delete-data",
            label("settings.portableCleanup.deleteData"),
            delete_data,
            busy,
            |this, on, _window, cx| {
                if let Some(modal) = &mut this.overlay.modal
                    && modal.kind == super::ModalKind::PortableCleanup
                {
                    modal.args["deleteData"] = json!(on);
                    cx.notify();
                }
            },
            window,
            cx,
        );
        let delete_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .text_color(p.ink)
                            .child(label("settings.portableCleanup.deleteData")),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(label("settings.portableCleanup.deleteDataHint")),
                    ),
            )
            .child(wrap_anchor(delete_toggle, "portable-cleanup-delete-data"));

        // Every status read and none on: the program file may simply go.
        let clean_exit = state.settled_clean() && !delete_data;
        let nothing_note = (clean_exit && !busy).then(|| {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("settings.portableCleanup.nothingToClean"))
        });
        let uncertain_note = (state.uncertain() && !busy).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(theme::font(12.))
                .text_color(p.ink)
                .child(icon("WarningIcon", p.heat).size(px(14.)).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label("settings.portableCleanup.uncertain")),
                )
        });
        // The replacement and the service are the computer's, not the
        // account's: say so before they go for everyone.
        let scope_note = state.affects_all_accounts().then(|| {
            div()
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(label("settings.portableCleanup.sharedScope"))
        });

        let running_note = busy.then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(theme::font(12.))
                .text_color(p.muted)
                .child(self.spinner(14., p.accent))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label("settings.portableCleanup.running")),
                )
        });

        let footer = if !clean_exit {
            // Still checking with nothing known to clean: wait for the answers.
            let run_btn = self
                .btn(
                    format!("modal-{id}-run"),
                    label("settings.portableCleanup.run"),
                    None,
                    Tone::Danger,
                )
                .min_w(px(96.))
                .inert(busy || !state.can_run(delete_data))
                .track_focus(&self.primary_focus(id, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.run_portable_cleanup(window, cx);
                }))
                .into_any_element();
            self.dialog_footer()
                .flex_wrap()
                .child(wrap_anchor(run_btn, "portable-cleanup-run"))
                .child(
                    self.btn(
                        format!("modal-{id}-cancel"),
                        label("common.cancel"),
                        None,
                        Tone::Plain,
                    )
                    .min_w(px(96.))
                    .inert(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.answer(id, false, window, cx);
                    })),
                )
        } else {
            let reveal_btn = self
                .btn(
                    format!("modal-{id}-reveal-quit"),
                    label("settings.portableCleanup.revealAndQuit"),
                    Some("FolderOpenIcon"),
                    Tone::Accent,
                )
                .track_focus(&self.primary_focus(id, cx))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.request(
                        crate::app_command::AppCommand::RevealPortableAndQuit,
                        None,
                        crate::app_command::RequestMeta::default(),
                        window,
                        cx,
                    );
                }))
                .into_any_element();
            self.dialog_footer()
                .flex_wrap()
                .child(wrap_anchor(reveal_btn, "portable-cleanup-reveal-quit"))
                .child(
                    self.btn(
                        format!("modal-{id}-close"),
                        label("common.close"),
                        None,
                        Tone::Plain,
                    )
                    .min_w(px(96.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.answer(id, false, window, cx);
                    })),
                )
        };

        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(header)
                        .child(checklist)
                        .children(scope_note)
                        .children(pawnio_banner)
                        .child(delete_row)
                        .children(nothing_note)
                        .children(uncertain_note)
                        .children(running_note)
                        .when_some(modal.error.clone(), |d, error| {
                            d.child(
                                div()
                                    .text_size(theme::font(12.))
                                    .text_color(p.danger)
                                    .child(error),
                            )
                        }),
                ),
            )
            .footer(self.measure(id, 1).child(footer))
    }
}

#[cfg(test)]
mod tests {
    use super::{ItemStatus, PortableIntegrationState};
    use argus_service::ServiceState;
    use argus_service::taskmgr::TaskmgrState;

    #[test]
    fn clean_portable_state_needs_no_cleanup() {
        let state = PortableIntegrationState::inspect(
            Some(Some(TaskmgrState::Disabled)),
            Some(Some(ServiceState::NotInstalled)),
            Some(Some(false)),
            false,
            false,
        );
        assert!(!state.needs_cleanup());
        assert!(state.settled_clean());
        assert!(!state.can_run(false));
        assert!(state.can_run(true));
        assert!(!state.affects_all_accounts());
        assert!(state.active_title_keys().is_empty());
        assert_eq!(state.taskmgr, ItemStatus::NotEnabled);
        assert_eq!(state.service, ItemStatus::NotEnabled);
        assert_eq!(state.admin, ItemStatus::NotEnabled);
        assert_eq!(state.autostart, ItemStatus::NotEnabled);
    }

    #[test]
    fn statuses_still_loading_never_read_as_nothing_to_clean() {
        let state = PortableIntegrationState::inspect(
            None,
            Some(Some(ServiceState::NotInstalled)),
            None,
            false,
            false,
        );
        assert_eq!(state.taskmgr, ItemStatus::Checking);
        assert_eq!(state.admin, ItemStatus::Checking);
        assert!(!state.needs_cleanup());
        assert!(state.checking());
        assert!(!state.settled_clean());
        // Nothing known to clean yet: cleanup waits for the answers.
        assert!(!state.can_run(false));
    }

    #[test]
    fn statuses_that_could_not_be_read_call_for_cleanup() {
        for (taskmgr, service, admin) in [
            (
                Some(None),
                Some(Some(ServiceState::NotInstalled)),
                Some(Some(false)),
            ),
            (
                Some(Some(TaskmgrState::Disabled)),
                Some(None),
                Some(Some(false)),
            ),
            (
                Some(Some(TaskmgrState::Disabled)),
                Some(Some(ServiceState::NotInstalled)),
                Some(None),
            ),
        ] {
            let state = PortableIntegrationState::inspect(taskmgr, service, admin, false, false);
            assert!(state.uncertain());
            assert!(!state.checking());
            assert!(!state.settled_clean());
            assert!(state.can_run(false));
            assert!(state.active_title_keys().is_empty());
        }
    }

    #[test]
    fn active_integrations_are_reported_in_safe_cleanup_order() {
        let state = PortableIntegrationState::inspect(
            Some(Some(TaskmgrState::Enabled)),
            Some(Some(ServiceState::Running)),
            Some(Some(true)),
            true,
            true,
        );
        assert!(state.needs_cleanup());
        assert!(state.affects_all_accounts());
        assert!(state.pawnio_note);
        assert_eq!(
            state.active_title_keys(),
            vec![
                "settings.taskManager.title",
                "common.privilegedService",
                "settings.administrator.title",
                "settings.startup.autostart.title",
            ]
        );
    }

    #[test]
    fn delete_pending_service_alone_does_not_require_another_cleanup_run() {
        let state = PortableIntegrationState::inspect(
            Some(Some(TaskmgrState::Conflict)),
            Some(Some(ServiceState::DeletePending)),
            Some(Some(false)),
            false,
            false,
        );
        assert_eq!(state.service, ItemStatus::DeletePending);
        assert_eq!(state.taskmgr, ItemStatus::NotEnabled);
        assert!(!state.needs_cleanup());
        assert!(state.settled_clean());
    }

    #[test]
    fn administrator_startup_and_autostart_alone_are_the_accounts_own() {
        let state = PortableIntegrationState::inspect(
            Some(Some(TaskmgrState::Disabled)),
            Some(Some(ServiceState::NotInstalled)),
            Some(Some(true)),
            true,
            false,
        );
        assert!(state.needs_cleanup());
        assert!(!state.affects_all_accounts());
    }
}
