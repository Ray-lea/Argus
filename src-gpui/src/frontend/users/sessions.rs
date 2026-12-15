//! Actions on exactly one row of the Users page.
use super::*;
use crate::app_command::{AppCommand, HostActionError, RequestMeta};

impl SessionAction {
    pub(super) fn label(self) -> String {
        label(match self {
            Self::Connect => "shell.users.connect",
            Self::Disconnect => "shell.users.disconnect",
            Self::Logoff => "processes.user.signOut.action",
            Self::SendMessage => "shell.users.sendMessage",
        })
    }

    fn available(self, session: &LogonSession) -> bool {
        match self {
            Self::Disconnect => !session.disconnected,
            Self::Connect | Self::Logoff => !session.current,
            Self::SendMessage => !session.current && !session.disconnected,
        }
    }
}

impl Desktop {
    pub(super) fn session_enabled(&self, action: SessionAction, session: &LogonSession) -> bool {
        !self.overlay.busy.contains("sessionAction") && action.available(session)
    }

    pub(in crate::frontend) fn session_action(
        &mut self,
        action: SessionAction,
        session: LogonSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session_enabled(action, &session) {
            return;
        }
        let (title, body, command): (_, _, fn(LogonSession) -> AppCommand) = match action {
            SessionAction::Connect => (
                tr!(
                    "shell.users.connectConfirm",
                    user = session.user,
                    session = session.id
                ),
                label("shell.users.connectBody"),
                AppCommand::ConnectSession,
            ),
            SessionAction::Disconnect => (
                tr!(
                    "shell.users.confirm",
                    user = session.user,
                    session = session.id
                ),
                label(if session.current {
                    "shell.users.bodyCurrent"
                } else {
                    "shell.users.body"
                }),
                AppCommand::DisconnectSession,
            ),
            SessionAction::Logoff => (
                tr!(
                    "shell.users.logoffConfirm",
                    user = session.user,
                    session = session.id
                ),
                label("shell.users.logoffBody"),
                AppCommand::LogoffSession,
            ),
            SessionAction::SendMessage => return self.open_session_message(session, window, cx),
        };
        self.ask(
            title,
            format!("{}\n{body}", Self::session_target(&session)),
            action.label(),
            action != SessionAction::Connect,
            move |this, window, cx| {
                this.request_session(command(session.clone()), window, cx);
            },
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn send_session_message(
        &mut self,
        session: LogonSession,
        title: String,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.session_enabled(SessionAction::SendMessage, &session) || message.trim().is_empty()
        {
            return;
        }
        let title = if title.trim().is_empty() {
            argus_app::config::product_name().to_owned()
        } else {
            title
        };
        self.request_session(
            AppCommand::SendSessionMessage {
                session,
                title,
                message,
            },
            window,
            cx,
        );
    }

    fn request_session(
        &mut self,
        command: AppCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.busy.insert("sessionAction".into()) {
            self.request(command, None, RequestMeta::default(), window, cx);
        }
    }

    pub(in crate::frontend) fn session_finished(
        &mut self,
        action: SessionAction,
        failure: Option<(&HostActionError, &str)>,
    ) {
        use SessionAction::*;
        self.overlay.busy.remove("sessionAction");
        let Some((error, message)) = failure else {
            let key = match action {
                Connect => "shell.users.connectDone",
                Disconnect => "shell.users.done",
                Logoff => "shell.users.logoffDone",
                SendMessage => "shell.users.messageDone",
            };
            self.notify_toast(ToastKind::Success, label(key));
            return;
        };
        let detail = match (action, error.kind()) {
            (Connect, "cancelled") => return,
            (Disconnect, "notFound") => label("shell.users.gone"),
            (_, "notFound") => label("shell.users.changed"),
            (Connect, "accessDenied") => label("shell.users.connectDenied"),
            (Disconnect, "accessDenied") => label("shell.users.denied"),
            (Logoff, "accessDenied") => label("shell.users.logoffDenied"),
            (SendMessage, "accessDenied") => label("shell.users.messageDenied"),
            (Connect, _) => tr!("shell.users.connectFailed", error = message.trim()),
            (Disconnect, _) => tr!("shell.users.failed", error = message.trim()),
            (Logoff, _) => tr!("shell.users.logoffFailed", error = message.trim()),
            (SendMessage, _) => tr!("shell.users.messageFailed", error = message.trim()),
        };
        self.notify_toast(ToastKind::Error, detail);
    }
}

#[cfg(test)]
mod tests {
    use super::{LogonSession, SessionAction};

    #[test]
    fn current_session_and_connection_state_choose_actions_independently() {
        use SessionAction::*;
        let mut session = LogonSession {
            id: 2,
            user: "Alex".into(),
            current: true,
            ..Default::default()
        };
        let allowed = |session: &LogonSession| {
            [Connect, Disconnect, Logoff, SendMessage].map(|action| action.available(session))
        };
        assert_eq!(allowed(&session), [false, true, false, false]);
        session.id = 3;
        session.current = false;
        assert_eq!(allowed(&session), [true, true, true, true]);
        session.disconnected = true;
        assert_eq!(allowed(&session), [true, false, true, false]);
    }
}
