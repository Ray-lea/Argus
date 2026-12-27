use super::*;
mod close_quit;
mod core_change;
mod core_picker;
mod file_lock;
mod frame;
pub(in crate::frontend) mod hide_tray;
pub(in crate::frontend) mod inspector;
mod outcomes;
pub(in crate::frontend) mod portable_cleanup;
mod presence;
mod process_actions;
mod run_task;
mod scrim;
mod service_actions;
mod support_report;
mod toasts;

pub(super) use core_picker::{CoreHost, CorePicker, chip_name};
pub(super) use frame::{Ask, DialogFrame, Modal, ModalKind};
pub(in crate::frontend) use outcomes::{SHARED_HOSTS, deleted_name};
pub(in crate::frontend::dialogs) use outcomes::{hex_code, name_of, runs_from_windows, valid_task};
pub(super) use scrim::{Scrim, ScrimState};

pub(super) use gpui_kit::component::WindowExt;
use gpui_kit::component::dialog::Dialog;
use widgets::{ButtonExt, Tone};
pub(super) use widgets::{Handler, ToastKind};

/// The preference that asks before ending a process (on by default); off,
/// ending one takes effect at once (issue #414).
pub(in crate::frontend) const CONFIRM_END: &str = "confirmEndProcess";

impl Desktop {
    pub(in crate::frontend) fn open_selected_action(
        &mut self,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Rows picked together: the action takes all of them.
        if self.nav.page == Page::Processes && self.picking() {
            let args = Self::selection_args(&self.picked_rows());
            self.open_dialog(kind, args, window, cx);
            return;
        }
        if let Some(row) = self
            .process
            .selected
            .get(&self.nav.page)
            .and_then(|key| self.process.rows.iter().find(|r| &r.key == key))
            // A window row stands for no process.
            .filter(|r| r.section.is_none() && r.member_count() > 0)
        {
            let members: Vec<_> = row.members().collect();
            self.open_dialog(
                kind,
                json!({"members": members, "name": row.title}),
                window,
                cx,
            );
        }
    }

    /// A dialog's text box, starting with `value`; the dialog draws its
    /// placeholder (`Desktop::text_field`).
    pub(in crate::frontend) fn form(
        &mut self,
        key: &str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.to_owned();
        self.overlay.forms.insert(
            key.into(),
            cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value(value, window, cx);
                state
            }),
        );
    }

    /// Asks before `then` (ConfirmDialog): over any dialog already open.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::frontend) fn ask(
        &mut self,
        title: String,
        body: String,
        confirm: String,
        danger: bool,
        then: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_with_alt(title, body, confirm, danger, then, None, window, cx);
    }

    /// Asks before `then`, with an optional leading secondary action `alt`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::frontend) fn ask_with_alt(
        &mut self,
        title: String,
        body: String,
        confirm: String,
        danger: bool,
        then: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
        alt: Option<(String, widgets::Handler)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let args = json!({});
        self.present(
            Modal {
                id: 0,
                kind: ModalKind::Confirm,
                args,
                title,
                body,
                error: None,
                ask: Some(Ask {
                    label: confirm,
                    danger,
                    then: Rc::new(then),
                    alt,
                }),
                shell: None,
            },
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn open_dialog(
        &mut self,
        kind: &str,
        mut args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        self.close_select();
        if self.held.settings.unread && matches!(kind, "onboarding" | "whatsnew") {
            self.notify_toast(ToastKind::Info, label("app.settingsUnread"));
            cx.notify();
            return;
        }
        if kind == "columns" {
            args = json!({"draft":columns::Preferences::load(&self.prefs),"category":"all","query":""});
            // The order list is laid out anew: nothing glides in from last time.
            self.overlay.order_flips.clear();
            self.overlay.order_drag.borrow_mut().take();
        }
        let name = text(&args, "name").to_owned();
        let members = values(&args["members"]).to_vec();
        let first = members.first().cloned().unwrap_or(Value::Null);
        let pid = first["pid"].to_string();
        // Process actions that apply at once, or ask first.
        match kind {
            "priority" if text(&args, "priority") != "realtime" => {
                self.process_batch("priority", &args, window, cx);
                return;
            }
            "efficiency" | "ioPriority" | "memoryPriority" => {
                self.process_batch(kind, &args, window, cx);
                return;
            }
            "cores" => {
                self.set_cores(&args, window, cx);
                return;
            }
            // Resuming is harmless; suspending asks first.
            "suspend" if !boolean(&args, "on") => {
                self.process_batch("suspend", &args, window, cx);
                return;
            }
            "ruleScope" => {
                self.add_rule_for(&name, window, cx);
                return;
            }
            // Task Manager writes a dump without asking.
            "dump" => {
                self.create_dump(&args, window, cx);
                return;
            }
            "hotkey" => {
                self.set_settings_section("hotkey", window, cx);
                self.begin_hotkey(window, cx);
                return;
            }
            "rule" => {
                self.open_rules(rules::Show::Rules, window, cx);
                return;
            }
            "proxy" => {
                self.overlay.proxy_draft = Some(text(&args, "updateProxy").to_owned());
                self.set_settings_section("update", window, cx);
                return;
            }
            "sensors" => {
                self.set_sensors(boolean(&args, "enabled"), window, cx);
                return;
            }
            "privilege" => {
                if let Some(action) =
                    argus_service::ManageServiceAction::parse(text(&args, "action"))
                {
                    self.manage_service(action, window, cx);
                }
                return;
            }
            "taskmgr" => {
                if let Some(action) =
                    argus_service::taskmgr::ManageTaskmgrAction::parse(text(&args, "action"))
                {
                    self.manage_task_manager(action, window, cx);
                }
                return;
            }
            "clearHistory" => {
                self.clear_history(window, cx);
                return;
            }
            _ => {}
        }
        let count = members.len();
        // Rows picked together: the texts speak of the selection and name
        // its rows (`picks`).
        let picked = args["picked"].as_u64().is_some();
        let (title, body, ask) = match kind {
            "end" if picked => (
                tr!("actions.selection.end.title", count = count),
                tr!("actions.selection.end.body", names = name),
                Some((label("actions.endAll"), true)),
            ),
            "suspend" if picked => (
                tr!("actions.selection.suspend.title", count = count),
                tr!("actions.selection.suspend.body", names = name),
                Some((label("actions.suspend.confirm"), true)),
            ),
            "priority" if picked => (
                tr!("actions.selection.priority.confirmTitle", count = count),
                label("actions.priority.confirmBody"),
                Some((label("actions.priority.confirm"), true)),
            ),
            "end" => {
                let group = count > 1;
                (
                    tr!("actions.end.title", name = name),
                    if group {
                        tr!("actions.endGroup.body", name = name, count = count)
                    } else {
                        tr!("actions.end.body", pid = pid)
                    },
                    Some((
                        label(if group {
                            "actions.endAll"
                        } else {
                            "common.endProcess"
                        }),
                        true,
                    )),
                )
            }
            "endTree" => {
                let descendants = self.descendants(
                    first["pid"].as_u64().unwrap_or(0) as u32,
                    first["createTime"].as_i64().unwrap_or(0),
                );
                (
                    tr!("actions.endTree.title", name = name),
                    if descendants > 0 {
                        tr!("actions.endTree.body", pid = pid, count = descendants)
                    } else {
                        tr!("actions.endTree.bodyAlone", pid = pid)
                    },
                    Some((label("common.endProcessTree"), true)),
                )
            }
            "priority" => (
                tr!("actions.priority.confirmTitle", name = name),
                label("actions.priority.confirmBody"),
                Some((label("actions.priority.confirm"), true)),
            ),
            "suspend" => (
                tr!("actions.suspend.title", name = name),
                if count > 1 {
                    tr!("actions.suspend.bodyGroup", name = name, count = count)
                } else {
                    tr!("actions.suspend.body", pid = pid)
                },
                Some((label("actions.suspend.confirm"), true)),
            ),
            "restartExplorer" => (
                label("tasks.explorer.title"),
                label("tasks.explorer.confirm"),
                Some((label("tasks.explorer.restart"), false)),
            ),
            // Task Manager warns before attaching, too.
            "debug" => (
                tr!("actions.debug.title", name = name),
                tr!(
                    "actions.debug.body",
                    pid = args["pid"],
                    debugger = text(&args, "debugger")
                ),
                Some((label("processes.menu.debug"), false)),
            ),
            "signOut" => (
                tr!("processes.user.signOut.title", name = name),
                label(if boolean(&args, "current") {
                    "processes.user.signOut.bodyCurrent"
                } else {
                    "processes.user.signOut.body"
                }),
                Some((label("processes.user.signOut.action"), true)),
            ),
            "closeConnection" => {
                // The two ends as a failure's notice names them
                // (`connections.close.failed`).
                let (local, remote) = crate::app_command::RequestMeta::from_json(&args)
                    .connection
                    .unwrap_or_default();
                (
                    label("connections.menu.close"),
                    format!("{local} → {remote}"),
                    Some((label("connections.menu.close"), true)),
                )
            }
            "deleteService" => {
                let title = text(&args, "title");
                let mut body = tr!("services.delete.body", service = name);
                if text(&args, "state") != "stopped" {
                    body.push('\n');
                    body.push_str(&label("services.delete.running"));
                }
                if runs_from_windows(text(&args, "path")) {
                    body.push('\n');
                    body.push_str(&label("services.delete.system"));
                }
                (
                    tr!(
                        "services.delete.title",
                        name = if title.is_empty() { &name } else { title }
                    ),
                    body,
                    Some((label("common.delete"), true)),
                )
            }
            "deleteStartup" => {
                let location = text(&args, "location");
                let place = label(&format!("startup.location.{location}"));
                let entry = text(&args, "entry");
                (
                    tr!("startup.delete.title", name = name),
                    // A shortcut leaves its program in place; any other file in
                    // the Startup folder is the program or script itself.
                    if location.ends_with("Folder") && entry.to_lowercase().ends_with(".lnk") {
                        tr!("startup.delete.file", location = place, entry = entry)
                    } else if location.ends_with("Folder") {
                        tr!("startup.delete.program", location = place, entry = entry)
                    } else if location.ends_with("Task") {
                        tr!("startup.delete.task", entry = entry)
                    } else {
                        tr!("startup.delete.registry", location = place, entry = entry)
                    },
                    Some((label("common.delete"), true)),
                )
            }
            "task" => (label("tasks.title"), label("tasks.description"), None),
            "taskDanger" => (label("tasks.danger.title"), String::new(), None),
            "filelock" => (label("fileLock.title"), label("fileLock.intro"), None),
            "inspector" => (label("details.inspector.title"), String::new(), None),
            "handleRules" | "handleRule" => (
                label("details.inspector.handleRules.title"),
                String::new(),
                None,
            ),
            "closeHandle" => (
                label("details.inspector.closeHandle.menu"),
                String::new(),
                None,
            ),
            "columns" => (label("processes.columns.choose"), String::new(), None),
            "visibility" => (label("processes.visibility.edit"), String::new(), None),
            "featured" => (label("processes.featured.title"), String::new(), None),
            "note" => (label("common.marks.note"), name.clone(), None),
            "update" => (String::new(), String::new(), None),
            "license" => (
                "GNU Affero General Public License".into(),
                argus_core::packed_text!("LICENSE").into(),
                None,
            ),
            "notices" => (
                label("settings.about.notices.dialog"),
                argus_core::packed_text!("THIRD-PARTY-NOTICES.txt").into(),
                None,
            ),
            "shortcuts" => (label("settings.shortcuts.title"), String::new(), None),
            "fonts" => (
                label(match args["role"].as_str() {
                    Some("taskbar") => "components.taskbar.font.title",
                    Some(role) if role == argus_view_logic::fonts::FontRole::Mono.as_str() => {
                        "settings.appearance.monoTitle"
                    }
                    _ => "settings.appearance.familyTitle",
                }),
                String::new(),
                None,
            ),
            "historyRange" => (label("history.picker.title"), String::new(), None),
            "hideTray" => (
                label("components.tray.hide.title"),
                label("components.tray.hide.body"),
                Some((label("components.tray.hide.confirm"), false)),
            ),
            "closeQuit" => (
                label("components.tray.closeQuit.title"),
                label(close_quit::body_key(&args)),
                Some((label("components.tray.closeQuit.keep"), false)),
            ),
            "portableCleanup" => (
                label("settings.portableCleanup.dialogTitle"),
                String::new(),
                None,
            ),
            "hardwareSupport" => (
                label("settings.hardwareSupport.report"),
                String::new(),
                None,
            ),
            "corePicker" => (
                label("processes.cores.title"),
                if count == 1 && !picked {
                    format!("{name} · PID {pid}")
                } else {
                    format!("{name} · {}", tr!("processes.total", count = count))
                },
                None,
            ),
            "onboarding" => (
                label("settings.about.onboarding.title"),
                String::new(),
                None,
            ),
            "whatsnew" => (
                tr!(
                    "updates.dialog.installed",
                    version = env!("CARGO_PKG_VERSION")
                ),
                String::new(),
                None,
            ),
            _ => return,
        };
        let Some(modal_kind) = ModalKind::parse(kind) else {
            return;
        };
        let stacking = modal_kind.stacks();
        if !stacking {
            let onboarding = self
                .overlay
                .modal
                .iter()
                .chain(&self.overlay.below)
                .any(|m| m.kind == ModalKind::Onboarding);
            if onboarding && modal_kind != ModalKind::Onboarding {
                // Never on top of the onboarding, nor in its place: after it.
                if !self
                    .overlay
                    .queued
                    .iter()
                    .any(|(queued, _)| *queued == modal_kind)
                {
                    self.overlay.queued.push((modal_kind, args));
                }
                return;
            }
            self.close_all_modals(window, cx);
            self.overlay.forms.clear();
            match modal_kind {
                ModalKind::Visibility => {
                    self.visibility_forms(&visibility::Rules::load(&self.prefs), window, cx);
                }
                ModalKind::Featured => self.featured_forms(window, cx),
                ModalKind::Columns => {
                    self.form("columnsSearch", "", window, cx);
                    let input = self.overlay.forms.get("columnsSearch").unwrap().clone();
                    self.overlay.input_subscriptions.push(cx.subscribe_in(
                        &input,
                        window,
                        |this, input, event, window, cx| {
                            if matches!(event, InputEvent::Change)
                                && let Some(modal) = this
                                    .overlay
                                    .modal
                                    .as_mut()
                                    .filter(|modal| modal.kind == ModalKind::Columns)
                            {
                                modal.args["query"] = json!(input.read(cx).value().to_string());
                                window.refresh();
                                cx.notify();
                            }
                        },
                    ));
                }
                ModalKind::Task => self.init_task_forms(&mut args, window, cx),
                ModalKind::CorePicker => {
                    if !self.init_core_picker(&args, window, cx) {
                        return;
                    }
                }
                ModalKind::Fonts => self.init_font_dialog(&mut args, window, cx),
                ModalKind::Note => self.form(
                    "value",
                    text(&self.marks()[text(&args, "key")], "note"),
                    window,
                    cx,
                ),
                ModalKind::FileLock => {
                    // Stale results never survive a reopening.
                    self.held.forget(&Answer::Lockers);
                }
                _ => {}
            }
        }
        let paths = values(&args["paths"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        // Ending a process without asking, where the setting allows it (issue
        // #414): the dialog opens and confirms at once, as Shift+Delete does.
        let at_once = matches!(kind, "end" | "endTree") && !self.prefs.get(CONFIRM_END, true);
        let id = self.present(
            Modal {
                id: 0,
                kind: modal_kind,
                args,
                title,
                body,
                error: None,
                ask: ask.map(|(label, danger)| Ask {
                    label,
                    danger,
                    then: Rc::new(
                        |this: &mut Desktop, window: &mut Window, cx: &mut Context<Desktop>| {
                            this.confirm_dialog(window, cx)
                        },
                    ),
                    alt: None,
                }),
                shell: None,
            },
            window,
            cx,
        );
        if at_once {
            self.confirm_dialog(window, cx);
            return;
        }
        if kind == "onboarding" {
            self.request(
                crate::app_command::AppCommand::PrivilegedServiceStatus,
                Some(Answer::Privilege),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                crate::app_command::AppCommand::TaskManagerStatus,
                Some(Answer::Taskmgr),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
            self.request(
                crate::app_command::AppCommand::AdministratorStatus,
                Some(Answer::Administrator),
                crate::app_command::RequestMeta::default(),
                window,
                cx,
            );
        }
        if kind == "filelock" && !paths.is_empty() {
            self.search_lockers(paths, window, cx);
        }
        let _ = id;
        if kind == "inspector" {
            self.init_inspection_search(window, cx);
        }
        if kind == "handleRules" {
            self.read_handle_rules(window, cx);
        }
        if kind == "handleRule" {
            self.init_handle_rule(window, cx);
        }
        if kind == "closeHandle" {
            self.prepare_handle_close(window, cx);
        }
        if let Some(input) = self.overlay.forms.get("value").filter(|_| !stacking) {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        if kind == "columns"
            && let Some(input) = self.overlay.forms.get("columnsSearch")
        {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        if kind == "fonts"
            && let Some(input) = self.overlay.forms.get(appearance::FONT_SEARCH)
        {
            input.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    // A rule prompt cannot give up its callback until the edit can be
    // submitted. In particular, Enter must obey the same gate as a click.
    fn rule_confirmation_busy(&self) -> bool {
        self.overlay
            .below
            .last()
            .is_some_and(|m| m.kind == ModalKind::HandleRules)
            && self.awaits(&Answer::HandleRules)
    }

    /// A confirmation: title and text, then
    /// the accent or danger button first and Cancel.
    fn confirm_view(&self, dialog: Dialog, modal: &Modal, cx: &mut Context<Self>) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let ask = modal.ask.clone();
        let confirm = ask
            .as_ref()
            .map(|a| a.label.clone())
            .unwrap_or_else(|| label("common.close"));
        let danger = ask.as_ref().is_some_and(|a| a.danger);
        let alt = ask.as_ref().and_then(|a| a.alt.clone());
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(self.dialog_title(modal.title.clone()))
                        .child(
                            div()
                                .text_size(theme::font(13.))
                                .text_color(p.muted)
                                .child(modal.body.clone()),
                        )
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
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .flex_wrap()
                        .when_some(alt, |d, (alt_label, alt_then)| {
                            d.child(
                                self.btn(
                                    format!("modal-{id}-alt"),
                                    alt_label,
                                    Some("ExternalIcon"),
                                    Tone::Plain,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.close_overlay(window, cx);
                                        alt_then(this, window, cx);
                                    },
                                )),
                            )
                            .child(div().flex_1())
                        })
                        .child(
                            self.btn(
                                format!("modal-{id}-confirm"),
                                confirm,
                                None,
                                if danger { Tone::Danger } else { Tone::Accent },
                            )
                            .disabled(self.rule_confirmation_busy())
                            .min_w(px(96.))
                            .track_focus(&self.primary_focus(id, cx))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.answer(id, true, window, cx);
                                },
                            )),
                        )
                        .child(
                            self.btn(
                                format!("modal-{id}-cancel"),
                                label("common.cancel"),
                                None,
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.answer(id, false, window, cx);
                                },
                            )),
                        ),
                ),
            )
    }

    /// Answers the confirmation `id`: it closes, then confirming runs its step.
    fn answer(&mut self, id: u64, ok: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.modal.as_ref().is_none_or(|m| m.id != id)
            || matches!(self.overlay.dialog_leaving, Some((leaving, ..)) if leaving == id)
            || (ok && self.rule_confirmation_busy())
        {
            return;
        }
        let modal = self.overlay.modal.clone();
        if ok
            && let Some(modal) = modal
            && let Some(ask) = modal.ask.clone()
        {
            if modal.kind == ModalKind::Confirm {
                self.close_overlay(window, cx);
                (ask.then)(self, window, cx);
            } else {
                self.confirm_dialog(window, cx);
            }
        } else {
            self.close_overlay(window, cx);
        }
        cx.notify();
    }

    /// Enter in a dialog: the focused control acts on it; with the dialog
    /// itself or a text box focused, the dialog's main action runs.
    fn dialog_enter(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.find_modal(id).cloned() else {
            cx.propagate();
            return;
        };
        let focused = window.focused(cx);
        let on_shell = focused.is_none() || focused == modal.shell;
        let in_input = self
            .overlay
            .forms
            .values()
            .any(|form| form.read(cx).focus_handle(cx).is_focused(window));
        if !(on_shell || in_input) {
            // Let the focused button take its own click.
            cx.propagate();
            return;
        }
        match modal.kind {
            ModalKind::Task => self.run_task(window, cx),
            ModalKind::TaskDanger => self.confirm_task_danger(window, cx),
            ModalKind::Columns if !in_input => self.apply_process_columns(window, cx),
            ModalKind::Columns => {}
            ModalKind::Note => self.confirm_dialog(window, cx),
            ModalKind::Onboarding => self.onboarding_next(window, cx),
            ModalKind::License
            | ModalKind::Notices
            | ModalKind::Shortcuts
            | ModalKind::WhatsNew => self.close_overlay(window, cx),
            ModalKind::HistoryRange => self.history_picker_apply(window, cx),
            ModalKind::Fonts => self.apply_font_pick(window, cx),
            ModalKind::Inspector if boolean(&modal.args, "global") => {
                self.start_object_search(window, cx)
            }
            ModalKind::FileLock
            | ModalKind::Update
            | ModalKind::Inspector
            | ModalKind::HardwareSupport => {}
            _ => self.act(FrontendAction::Confirm, window, cx),
        }
    }

    pub(in crate::frontend) fn confirm_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.overlay.modal.clone() else {
            return;
        };
        let value = self
            .overlay
            .forms
            .get("value")
            .map(|v| v.read(cx).value().to_string())
            .unwrap_or_default();
        let args = &modal.args;
        match modal.kind {
            ModalKind::CloseHandle => {
                self.commit_handle_close(window, cx);
                return;
            }
            ModalKind::HandleRule => {
                self.save_handle_rule(window, cx);
                return;
            }
            ModalKind::Visibility => {
                self.save_visibility(window, cx);
                return;
            }
            ModalKind::Featured => {
                self.add_featured_entry(window, cx);
                return;
            }
            ModalKind::Confirm => {
                self.answer(modal.id, true, window, cx);
                return;
            }
            ModalKind::Columns => {
                self.apply_process_columns(window, cx);
                return;
            }
            ModalKind::Fonts => {
                self.apply_font_pick(window, cx);
                return;
            }
            ModalKind::RestartExplorer => {
                self.close_overlay(window, cx);
                self.restart_explorer(args.clone(), window, cx);
                return;
            }
            ModalKind::SignOut => {
                self.close_overlay(window, cx);
                self.sign_out_user(args.clone(), window, cx);
                return;
            }
            ModalKind::CloseQuit => {
                self.close_overlay(window, cx);
                self.keep_running(window, cx);
                return;
            }
            ModalKind::HideTray => {
                self.close_overlay(window, cx);
                self.request(
                    crate::app_command::AppCommand::SetTray(crate::settings::TrayPatch {
                        visible: Some(false),
                        ..Default::default()
                    }),
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
                return;
            }
            ModalKind::Debug => {
                self.close_overlay(window, cx);
                self.request(
                    crate::app_command::AppCommand::DebugProcess {
                        pid: args["pid"].as_u64().unwrap_or(0) as u32,
                        create_time: args["createTime"].as_i64().unwrap_or(0),
                    },
                    None,
                    crate::app_command::RequestMeta {
                        target_name: Some(text(args, "name").to_owned()),
                        debugger: Some(text(args, "debugger").to_owned()),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                return;
            }
            ModalKind::End | ModalKind::EndTree | ModalKind::Priority | ModalKind::Suspend => {
                self.close_overlay(window, cx);
                self.process_batch(modal.kind.as_str(), args, window, cx);
                return;
            }
            ModalKind::Task => {
                self.run_task(window, cx);
                return;
            }
            ModalKind::TaskDanger => {
                self.confirm_task_danger(window, cx);
                return;
            }
            ModalKind::CloseConnection => self.request(
                crate::app_command::AppCommand::CloseConnection {
                    local_address: text(args, "localAddress").to_owned(),
                    local_port: args["localPort"].as_u64().unwrap_or(0) as u16,
                    remote_address: text(args, "remoteAddress").to_owned(),
                    remote_port: args["remotePort"].as_u64().unwrap_or(0) as u16,
                },
                None,
                crate::app_command::RequestMeta {
                    connection: crate::app_command::RequestMeta::from_json(args).connection,
                    ..Default::default()
                },
                window,
                cx,
            ),
            ModalKind::DeleteService => self.request(
                crate::app_command::AppCommand::DeleteService {
                    name: text(args, "name").to_owned(),
                },
                None,
                crate::app_command::RequestMeta {
                    target_name: Some(text(args, "name").to_owned()),
                    title: (!text(args, "title").is_empty())
                        .then(|| text(args, "title").to_owned()),
                    ..Default::default()
                },
                window,
                cx,
            ),
            ModalKind::DeleteStartup => self.request(
                crate::app_command::AppCommand::DeleteStartupItem {
                    id: text(args, "id").to_owned(),
                },
                None,
                crate::app_command::RequestMeta::startup(
                    text(args, "id"),
                    Some(text(args, "name").to_owned()),
                ),
                window,
                cx,
            ),
            ModalKind::Update => {
                self.update_primary(window, cx);
                return;
            }
            ModalKind::Note => self.set_mark(
                text(args, "key"),
                "note",
                json!(
                    value
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(80)
                        .collect::<String>()
                ),
                cx,
            ),
            ModalKind::FileLock => return,
            _ => {}
        }
        self.close_overlay(window, cx);
    }

    fn note_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .child(self.dialog_title(modal.title.clone()))
                        .child(
                            // Target subtitle: one line, 6 px below the title
                            // and 16 px above the field.
                            div()
                                .mt(px(6.))
                                .mb(px(16.))
                                .truncate()
                                .text_size(theme::font(13.))
                                .text_color(p.muted)
                                .child(modal.body.clone()),
                        )
                        .when_some(self.overlay.forms.get("value"), |d, input| {
                            d.child(self.text_field(
                                input,
                                widgets::input(input),
                                label("common.marks.placeholder").into(),
                                true,
                                window,
                                cx,
                            ))
                        }),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                format!("modal-{id}-save"),
                                label("common.marks.save"),
                                None,
                                Tone::Accent,
                            )
                            .min_w(px(96.))
                            .track_focus(&self.primary_focus(id, cx))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.confirm_dialog(window, cx)),
                            ),
                        )
                        .child(
                            self.btn(
                                format!("modal-{id}-cancel"),
                                label("common.cancel"),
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

    /// A long text in a bordered monospaced box.
    fn document_dialog(&self, dialog: Dialog, modal: &Modal, cx: &mut Context<Self>) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let document = scrollbar::fresh_handle("document", id);
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(self.dialog_title(modal.title.clone()))
                        .child(
                            div()
                                .id(("document", id))
                                .track_scroll(&document)
                                .max_h(px(560.))
                                .overflow_y_scroll()
                                .p(px(12.))
                                // Always reserve `scrollbar::SIZE` on the right.
                                .pr(px(12. + scrollbar::SIZE))
                                .border_1()
                                .border_color(p.stroke)
                                .rounded(px(6.))
                                .bg(p.layer)
                                .font_family(theme::mono_font())
                                .text_size(theme::font(12.))
                                .line_height(relative(1.5))
                                .text_color(p.muted)
                                .child(modal.body.clone())
                                .child(
                                    scrollbar::scrollbar("document-scrollbar", &document, p.dark)
                                        .border(1.),
                                ),
                        ),
                ),
            )
            .footer(
                self.measure(id, 1)
                    .child(self.dialog_footer().child(self.close_button(id, cx))),
            )
    }

    /// A determinate (`value`) or sweeping progress bar.
    pub(in crate::frontend) fn progress_bar(&self, value: Option<f32>, _cx: &App) -> AnyElement {
        let p = self.nav.palette;
        let track = div()
            .relative()
            .w_full()
            .h(px(3.))
            .rounded(px(2.))
            .overflow_hidden()
            .bg(p.accent.opacity(0.16));
        match value {
            Some(value) => track
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(relative(value.clamp(0., 1.)))
                        .rounded(px(2.))
                        .bg(p.accent),
                )
                .into_any_element(),
            None => track
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .w(relative(0.4))
                        .rounded(px(2.))
                        .bg(p.accent)
                        .with_animation(
                            "progress-sweep",
                            Animation::new(Duration::from_millis(1400))
                                .repeat()
                                .with_easing(theme::ease_move),
                            |bar, delta| bar.left(relative(-0.4 + 1.4 * delta)),
                        ),
                )
                .into_any_element(),
        }
    }

    /// A process's own icon, or the generic app glyph.
    pub(in crate::frontend) fn process_icon(
        &self,
        process: Option<&argus_core::ProcessRow>,
        size: f32,
        cx: &App,
    ) -> AnyElement {
        let picture = process
            .map(|p| self.process_picture(p, size))
            .unwrap_or_default();
        let image = picture.id.and_then(|id| self.process_image(id));
        let _ = cx;
        match image {
            Some(image) => img(image).size(px(size)).flex_shrink_0().into_any_element(),
            None => icon(picture.glyph.unwrap_or("AppIcon"), self.nav.palette.muted)
                .size(px(size))
                .flex_shrink_0()
                .into_any_element(),
        }
    }

    pub(in crate::frontend) fn render_overlays(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = vec![];
        elements.extend(self.search_suggest_overlay(window, cx));
        elements.extend(self.menu_overlay(window, cx));
        elements.extend(self.select_overlay(window, cx));
        elements.extend(self.toast_layer(window, cx));
        elements
    }
}
