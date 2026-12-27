//! Independent rule management; never edits Settings::rules or RuleEngine.
use super::*;
use crate::app_command::{AppCommand, AppReply, HostActionError, PendingCommand, RequestMeta};
use argus_core::handle_close::{Request as CloseRequest, Status};
use argus_core::handle_rules::{Edit, Report, Rule, State};
use gpui_kit::component::dialog::Dialog;
use widgets::Tone;

fn rule_id() -> String {
    format!(
        "handle-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}

// A complete selection can describe an inactive rule without granting access
// to the current handle. Never use this path for a stale or conflicting reply.
fn disabled_selection(args: &Value) -> Option<Rule> {
    let row: CloseRequest = serde_json::from_value(args["request"].clone()).ok()?;
    if !row.valid() || !row.supported() {
        return None;
    }
    let rule = Rule {
        id: rule_id(),
        image: args["selectedImage"].as_str()?.to_owned(),
        object_type: row.object_type,
        name: row.name,
        enabled: false,
    };
    rule.valid().then_some(rule)
}

fn state_key(state: &State) -> &'static str {
    match state {
        State::PublishedUnavailable => "details.inspector.handleRules.publishedUnavailable",
        State::Disabled => "common.disabled",
        State::Closed => "details.inspector.handleRules.closed",
        State::Waiting => "details.inspector.handleRules.waiting",
        State::ObjectMissing => "details.inspector.handleRules.missing",
        State::Ambiguous => "details.inspector.handleRules.ambiguous",
        State::Unknown => "details.inspector.handleRules.blocked",
        State::Pending => "details.inspector.loading",
        _ => "details.inspector.handleRules.refused",
    }
}
impl Desktop {
    pub(in crate::frontend) fn read_handle_rules(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(
            AppCommand::HandleRules,
            Some(Answer::HandleRules),
            RequestMeta::default(),
            window,
            cx,
        );
    }
    pub(in crate::frontend) fn tick_handle_rules(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The enable prompt owns the next edit. Do not start a competing
        // read under it, or under an editor that has its own revision.
        if self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == ModalKind::HandleRules)
            && !self.awaits(&Answer::HandleRules)
            && self
                .overlay
                .handle_rules_polled
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(2))
        {
            self.overlay.handle_rules_polled = Some(Instant::now());
            self.read_handle_rules(window, cx);
        }
    }
    pub(in crate::frontend) fn init_handle_rule(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .clone()
            .filter(|m| m.kind == ModalKind::HandleRule)
        else {
            return;
        };
        self.read_handle_rules(window, cx);
        if let Some(report) = &self.held.handle_rules
            && let Some(current) = self.overlay.modal.as_mut()
        {
            current.args["revision"] = json!(report.revision);
        }
        if let Some(row) = modal.args.get("request") {
            self.held.forget(&Answer::HandleRuleDraft);
            let Some(current) = self.overlay.modal.as_mut().filter(|m| m.id == modal.id) else {
                return;
            };
            current.args["selectionRule"] = Value::Null;
            current.args["snapshotOnly"] = json!(false);
            current.error = None;
            let Ok(request) = serde_json::from_value::<CloseRequest>(row.clone()) else {
                current.error = Some(label("details.inspector.stale"));
                return;
            };
            if !request.valid()
                || !request.supported()
                || !request.name.starts_with('\\')
                || request.name.len() < 2
            {
                current.error = Some(label("details.inspector.handleRules.noScope"));
                return;
            }
            self.request(
                AppCommand::DraftHandleRule(request),
                Some(Answer::HandleRuleDraft),
                RequestMeta {
                    inspector_opening: Some(modal.id),
                    ..Default::default()
                },
                window,
                cx,
            );
        } else {
            let rule =
                serde_json::from_value::<Rule>(modal.args["rule"].clone()).unwrap_or_else(|_| {
                    Rule {
                        id: rule_id(),
                        image: String::new(),
                        object_type: "Event".into(),
                        name: String::new(),
                        enabled: false,
                    }
                });
            self.set_handle_rule_fields(&rule, window, cx);
        }
    }
    fn set_handle_rule_fields(&mut self, rule: &Rule, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.overlay.modal.as_mut() {
            modal.args["rule"] = json!(rule);
        }
        for (key, value) in [
            ("handleRuleImage", &rule.image),
            ("handleRuleType", &rule.object_type),
            ("handleRuleName", &rule.name),
        ] {
            self.form(key, value, window, cx);
        }
    }
    pub(in crate::frontend) fn finish_handle_rule_draft(
        &mut self,
        opening: Option<u64>,
        result: &Result<AppReply, HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .overlay
            .modal
            .as_ref()
            .is_some_and(|m| m.kind == ModalKind::HandleRule && Some(m.id) == opening)
        {
            if self
                .overlay
                .modal
                .as_ref()
                .is_some_and(|m| m.kind == ModalKind::HandleRule && m.args.get("request").is_some())
            {
                self.init_handle_rule(window, cx);
            }
            return;
        }
        let modal = self.overlay.modal.as_mut().expect("owned dialog");
        let args = &mut modal.args;
        args["selectionRule"] = Value::Null;
        args["snapshotOnly"] = json!(false);
        let row = &args["request"];
        match result {
            Ok(AppReply::HandleRuleDraft(draft))
                if draft.error.is_none()
                    && let Some(rule) = &draft.rule
                    && rule.valid()
                    && row["object_type"] == rule.object_type
                    && row["name"] == rule.name
                    && args["selectedImage"]
                        .as_str()
                        .is_none_or(|path| path == rule.image) =>
            {
                self.held.handle_rule_draft = Some(draft.clone());
                args["selectionRule"] = json!(rule);
                modal.error = None;
            }
            Ok(AppReply::HandleRuleDraft(draft))
                if draft.rule.is_none()
                    && matches!(
                        draft.error,
                        Some(Status::StandardOnly | Status::AccessDenied | Status::Protected)
                    )
                    && let Some(rule) = disabled_selection(args) =>
            {
                args["selectionRule"] = json!(rule);
                args["snapshotOnly"] = json!(true);
                modal.error = None;
            }
            _ => {
                let status = match result {
                    Ok(AppReply::HandleRuleDraft(draft)) => draft.error.unwrap_or(Status::Changed),
                    _ => Status::Unavailable,
                };
                modal.error = Some(label(match status {
                    Status::Changed | Status::Gone => "details.inspector.stale",
                    Status::Unsupported => "details.inspector.handleRules.noScope",
                    Status::StandardOnly => "details.inspector.closeHandle.workerUnavailable",
                    Status::AccessDenied | Status::Protected => {
                        "details.inspector.closeHandle.accessRestricted"
                    }
                    _ => "details.inspector.handleRules.refused",
                }));
            }
        }
        window.refresh();
        cx.notify();
    }
    pub(in crate::frontend) fn finish_handle_rules(
        &mut self,
        command: &PendingCommand,
        opening: Option<u64>,
        result: &Result<AppReply, HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let report = match result {
            Ok(AppReply::HandleRules(report)) => report.clone(),
            _ => Report {
                error: Some(State::Unavailable),
                ..Default::default()
            },
        };
        let failure = report.error.as_ref().map(|e| label(state_key(e)));
        let editing = matches!(command, PendingCommand::Unit("edit_handle_rule"));
        if let Some(editor) = self
            .overlay
            .modal
            .iter_mut()
            .chain(&mut self.overlay.below)
            .find(|m| m.kind == ModalKind::HandleRule)
            && (!editing || Some(editor.id) != opening || report.error == Some(State::Conflict))
        {
            // Rebase only a new draft or an unchanged original. Never let a
            // late response overwrite a concurrent edit or resurrect a deletion.
            if report.error.is_none() || report.error == Some(State::Conflict) {
                let unchanged = editor
                    .args
                    .get("original")
                    .is_none_or(|original| report.rules.iter().any(|r| json!(r) == *original));
                if unchanged {
                    editor.args["revision"] = json!(report.revision);
                } else {
                    editor.args["revision"] = Value::Null;
                    editor.error = Some(label("details.inspector.stale"));
                }
            } else {
                editor.args["revision"] = Value::Null;
                editor.error = failure.clone();
            }
        }
        self.held.handle_rules = Some(report);
        if editing {
            if let Some(message) = failure {
                if let Some(modal) = self
                    .overlay
                    .modal
                    .iter_mut()
                    .chain(&mut self.overlay.below)
                    .find(|m| Some(m.id) == opening && m.kind == ModalKind::HandleRule)
                {
                    modal.error = Some(message);
                }
            } else if self
                .overlay
                .modal
                .as_ref()
                .is_some_and(|m| m.kind == ModalKind::HandleRule && Some(m.id) == opening)
            {
                self.close_overlay(window, cx);
            }
        }
        self.notify_rules(cx);
        window.refresh();
        cx.notify();
    }
    fn change_handle_rule(
        &mut self,
        revision: u64,
        edit: Edit,
        opening: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaits(&Answer::HandleRules) {
            return;
        }
        self.request(
            AppCommand::EditHandleRule { revision, edit },
            Some(Answer::HandleRules),
            RequestMeta {
                inspector_opening: opening,
                ..Default::default()
            },
            window,
            cx,
        );
    }
    pub(in crate::frontend) fn save_handle_rule(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.awaits(&Answer::HandleRules)
            || self.awaits(&Answer::HandleRuleDraft)
            || self.overlay.dialog_leaving.is_some()
            || self
                .held
                .handle_rules
                .as_ref()
                .is_some_and(|r| r.error == Some(State::PublishedUnavailable))
        {
            return;
        }
        let Some(modal) = self
            .overlay
            .modal
            .clone()
            .filter(|m| m.kind == ModalKind::HandleRule)
        else {
            return;
        };
        let selected = modal.args.get("request").is_some();
        let key = if selected { "selectionRule" } else { "rule" };
        let Ok(mut rule) = serde_json::from_value::<Rule>(modal.args[key].clone()) else {
            return;
        };
        // Row-based dialogs never read text fields (including stale manager forms).
        if !selected {
            for (field, key) in [
                (&mut rule.image, "handleRuleImage"),
                (&mut rule.object_type, "handleRuleType"),
                (&mut rule.name, "handleRuleName"),
            ] {
                *field = self
                    .overlay
                    .forms
                    .get(key)
                    .map(|v| v.read(cx).value().to_string())
                    .unwrap_or_default();
            }
        }
        rule.enabled = false;
        if !rule.valid() {
            if let Some(m) = self.overlay.modal.as_mut() {
                m.error = Some(label("details.inspector.handleRules.invalid"));
            }
            cx.notify();
            return;
        }
        let Some(revision) = modal.args["revision"].as_u64() else {
            return;
        };
        self.change_handle_rule(revision, Edit::Put(rule), Some(modal.id), window, cx);
    }
    pub(in crate::frontend::dialogs) fn handle_rule_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let selection = modal.args.get("request");
        let missing_scope = selection.is_some() && modal.args["selectionRule"].is_null();
        let busy = self.awaits(&Answer::HandleRules) || self.awaits(&Answer::HandleRuleDraft);
        let mut content = div()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.dialog_title(label("details.inspector.handleRules.add")))
            .child(label("details.inspector.handleRules.intro"));
        if let Some(row) = selection {
            let image = modal.args["selectionRule"]["image"]
                .as_str()
                .or_else(|| modal.args["selectedImage"].as_str());
            for (title, value) in [
                ("details.inspector.handleRules.image", image),
                ("details.inspector.type", row["object_type"].as_str()),
                ("details.inspector.name", row["name"].as_str()),
            ] {
                content = content.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .min_w_0()
                        .child(div().text_color(self.nav.palette.muted).child(label(title)))
                        .child(div().whitespace_normal().child(super::close::visible(
                            value.filter(|s| !s.is_empty()).unwrap_or("—"),
                        ))),
                );
            }
            if boolean(&modal.args, "snapshotOnly") {
                content = content.child(
                    div()
                        .text_color(self.nav.palette.muted)
                        .child(label("details.inspector.handleRules.saveDisabled")),
                );
            } else if missing_scope && modal.error.is_none() {
                content = content.child(label("details.inspector.loading"));
            }
        } else {
            for (key, title) in [
                ("handleRuleImage", "details.inspector.handleRules.image"),
                ("handleRuleType", "details.inspector.type"),
                ("handleRuleName", "details.inspector.name"),
            ] {
                if let Some(field) = self.overlay.forms.get(key) {
                    content = content
                        .child(div().text_color(self.nav.palette.muted).child(label(title)))
                        .child(
                            self.text_field(
                                field,
                                widgets::input(field),
                                label(title).into(),
                                true,
                                window,
                                cx,
                            )
                            .child(layout::anchor_probe(key, self.nav.anchors.clone())),
                        );
                }
            }
        }
        content = content.when_some(modal.error.clone(), |d, error| {
            d.child(div().text_color(self.nav.palette.danger).child(error))
        });
        dialog
            .child(self.dialog_body(modal.id).child(content))
            .footer(
                self.measure(modal.id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                "handle-rule-save",
                                label("common.marks.save"),
                                None,
                                Tone::Accent,
                            )
                            .disabled(
                                busy || missing_scope
                                    || modal.args["revision"].as_u64().is_none()
                                    || self.held.handle_rules.as_ref().is_some_and(|r| {
                                        r.error == Some(State::PublishedUnavailable)
                                    }),
                            )
                            .track_focus(&self.primary_focus(modal.id, cx))
                            .child(layout::anchor_probe(
                                "handle-rule-save",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.save_handle_rule(window, cx)
                                }),
                            ),
                        )
                        .child(
                            self.btn(
                                format!("modal-{}-close", modal.id),
                                label("common.close"),
                                None,
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                            ),
                        ),
                ),
            )
    }
    pub(in crate::frontend::dialogs) fn handle_rules_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let report = self.held.handle_rules.clone().unwrap_or_default();
        let busy =
            self.awaits(&Answer::HandleRules) || report.error == Some(State::PublishedUnavailable);
        let mut body = div()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.dialog_title(label("details.inspector.handleRules.title")))
            .child(label("details.inspector.handleRules.intro"));
        if let Some(error) = &report.error {
            body = body.child(div().text_color(p.danger).child(label(state_key(error))));
        }
        for (i, rule) in report.rules.iter().enumerate() {
            let revision = report.revision;
            let mut enabled = rule.clone();
            enabled.enabled = !rule.enabled;
            let edited = rule.clone();
            let deleted = rule.id.clone();
            let opening = modal.id;
            let stats = report.executions.get(&rule.id).cloned().unwrap_or_default();
            let status = if rule.enabled {
                stats.state.clone()
            } else {
                State::Disabled
            };
            let status_label = if matches!(status, State::Refused | State::Unavailable)
                && let Some(attempt) = &stats.last_attempt
            {
                label(&format!(
                    "details.inspector.closeHandle.{}",
                    super::close::result_key(attempt.status)
                ))
            } else {
                label(state_key(&status))
            };
            body = body.child(
                div()
                    .p(px(12.))
                    .border_1()
                    .border_color(p.stroke)
                    .rounded(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(super::close::visible(&rule.image))
                    .child(format!(
                        "{} · {}",
                        rule.object_type,
                        super::close::visible(&rule.name)
                    ))
                    .child(
                        div()
                            .when(status == State::Unknown, |d| d.text_color(p.danger))
                            .child(format!(
                                "{} · {}: {} · PID: {} · {} · {}",
                                status_label,
                                label("details.inspector.handleRules.closed"),
                                stats.closed,
                                stats
                                    .last_pid
                                    .map(|p| p.to_string())
                                    .unwrap_or_else(|| label("format.missing")),
                                stats
                                    .last_value
                                    .map(|v| format!("0x{v:X}"))
                                    .unwrap_or_else(|| label("format.missing")),
                                stats
                                    .last_time
                                    .map(|t| pages::date_time(t as f64 * 1000.))
                                    .unwrap_or_else(|| label("format.missing"))
                            )),
                    )
                    .when(
                        status != State::Unknown
                            && stats.outcome == Some(argus_core::handle_close::Status::Unknown),
                        |d| {
                            d.child(
                                div()
                                    .text_color(p.danger)
                                    .child(label("details.inspector.handleRules.blocked")),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                self.btn(
                                    format!("handle-rule-toggle-{i}"),
                                    label(if rule.enabled {
                                        "common.disable"
                                    } else {
                                        "common.enable"
                                    }),
                                    None,
                                    Tone::Plain,
                                )
                                .disabled(busy)
                                .child(layout::anchor_probe(
                                    format!("handle-rule-toggle-{i}"),
                                    self.nav.anchors.clone(),
                                ))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if this.awaits(&Answer::HandleRules) {
                                            return;
                                        }
                                        if enabled.enabled {
                                            let rule = enabled.clone();
                                            let body = format!(
                                                "{}\n{}\n{}\n{}",
                                                super::close::visible(&rule.image),
                                                rule.object_type,
                                                super::close::visible(&rule.name),
                                                label("details.inspector.handleRules.warning")
                                            );
                                            this.ask(
                                                label("details.inspector.handleRules.title"),
                                                body,
                                                label("common.enable"),
                                                true,
                                                move |this, window, cx| {
                                                    this.change_handle_rule(
                                                        revision,
                                                        Edit::Put(rule.clone()),
                                                        Some(opening),
                                                        window,
                                                        cx,
                                                    )
                                                },
                                                window,
                                                cx,
                                            );
                                        } else {
                                            this.change_handle_rule(
                                                revision,
                                                Edit::Put(enabled.clone()),
                                                Some(opening),
                                                window,
                                                cx,
                                            );
                                        }
                                    },
                                )),
                            )
                            .child(
                                self.btn(
                                    format!("handle-rule-edit-{i}"),
                                    label("details.inspector.handleRules.edit"),
                                    None,
                                    Tone::Plain,
                                )
                                .disabled(busy)
                                .child(layout::anchor_probe(
                                    format!("handle-rule-edit-{i}"),
                                    self.nav.anchors.clone(),
                                ))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        if this.awaits(&Answer::HandleRules) {
                                            return;
                                        }
                                        this.open_dialog(
                                            "handleRule",
                                            json!({"rule":edited, "original":edited}),
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                            )
                            .child(
                                self.btn(
                                    format!("handle-rule-delete-{i}"),
                                    label("common.delete"),
                                    None,
                                    Tone::Plain,
                                )
                                .disabled(busy)
                                .child(layout::anchor_probe(
                                    format!("handle-rule-delete-{i}"),
                                    self.nav.anchors.clone(),
                                ))
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.change_handle_rule(
                                            revision,
                                            Edit::Delete(deleted.clone()),
                                            Some(opening),
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                            ),
                    ),
            );
        }
        for blocked in &report.blocked {
            body = body.child(
                div()
                    .p(px(12.))
                    .border_1()
                    .border_color(p.danger)
                    .rounded(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_color(p.danger)
                            .child(label("details.inspector.handleRules.blocked")),
                    )
                    .child(super::close::visible(&blocked.scope.image))
                    .child(format!(
                        "{} · {}",
                        blocked.scope.object_type,
                        super::close::visible(&blocked.scope.name)
                    ))
                    .child(format!(
                        "PID: {} · {}",
                        blocked.pid,
                        pages::date_time(blocked.create_time.0 as f64)
                    )),
            );
        }
        body = body.when_some(modal.error.clone(), |d, error| {
            d.child(div().text_color(p.danger).child(error))
        });
        dialog.child(self.dialog_body(modal.id).child(body)).footer(
            self.measure(modal.id, 1).child(
                self.dialog_footer()
                    .child(
                        self.btn(
                            "handle-rule-new",
                            label("details.inspector.handleRules.add"),
                            None,
                            Tone::Plain,
                        )
                        .disabled(busy)
                        .child(layout::anchor_probe(
                            "handle-rule-new",
                            self.nav.anchors.clone(),
                        ))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.awaits(&Answer::HandleRules) {
                                this.open_dialog("handleRule", json!({}), window, cx)
                            }
                        })),
                    )
                    .child(
                        self.btn(
                            "handle-rules-refresh",
                            label("details.inspector.refresh"),
                            None,
                            Tone::Plain,
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.read_handle_rules(window, cx)),
                        ),
                    )
                    .child(self.close_button(modal.id, cx)),
            ),
        )
    }
}
