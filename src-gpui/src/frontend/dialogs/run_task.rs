//! The "Run new task" dialog (`kind == "task"`) and its stacked high-risk
//! confirmation modal (`kind == "taskDanger"`).

use super::*;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Field, Tone};

const IDENTITIES: [&str; 5] = [
    "standard",
    "administrator",
    "otherUser",
    "system",
    "trustedInstaller",
];

pub(super) fn identity_index(key: &str) -> usize {
    IDENTITIES.iter().position(|&k| k == key).unwrap_or(0)
}

pub(super) fn identity_label(key: &str) -> String {
    match key {
        "administrator" => label("tasks.identity.administrator"),
        "otherUser" => label("tasks.identity.otherUser"),
        "system" => label("tasks.identity.system"),
        "trustedInstaller" => label("tasks.identity.trustedInstaller"),
        _ => label("tasks.identity.standard"),
    }
}

pub(super) fn is_high_risk(identity: &str, all_privileges: bool) -> bool {
    all_privileges || matches!(identity, "system" | "trustedInstaller")
}

/// Deduplicated `DOMAIN\user` strings from the active logon sessions snapshot,
/// ordered as reported by `WTSEnumerateSessionsExW`.
pub(super) fn signed_in_accounts(sessions: &[argus_core::sessions::LogonSession]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in sessions {
        let user = entry.user.trim();
        if user.is_empty() {
            continue;
        }
        let domain = entry.domain.trim();
        let formatted = if domain.is_empty() {
            user.to_owned()
        } else {
            format!(r"{domain}\{user}")
        };
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&formatted))
        {
            out.push(formatted);
        }
    }
    out
}

impl Desktop {
    pub(super) fn init_task_forms(
        &mut self,
        args: &mut Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text(args, "identity").is_empty() {
            let initial = if boolean(args, "elevated") {
                "administrator"
            } else {
                "standard"
            };
            args["identity"] = json!(initial);
        }
        if boolean(args, "allPrivileges") && text(args, "identity") == "standard" {
            args["identity"] = json!("administrator");
        }

        self.form("value", text(args, "command"), window, cx);
        self.form("taskUser", text(args, "user"), window, cx);
        let password_value = text(args, "password").to_owned();
        if args.is_object() {
            args["password"] = Value::Null;
        }
        self.overlay.forms.insert(
            "taskPassword".into(),
            cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_masked(true, window, cx);
                if !password_value.is_empty() {
                    state.set_value(password_value, window, cx);
                }
                state
            }),
        );

        for key in ["value", "taskUser", "taskPassword"] {
            if let Some(input) = self.overlay.forms.get(key).cloned() {
                self.overlay.input_subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    |this, _, event, window, cx| match event {
                        InputEvent::Change => {
                            if let Some(modal) = this.task_modal_mut() {
                                modal.error = None;
                                modal.args["failure"] = Value::Null;
                            }
                            window.refresh();
                        }
                        InputEvent::PressEnter { .. } => this.run_task(window, cx),
                        _ => {}
                    },
                ));
            }
        }
    }

    pub(super) fn task_modal_mut(&mut self) -> Option<&mut Modal> {
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == ModalKind::Task)
        {
            return self.overlay.modal.as_mut();
        }
        self.overlay
            .below
            .iter_mut()
            .rev()
            .find(|m| m.kind == ModalKind::Task)
    }

    /// Shows a failure at the end of the "Run new task" form and scrolls it
    /// into view: another user's credentials can make the form taller than
    /// the window.
    pub(super) fn show_task_failure(&mut self, failure: Value) {
        let Some(modal) = self.task_modal_mut() else {
            return;
        };
        modal.args["failure"] = failure;
        let id = modal.id;
        self.scroll_dialog_to_end(id);
    }

    /// Validates the "Run new task" form; opens the stacked red danger modal
    /// first when `SYSTEM`, `TrustedInstaller`, or `Enable all privileges` is
    /// selected, otherwise launches immediately.
    pub(super) fn run_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.busy.contains("task") || self.overlay.busy.contains("pick") {
            return;
        }
        let command = self
            .overlay
            .forms
            .get("value")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        if !valid_task(&command) {
            if let Some(modal) = self.task_modal_mut() {
                modal.args["failure"] = json!({"kind": "invalid"});
            }
            if let Some(input) = self.overlay.forms.get("value") {
                input.update(cx, |state, cx| state.focus(window, cx));
            }
            window.refresh();
            return;
        }

        let Some((identity, all_privileges)) = self.task_modal_mut().map(|modal| {
            let mut id_key = text(&modal.args, "identity").to_owned();
            if id_key.is_empty() {
                id_key = "standard".into();
            }
            let all_priv = boolean(&modal.args, "allPrivileges");
            if all_priv && id_key == "standard" {
                id_key = "administrator".into();
                modal.args["identity"] = json!("administrator");
            }
            (id_key, all_priv)
        }) else {
            return;
        };

        if identity == "otherUser" {
            let user = self
                .overlay
                .forms
                .get("taskUser")
                .map(|v| v.read(cx).value().to_string())
                .unwrap_or_default();
            if user.trim().is_empty() || user.contains(['\0', '\r', '\n']) {
                self.show_task_failure(json!({"kind": "emptyUser"}));
                if let Some(input) = self.overlay.forms.get("taskUser") {
                    input.update(cx, |state, cx| state.focus(window, cx));
                }
                window.refresh();
                return;
            }
        }

        if is_high_risk(&identity, all_privileges) {
            let base_label = if identity == "otherUser" {
                let user = self
                    .overlay
                    .forms
                    .get("taskUser")
                    .map(|v| v.read(cx).value().trim().to_owned())
                    .unwrap_or_default();
                format!(
                    "{} ({user})",
                    label("tasks.identity.otherUser").trim_end_matches('…')
                )
            } else {
                identity_label(&identity)
            };
            let summary_identity = if all_privileges {
                tr!("tasks.danger.identityWithPrivileges", identity = base_label)
            } else {
                base_label
            };
            self.open_dialog(
                "taskDanger",
                json!({
                    "identity": identity,
                    "identitySummary": summary_identity,
                    "command": command.trim(),
                }),
                window,
                cx,
            );
            return;
        }

        self.dispatch_task_now(window, cx);
    }

    /// Confirms the high-risk warning modal: pops `"taskDanger"` synchronously
    /// so `"task"` becomes the top modal before dispatching `run_task`.
    pub(super) fn confirm_task_danger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == ModalKind::TaskDanger)
        {
            let id = self.overlay.modal.as_ref().map(|m| m.id).unwrap_or(0);
            if self
                .overlay
                .dialog_leaving
                .is_some_and(|(leaving, ..)| leaving == id)
            {
                self.overlay.dialog_leaving = None;
            }
            self.forget_dialog(id);
            let _ = self.overlay.modal.take();
            window.close_dialog(cx);
            self.overlay.modal = self.overlay.below.pop();
        }
        self.dispatch_task_now(window, cx);
    }

    fn dispatch_task_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.busy.contains("task") || self.overlay.busy.contains("pick") {
            return;
        }
        let command = self
            .overlay
            .forms
            .get("value")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        let user = self
            .overlay
            .forms
            .get("taskUser")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        let password = self
            .overlay
            .forms
            .get("taskPassword")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();

        let Some((identity_key, all_privileges, other_elevated)) =
            self.task_modal_mut().map(|modal| {
                modal.args["failure"] = Value::Null;
                let mut id_key = text(&modal.args, "identity").to_owned();
                if id_key.is_empty() {
                    id_key = "standard".into();
                }
                let all_priv = boolean(&modal.args, "allPrivileges");
                if all_priv && id_key == "standard" {
                    id_key = "administrator".into();
                    modal.args["identity"] = json!("administrator");
                }
                let other_elev = boolean(&modal.args, "otherElevated");
                (id_key, all_priv, other_elev)
            })
        else {
            return;
        };

        let identity = match identity_key.as_str() {
            "administrator" => crate::tasks::TaskIdentity::Administrator,
            "otherUser" => crate::tasks::TaskIdentity::OtherUser,
            "system" => crate::tasks::TaskIdentity::System,
            "trustedInstaller" => crate::tasks::TaskIdentity::TrustedInstaller,
            _ => crate::tasks::TaskIdentity::Standard,
        };
        let options = crate::tasks::TaskOptions {
            command: command.trim().to_owned(),
            identity,
            all_privileges,
            user: user.trim().to_owned(),
            password: password.into(),
            other_elevated,
            elevated: None,
        };

        self.overlay.busy.insert("task".into());
        self.request(
            crate::app_command::AppCommand::RunTask(options),
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
        window.refresh();
        cx.notify();
    }

    pub(super) fn task_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let busy = self.overlay.busy.contains("task");
        let pending = busy || self.overlay.busy.contains("pick");
        let danger_open = self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == ModalKind::TaskDanger);

        let raw_identity = text(&modal.args, "identity");
        let identity = if raw_identity.is_empty() {
            if boolean(&modal.args, "elevated") {
                "administrator"
            } else {
                "standard"
            }
        } else {
            raw_identity
        };
        let selected_idx = identity_index(identity);
        let all_privileges = boolean(&modal.args, "allPrivileges") && identity != "standard";
        let other_elevated = boolean(&modal.args, "otherElevated");
        let high_risk = is_high_risk(identity, all_privileges);

        let command = self
            .overlay
            .forms
            .get("value")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        let user_val = self
            .overlay
            .forms
            .get("taskUser")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        let password_revealed = boolean(&modal.args, "passwordRevealed");

        let failure = modal.args["failure"].clone();
        let failure_kind = text(&failure, "kind").to_owned();
        let shown_error = !failure_kind.is_empty() && failure_kind != "cancelled";
        let feedback = if !failure_kind.is_empty() {
            let key = format!("tasks.error.{failure_kind}");
            let message = label(&key);
            Some((
                if message == key {
                    label("tasks.error.os")
                } else {
                    message
                },
                if failure_kind == "cancelled" {
                    None
                } else {
                    super::hex_code(&failure["code"])
                },
            ))
        } else {
            None
        };

        let host_elevated = self.held.info.elevated;
        let context_hint: Option<(&str, bool)> = match identity {
            _ if high_risk => Some(("tasks.danger.hint", true)),
            "standard" if host_elevated => Some(("tasks.standardHint", false)),
            "administrator" => Some((
                if host_elevated {
                    "tasks.administratorReadyHint"
                } else {
                    "tasks.administratorHint"
                },
                false,
            )),
            "otherUser" => Some((
                if other_elevated {
                    "tasks.otherUser.elevatedHint"
                } else {
                    "tasks.otherUser.hint"
                },
                false,
            )),
            _ => None,
        };

        let identity_options = IDENTITIES
            .iter()
            .map(|&k| identity_label(k))
            .collect::<Vec<_>>();
        let identity_select = self.select(
            "task-identity",
            label("tasks.identity.label"),
            identity_options,
            Some(selected_idx),
            pending,
            move |this, index, window, cx| {
                let chosen = IDENTITIES.get(index).copied().unwrap_or("standard");
                if let Some(modal) = this.task_modal_mut() {
                    modal.args["identity"] = json!(chosen);
                    modal.args["failure"] = Value::Null;
                    if chosen == "standard" {
                        modal.args["allPrivileges"] = json!(false);
                    }
                }
                if chosen == "otherUser"
                    && let Some(user_input) = this.overlay.forms.get("taskUser")
                    && user_input.read(cx).value().is_empty()
                {
                    user_input.update(cx, |state, cx| state.focus(window, cx));
                }
                window.refresh();
                cx.notify();
            },
            cx,
        );

        let (identity_glyph, identity_glyph_color) = match identity {
            "system" | "trustedInstaller" => ("ShieldAlertIcon", p.danger),
            "administrator" => ("ShieldIcon", p.accent),
            "otherUser" => ("UsersIcon", p.accent),
            _ => ("UserIcon", p.muted),
        };

        let accounts = signed_in_accounts(self.snapshot.as_ref().map_or(&[][..], |s| &s.sessions));
        let can_run = !pending
            && valid_task(&command)
            && (identity != "otherUser" || !user_val.trim().is_empty());

        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(14.))
                                .pt(px(24.))
                                .pl(px(24.))
                                .pr(px(24. + scrollbar::SIZE))
                                .child(
                                    div()
                                        .size(px(44.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(p.stroke)
                                        .rounded(px(10.))
                                        .bg(p.layer_strong)
                                        .child(icon("RunTaskIcon", p.accent).size(px(24.))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap(px(5.))
                                        .child(self.dialog_title(modal.title.clone()))
                                        .child(
                                            div()
                                                .text_size(theme::font(12.))
                                                .line_height(relative(1.6))
                                                .text_color(p.muted)
                                                .child(modal.body.clone()),
                                        ),
                                )
                                .child(
                                    self.btn(
                                        format!("modal-{id}-x"),
                                        "",
                                        Some("DismissIcon"),
                                        Tone::Plain,
                                    )
                                    .mt(px(-8.))
                                    .mr(px(-8.))
                                    .accessibility_label(label("common.close"))
                                    .inert(pending)
                                    .on_click(cx.listener(
                                        |this, _, window, cx| this.close_overlay(window, cx),
                                    )),
                                ),
                        )
                        .child(
                            div()
                                .pt(px(20.))
                                .pl(px(24.))
                                .pr(px(24. + scrollbar::SIZE))
                                .pb(px(12.))
                                .flex()
                                .flex_col()
                                .gap(px(16.))
                                // 1. Command row
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .font_weight(theme::LABEL_WEIGHT)
                                                .child(label("tasks.command")),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.))
                                                .child(div().flex_1().min_w_0().when_some(
                                                    self.overlay.forms.get("value"),
                                                    |d, input| {
                                                        d.child(
                                                            self.text_field(
                                                                input,
                                                                widgets::input(input)
                                                                    .font_family(theme::mono_font())
                                                                    .readonly(pending),
                                                                Field::Boxed,
                                                                label("tasks.placeholder").into(),
                                                                !pending,
                                                                window,
                                                                cx,
                                                            ),
                                                        )
                                                    },
                                                ))
                                                .child(
                                                    self.btn(
                                                        format!("modal-{id}-browse"),
                                                        label("tasks.browse"),
                                                        Some("FolderIcon"),
                                                        Tone::Plain,
                                                    )
                                                    .flex_shrink_0()
                                                    .inert(pending)
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        if this.options.fixture.is_some() {
                                                            return;
                                                        }
                                                        this.overlay.busy.insert("pick".into());
                                                        this.request(
                                                            crate::app_command::AppCommand::PickPath {
                                                                folder: false,
                                                                task: Some(true),
                                                            },
                                                            None,
                                                            crate::app_command::RequestMeta::default(),
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                                ),
                                        ),
                                )
                                // 2. Identity selector row
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .font_weight(theme::LABEL_WEIGHT)
                                                .child(label("tasks.identity.label")),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.))
                                                .child(identity_select)
                                                .child(
                                                    icon(identity_glyph, identity_glyph_color)
                                                        .size(px(16.)),
                                                ),
                                        ),
                                )
                                // 3. Expandable "Other user..." credential section
                                .when(identity == "otherUser", |d| {
                                    d.child(self.other_user_panel(
                                        id,
                                        other_elevated,
                                        password_revealed,
                                        &accounts,
                                        pending,
                                        window,
                                        cx,
                                    ))
                                })
                                // 4. Enable all privileges checkbox
                                .child(self.all_privileges_toggle(id, all_privileges, pending, cx))
                                // 5. Contextual hint / error strip
                                .child(
                                    div()
                                        .min_h(px(36.))
                                        .text_size(theme::font(12.))
                                        .line_height(relative(1.5))
                                        .flex()
                                        .flex_col()
                                        .when_some(feedback, |d, (message, code)| {
                                            d.text_color(if shown_error {
                                                p.danger
                                            } else {
                                                p.muted
                                            })
                                            .child(message)
                                            .when_some(code, |d, code| {
                                                d.child(
                                                    div().text_size(theme::font(11.)).child(code),
                                                )
                                            })
                                        })
                                        .when(failure_kind.is_empty() && busy, |d| {
                                            d.text_color(p.muted).child(label("tasks.waiting"))
                                        })
                                        .when(failure_kind.is_empty() && !busy, |d| {
                                            d.when_some(context_hint, |d, (hint_key, warn_tint)| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .items_start()
                                                        .gap(px(6.))
                                                        .text_color(if warn_tint {
                                                            p.danger
                                                        } else {
                                                            p.muted
                                                        })
                                                        .when(warn_tint, |row| {
                                                            row.child(
                                                                icon("WarningIcon", p.danger)
                                                                    .size(px(14.))
                                                                    .mt(px(2.))
                                                                    .flex_shrink_0(),
                                                            )
                                                        })
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .child(label(hint_key)),
                                                        ),
                                                )
                                            })
                                        }),
                                ),
                        )
                        .when(danger_open, |d| {
                            d.child(div().absolute().inset_0().occlude().bg(hsla(
                                0.,
                                0.72,
                                if p.dark { 0.09 } else { 0.16 },
                                if p.dark { 0.56 } else { 0.34 },
                            )))
                        }),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    div()
                        .relative()
                        .child(
                            self.dialog_footer()
                                .pr(px(24. + scrollbar::SIZE))
                                .child(
                                    self.btn(
                                        format!("modal-{id}-cancel"),
                                        label("common.cancel"),
                                        None,
                                        Tone::Plain,
                                    )
                                    .min_w(px(96.))
                                    .inert(pending)
                                    .child(layout::anchor_probe(
                                        "task-cancel",
                                        self.nav.anchors.clone(),
                                    ))
                                    .on_click(cx.listener(
                                        |this, _, window, cx| this.close_overlay(window, cx),
                                    )),
                                )
                                .child(
                                    self.btn(
                                        format!("modal-{id}-run"),
                                        label(if busy { "tasks.running" } else { "tasks.run" }),
                                        None,
                                        Tone::Accent,
                                    )
                                    .min_w(px(96.))
                                    .track_focus(&self.primary_focus(id, cx))
                                    .inert(!can_run)
                                    .child(layout::anchor_probe(
                                        "task-run",
                                        self.nav.anchors.clone(),
                                    ))
                                    .on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.run_task(window, cx)
                                        }),
                                    ),
                                ),
                        )
                        .when(danger_open, |d| {
                            d.child(div().absolute().inset_0().rounded_b(px(8.)).occlude().bg(
                                hsla(
                                    0.,
                                    0.72,
                                    if p.dark { 0.09 } else { 0.16 },
                                    if p.dark { 0.56 } else { 0.34 },
                                ),
                            ))
                        }),
                ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn other_user_panel(
        &self,
        id: u64,
        other_elevated: bool,
        password_revealed: bool,
        accounts: &[String],
        pending: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.nav.palette;
        let accounts_list = accounts.to_vec();
        let has_accounts = !accounts_list.is_empty();

        div()
            .p(px(14.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .flex()
            .flex_col()
            .gap(px(12.))
            // User name row
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("tasks.otherUser.user")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().when_some(
                                self.overlay.forms.get("taskUser"),
                                |d, input| {
                                    d.child(self.text_field(
                                        input,
                                        widgets::input(input).readonly(pending),
                                        Field::Boxed,
                                        label("tasks.otherUser.userPlaceholder").into(),
                                        !pending,
                                        window,
                                        cx,
                                    ))
                                },
                            ))
                            .when(has_accounts, |d| {
                                let pick_tip = label("tasks.otherUser.pickSession");
                                d.child(
                                    self.btn("task-user-pick", "", Some("UsersIcon"), Tone::Plain)
                                        .accessibility_label(pick_tip.clone())
                                        .tooltip(move |window, cx| {
                                            widgets::tooltip(pick_tip.clone(), window, cx)
                                        })
                                        .inert(pending)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            if this
                                                .overlay
                                                .select
                                                .as_ref()
                                                .is_some_and(|s| s.id == "task-user-pick")
                                            {
                                                this.close_select();
                                            } else {
                                                let current = this
                                                    .overlay
                                                    .forms
                                                    .get("taskUser")
                                                    .map(|f| f.read(cx).value().to_string())
                                                    .unwrap_or_default();
                                                let selected =
                                                    accounts_list.iter().position(|acct| {
                                                        acct.eq_ignore_ascii_case(current.trim())
                                                    });
                                                let opts = accounts_list.clone();
                                                this.open_select(
                                                    "task-user-pick",
                                                    opts.clone(),
                                                    selected,
                                                    selected,
                                                    Rc::new(move |this, index, window, cx| {
                                                        if let Some(chosen) = opts.get(index)
                                                            && let Some(input) =
                                                                this.overlay.forms.get("taskUser")
                                                        {
                                                            let val = chosen.clone();
                                                            input.update(cx, |state, cx| {
                                                                state.set_value(val, window, cx);
                                                            });
                                                            if let Some(pwd) = this
                                                                .overlay
                                                                .forms
                                                                .get("taskPassword")
                                                            {
                                                                pwd.update(cx, |state, cx| {
                                                                    state.focus(window, cx);
                                                                });
                                                            }
                                                        }
                                                        if let Some(modal) = this.task_modal_mut() {
                                                            modal.args["failure"] = Value::Null;
                                                        }
                                                        window.refresh();
                                                        cx.notify();
                                                    }),
                                                );
                                            }
                                            window.refresh();
                                            cx.notify();
                                        })),
                                )
                            }),
                    ),
            )
            // Password row
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(label("tasks.otherUser.password")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().min_w_0().when_some(
                                self.overlay.forms.get("taskPassword"),
                                |d, input| {
                                    d.child(self.text_field(
                                        input,
                                        widgets::input(input).readonly(pending),
                                        Field::Boxed,
                                        label("tasks.otherUser.passwordPlaceholder").into(),
                                        !pending,
                                        window,
                                        cx,
                                    ))
                                },
                            ))
                            .child({
                                let reveal_tip = label(if password_revealed {
                                    "tasks.otherUser.hidePassword"
                                } else {
                                    "tasks.otherUser.showPassword"
                                });
                                self.btn(
                                    "task-password-reveal",
                                    "",
                                    Some(if password_revealed {
                                        "EyeOffIcon"
                                    } else {
                                        "EyeIcon"
                                    }),
                                    Tone::Plain,
                                )
                                .accessibility_label(reveal_tip.clone())
                                .tooltip(move |window, cx| {
                                    widgets::tooltip(reveal_tip.clone(), window, cx)
                                })
                                .inert(pending)
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let next = !this
                                            .task_modal_mut()
                                            .is_some_and(|m| boolean(&m.args, "passwordRevealed"));
                                        if let Some(modal) = this.task_modal_mut() {
                                            modal.args["passwordRevealed"] = json!(next);
                                        }
                                        if let Some(pwd) =
                                            this.overlay.forms.get("taskPassword").cloned()
                                        {
                                            pwd.update(cx, |state, cx| {
                                                state.set_masked(!next, window, cx);
                                            });
                                        }
                                        window.refresh();
                                        cx.notify();
                                    },
                                ))
                            }),
                    ),
            )
            // Run as administrator for other user
            .child(
                div()
                    .id(("task-other-elevated", id))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .child(layout::anchor_probe(
                        "task-other-elevated",
                        self.nav.anchors.clone(),
                    ))
                    .when(!pending, |d| {
                        d.on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(modal) = this.task_modal_mut() {
                                let on = !boolean(&modal.args, "otherElevated");
                                modal.args["otherElevated"] = json!(on);
                                modal.args["failure"] = Value::Null;
                            }
                            window.refresh();
                            cx.notify();
                        }))
                    })
                    .child(checkbox_box(other_elevated, p))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(label("tasks.administrator"))
                            .child(icon("ShieldIcon", p.muted).size(px(14.))),
                    ),
            )
    }

    fn all_privileges_toggle(
        &self,
        id: u64,
        all_privileges: bool,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.nav.palette;
        div()
            .id(("task-all-privileges", id))
            .relative()
            .flex()
            .items_start()
            .gap(px(10.))
            .cursor_pointer()
            .child(layout::anchor_probe(
                "task-all-privileges",
                self.nav.anchors.clone(),
            ))
            .when(!pending, |d| {
                d.on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(modal) = this.task_modal_mut() {
                        let next = !boolean(&modal.args, "allPrivileges");
                        modal.args["allPrivileges"] = json!(next);
                        if next && text(&modal.args, "identity") == "standard" {
                            modal.args["identity"] = json!("administrator");
                        }
                        modal.args["failure"] = Value::Null;
                    }
                    window.refresh();
                    cx.notify();
                }))
            })
            .child(checkbox_box(all_privileges, p).mt(px(2.)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(label("tasks.allPrivileges"))
                            .child(
                                icon(
                                    "ShieldAlertIcon",
                                    if all_privileges { p.danger } else { p.muted },
                                )
                                .size(px(14.)),
                            ),
                    )
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(theme::font(12.))
                            .line_height(relative(1.5))
                            .text_color(p.muted)
                            .child(label("tasks.allPrivilegesHint")),
                    ),
            )
    }

    /// The red danger confirmation overlay stacked above the "Run new task"
    /// dialog for `SYSTEM`, `TrustedInstaller`, or `Enable all privileges`.
    pub(super) fn task_danger_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let identity_summary = text(&modal.args, "identitySummary").to_owned();
        let command_summary = text(&modal.args, "command").to_owned();

        let header_bg = p.danger.opacity(if p.dark { 0.16 } else { 0.10 });
        let header_border = p.danger.opacity(if p.dark { 0.34 } else { 0.26 });
        let badge_bg = p.danger.opacity(if p.dark { 0.24 } else { 0.15 });
        let rules_bg = p.danger.opacity(if p.dark { 0.09 } else { 0.05 });
        let rules_border = p.danger.opacity(if p.dark { 0.30 } else { 0.24 });

        let rules = [
            ("1.", label("tasks.danger.rule1")),
            ("2.", label("tasks.danger.rule2")),
            ("3.", label("tasks.danger.rule3")),
        ];

        dialog
            .border_color(p.danger.opacity(if p.dark { 0.65 } else { 0.52 }))
            .child(
                self.dialog_body(id).child(
                    div()
                        .flex()
                        .flex_col()
                        // Crimson warning banner header
                        .child(
                            div()
                                .px(px(24.))
                                .py(px(18.))
                                .rounded_t(px(8.))
                                .bg(header_bg)
                                .border_b_1()
                                .border_color(header_border)
                                .flex()
                                .items_center()
                                .gap(px(14.))
                                .child(
                                    div()
                                        .size(px(40.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(9.))
                                        .border_1()
                                        .border_color(p.danger.opacity(0.45))
                                        .bg(badge_bg)
                                        .child(icon("ShieldAlertIcon", p.danger).size(px(22.))),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_family(theme::display_font())
                                        .text_size(theme::font(19.))
                                        .font_weight(theme::LABEL_WEIGHT)
                                        .text_color(p.danger)
                                        .child(modal.title.clone()),
                                ),
                        )
                        // Lecture + target summary
                        .child(
                            div()
                                .px(px(24.))
                                .pt(px(18.))
                                .pb(px(20.))
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .child(
                                    div()
                                        .text_size(theme::font(13.))
                                        .line_height(relative(1.6))
                                        .text_color(p.ink)
                                        .child(label("tasks.danger.intro")),
                                )
                                .child(
                                    div()
                                        .p(px(12.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(rules_border)
                                        .bg(rules_bg)
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .children(rules.into_iter().map(|(num, rule)| {
                                            div()
                                                .flex()
                                                .items_start()
                                                .gap(px(8.))
                                                .line_height(relative(1.5))
                                                .child(
                                                    div()
                                                        .font_family(theme::mono_font())
                                                        .font_weight(theme::LABEL_WEIGHT)
                                                        .text_color(p.danger)
                                                        .flex_shrink_0()
                                                        .child(num),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_color(p.ink)
                                                        .child(rule),
                                                )
                                        })),
                                )
                                .child(
                                    div()
                                        .p(px(12.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(p.stroke)
                                        .bg(p.layer)
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_baseline()
                                                .gap(px(10.))
                                                .text_size(theme::font(12.))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_color(p.muted)
                                                        .child(label("tasks.identity.label")),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .font_weight(theme::LABEL_WEIGHT)
                                                        .text_color(p.danger)
                                                        .child(identity_summary),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_baseline()
                                                .gap(px(10.))
                                                .text_size(theme::font(12.))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_color(p.muted)
                                                        .child(label("tasks.command")),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .font_family(theme::mono_font())
                                                        .text_color(p.ink)
                                                        .child(command_summary),
                                                ),
                                        ),
                                ),
                        ),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                format!("modal-{id}-cancel"),
                                label("common.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            // The warning opens with Cancel focused: a held
                            // Enter that opened it repeats into the focused
                            // button, and must not confirm the warning too.
                            .track_focus(&self.primary_focus(id, cx))
                            .child(layout::anchor_probe(
                                "task-danger-cancel",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                            ),
                        )
                        .child(
                            self.btn(
                                format!("modal-{id}-confirm"),
                                label("tasks.danger.confirm"),
                                None,
                                Tone::Danger,
                            )
                            .min_w(px(124.))
                            .child(layout::anchor_probe(
                                "task-danger-confirm",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(
                                |this, _, window, cx| this.confirm_task_danger(window, cx),
                            )),
                        ),
                ),
            )
    }
}

fn checkbox_box(checked: bool, p: theme::Palette) -> Div {
    let mac = theme::mac();
    div()
        .size(px(if mac { 16. } else { 17. }))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if mac { 3. } else { 4. }))
        .border_1()
        .border_color(if checked { p.accent } else { p.muted })
        .bg(if checked {
            p.accent
        } else {
            p.background.opacity(0.)
        })
        .when(checked, |d| {
            d.child(icon("CheckIcon", p.on_accent).size(px(if mac { 10. } else { 12. })))
        })
}

#[cfg(test)]
mod tests {
    use super::{identity_index, is_high_risk, signed_in_accounts};
    use serde_json::json;

    #[test]
    fn high_risk_predicate_matches_system_trusted_installer_and_all_privileges() {
        assert!(!is_high_risk("standard", false));
        assert!(!is_high_risk("administrator", false));
        assert!(!is_high_risk("otherUser", false));
        assert!(is_high_risk("system", false));
        assert!(is_high_risk("trustedInstaller", false));
        assert!(is_high_risk("administrator", true));
        assert!(is_high_risk("otherUser", true));
    }

    #[test]
    fn identity_indices_fall_back_to_standard() {
        assert_eq!(identity_index("standard"), 0);
        assert_eq!(identity_index("administrator"), 1);
        assert_eq!(identity_index("otherUser"), 2);
        assert_eq!(identity_index("system"), 3);
        assert_eq!(identity_index("trustedInstaller"), 4);
        assert_eq!(identity_index("unknown"), 0);
    }

    #[test]
    fn signed_in_accounts_formats_and_deduplicates_sessions_case_insensitively() {
        let sessions: Vec<argus_core::sessions::LogonSession> = serde_json::from_value(json!([
            {"id": 1, "user": "Alice", "domain": "CONTOSO"},
            {"id": 2, "user": "alice", "domain": "contoso"},
            {"id": 3, "user": "Operator", "domain": "WORKSTATION"},
            {"id": 4, "user": "LocalOnly", "domain": ""},
            {"id": 5, "user": "  ", "domain": "CONTOSO"}
        ]))
        .unwrap();
        assert_eq!(
            signed_in_accounts(&sessions),
            [r"CONTOSO\Alice", r"WORKSTATION\Operator", "LocalOnly"]
        );
    }
}
