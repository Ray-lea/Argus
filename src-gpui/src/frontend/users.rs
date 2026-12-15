//! User groups on the process page and individual sessions on the Users page.
mod sessions;

use super::*;
use crate::app_command::SessionAction;
use argus_core::sessions::LogonSession;
use model::{UserGrouping, UserGroups};
use widgets::{ButtonExt, ToastKind, Tone};

fn manage_accounts() -> MenuItem {
    MenuItem::new(
        label("processes.user.manage"),
        FrontendAction::Invoke(crate::app_command::UiCommand::OpenUserAccounts),
    )
    .icon("AccountsIcon")
}

impl Desktop {
    pub(in crate::frontend) fn session_footer(&self, cx: &Context<Self>) -> Div {
        let sessions = self.snapshot.as_ref().map_or(&[][..], |s| &s.sessions);
        let disconnected = sessions.iter().filter(|s| s.disconnected).count();
        let selected = self
            .process
            .selected
            .get(&Page::Users)
            .and_then(|key| self.process.rows.iter().find(|row| &row.key == key))
            .and_then(Row::session);
        let button = |id: &'static str, action: SessionAction| {
            let disabled = selected.is_none_or(|session| !self.session_enabled(action, session));
            let target = selected.cloned();
            self.btn(id, action.label(), None, Tone::Plain)
                .inert_dimmed(disabled)
                .when(self.options.test, |button| {
                    button.child(layout::anchor_probe(id, self.nav.anchors.clone()))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(session) = &target {
                        this.session_action(action, session.clone(), window, cx);
                    }
                }))
        };
        div()
            .flex_shrink_0()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(self.nav.palette.stroke)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .text_size(theme::font(12.))
            .text_color(self.nav.palette.muted)
            .child(div().min_w_0().truncate().child(format!(
                "{} {} · {} {}",
                label("shell.users.station"),
                sessions.len(),
                label("processes.user.disconnected"),
                disconnected
            )))
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(button("disconnect-session", SessionAction::Disconnect))
                    .when(selected.is_some_and(|session| !session.current), |bar| {
                        bar.child(button("logoff-session", SessionAction::Logoff))
                    }),
            )
    }

    pub(in crate::frontend) fn session_menu(&self, row: &Row) -> Vec<MenuItem> {
        if let Some(session) = row.session() {
            let item = |action: SessionAction| {
                MenuItem::new(
                    action.label(),
                    FrontendAction::Session(action, session.clone()),
                )
                .disabled(!self.session_enabled(action, session))
            };
            let mut items = vec![
                MenuItem::new(
                    label(if row.expanded {
                        "common.collapse"
                    } else {
                        "common.expand"
                    }),
                    FrontendAction::Fold(row.key.clone()),
                )
                .disabled(!row.expandable || !self.process.query.trim().is_empty()),
            ];
            if !session.current {
                items.push(item(SessionAction::Connect).icon("ComputerIcon"));
            }
            items.push(item(SessionAction::Disconnect));
            if !session.current {
                items.push(item(SessionAction::Logoff).icon("SignOutIcon").danger());
                items.push(item(SessionAction::SendMessage).icon("ChatIcon"));
            }
            items.extend([MenuItem::separator(), manage_accounts()]);
            return items;
        }
        vec![
            MenuItem::new(
                label("common.goToProcess"),
                FrontendAction::RevealProcess(json!({"pid": row.pid()})),
            )
            .icon("GoToIcon"),
        ]
    }

    pub(in crate::frontend) fn session_target(session: &LogonSession) -> String {
        let user = if session.domain.is_empty() {
            session.user.to_string()
        } else {
            format!("{}\\{}", session.domain, session.user)
        };
        if session.session_name.is_empty() {
            user
        } else {
            format!("{} · {}", user, session.session_name)
        }
    }
}

impl Desktop {
    /// The saved `groupByUser` choice; automatic until one is saved.
    pub(in crate::frontend) fn user_grouping(&self) -> UserGrouping {
        UserGrouping::parse(&self.prefs.get(model::USER_GROUPING, Value::Null))
    }

    /// The users the process list is grouped by, if the choice groups it for
    /// the users signed in now.
    pub(in crate::frontend) fn user_groups(&self) -> Option<UserGroups> {
        let sessions = self.snapshot.as_ref().map_or(&[][..], |s| &s.sessions);
        UserGroups::grouping(sessions, self.user_grouping())
    }

    /// The key of the row that stands for a process's app in the apps view.
    pub(in crate::frontend) fn app_row_key(&self, process: &argus_core::ProcessRow) -> String {
        let processes = self.snapshot.as_ref().map_or(&[][..], |s| &s.processes);
        let key = model::app_key(processes, process);
        match self.user_groups() {
            Some(users) => model::scoped_key(&key, users.id_of(process)),
            None => key,
        }
    }

    /// Folds or unfolds a user's group and keeps the choice.
    pub(in crate::frontend) fn fold_user(&mut self, group: &str, folded: bool) {
        let changed = if folded {
            self.process.user_folds.insert(group.to_owned())
        } else {
            self.process.user_folds.remove(group)
        };
        if changed {
            let mut folds = self.process.user_folds.iter().collect::<Vec<_>>();
            folds.sort();
            self.prefs.set(model::USER_FOLDS, folds);
        }
    }

    /// What a user's heading offers below folding, as the Users page of Task
    /// Manager does: Control Panel's User Accounts, and signing the user out
    /// (asked about first). Nothing for the system's group.
    pub(in crate::frontend) fn user_menu(&self, row: &Row) -> Vec<MenuItem> {
        let Some(heading) = row.user.filter(|heading| !heading.system) else {
            return Vec::new();
        };
        let Some(users) = self.user_groups() else {
            return Vec::new();
        };
        let sessions = users.sessions_of(row.key.strip_prefix("u:").unwrap_or(&row.key));
        // The account behind the group: all of its sessions name it.
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let Some(account) = snapshot
            .sessions
            .iter()
            .find(|session| sessions.contains(&session.id))
        else {
            return Vec::new();
        };
        // Windows lets a user end their own session; another user's takes
        // administrator rights, which only an elevated Argus has.
        let allowed = heading.current || self.held.info.elevated;
        let mut sign_out = MenuItem::new(
            label("processes.user.signOut.action"),
            FrontendAction::Dialog(
                "signOut".into(),
                json!({
                    "name": row.title,
                    "user": account.user,
                    "domain": account.domain,
                    "sessions": sessions,
                    "current": heading.current,
                }),
            ),
        )
        .icon("SignOutIcon")
        .disabled(!allowed);
        // A danger entry keeps its colour when disabled: left plain here, so
        // that it reads as unavailable beside the reason.
        sign_out = if allowed {
            sign_out.danger()
        } else {
            sign_out.detail(label("processes.user.signOut.needsAdmin"))
        };
        vec![MenuItem::separator(), manage_accounts(), sign_out]
    }

    /// Signs the user of a confirmed `signOut` dialog out. A fixture never
    /// asks for it; a test control (`resolve`) answers in its place.
    pub(in crate::frontend) fn sign_out_user(
        &mut self,
        args: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.contains("signOut") {
            return;
        }
        self.overlay.busy.insert("signOut".into());
        self.overlay.sign_out_name = Some(text(&args, "name").to_owned());
        if self.options.fixture.is_some() {
            return;
        }
        let user = text(&args, "user").to_owned();
        let domain = text(&args, "domain").to_owned();
        let sessions = args["sessions"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                    .collect()
            })
            .unwrap_or_default();
        self.request(
            crate::app_command::AppCommand::SignOutUser {
                user,
                domain,
                sessions,
            },
            None,
            crate::app_command::RequestMeta::default(),
            window,
            cx,
        );
    }

    /// The answer to signing a user out: a notice either way. Signing the
    /// own user out ends Argus with the session, usually before it shows.
    pub(in crate::frontend) fn signed_out(
        &mut self,
        failure: Option<(&crate::app_command::HostActionError, &str)>,
    ) {
        self.overlay.busy.remove("signOut");
        let name = self.overlay.sign_out_name.take().unwrap_or_default();
        match failure {
            None => self.notify_toast_for(
                ToastKind::Success,
                tr!("processes.user.signOut.done", name = name),
                2500,
            ),
            Some((error, message)) => {
                let text = match error.kind() {
                    "accessDenied" => tr!("processes.user.signOut.denied", name = name),
                    "notFound" => tr!("processes.user.signOut.gone", name = name),
                    _ => tr!(
                        "processes.user.signOut.failed",
                        name = name,
                        error = message
                    ),
                };
                self.notify_toast(ToastKind::Error, text);
            }
        }
    }

    /// The setting's choice: automatic, always or never.
    pub(in crate::frontend) fn user_grouping_setting(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.user_grouping();
        self.select(
            "settings-group-by-user",
            label("settings.userGroups.title"),
            UserGrouping::ALL
                .iter()
                .map(|mode| label(&format!("settings.userGroups.{}", mode.key())))
                .collect(),
            UserGrouping::ALL.iter().position(|mode| *mode == current),
            false,
            move |this, index, window, cx| {
                this.preference(
                    model::USER_GROUPING,
                    json!(UserGrouping::ALL[index].key()),
                    window,
                    cx,
                );
            },
            cx,
        )
    }
}
