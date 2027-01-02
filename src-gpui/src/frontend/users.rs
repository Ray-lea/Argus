//! Grouping the process list by user: the preference, its setting, and the
//! groups the rows are built from (`model::UserGroups`).
use super::*;
use model::{UserGrouping, UserGroups};
use widgets::ToastKind;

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

    /// The apps-view grouping keys for `processes` under the active visibility
    /// and featured filters, matching `process_rows`.
    pub(in crate::frontend) fn shown_app_keys(
        &self,
        processes: &[argus_core::ProcessRow],
    ) -> model::AppKeys {
        let rules = self.visibility_rules(Page::Processes);
        let featured = self.featured_filter();
        model::AppKeys::of_shown(processes, |p| {
            rules.as_ref().is_none_or(|rules| !rules.hides_process(p))
                && featured
                    .as_ref()
                    .is_none_or(|featured| featured.features(p))
        })
    }

    /// The key of the row that stands for a process's app in the apps view.
    pub(in crate::frontend) fn app_row_key(&self, process: &argus_core::ProcessRow) -> String {
        let processes = self.snapshot.as_ref().map_or(&[][..], |s| &s.processes);
        let key = self.shown_app_keys(processes).key_of(processes, process);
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
        vec![
            MenuItem::separator(),
            MenuItem::new(
                label("processes.user.manage"),
                FrontendAction::Invoke(crate::app_command::UiCommand::OpenUserAccounts),
            )
            .icon("AccountsIcon"),
            sign_out,
        ]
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
