//! A message addressed to one logon session, even when the table refreshes.
use super::*;
use argus_core::sessions::LogonSession;
use gpui_kit::component::input::TextareaState;

/// The modal owns the draft. Closing or replacing it releases both edit histories.
pub(in crate::frontend) struct SessionMessage {
    target: LogonSession,
    pub(in crate::frontend) title: Entity<InputState>,
    pub(in crate::frontend) body: Entity<TextareaState>,
    _subscriptions: [Subscription; 2],
}

impl Desktop {
    pub(in crate::frontend) fn open_session_message(
        &mut self,
        session: LogonSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if session.current || session.disconnected || self.overlay.modal.is_some() {
            return;
        }
        self.close_menu(window, cx);
        self.close_select();
        let title = cx.new(|cx| InputState::new(window, cx));
        let body = cx
            .new(|cx| TextareaState::new(window, cx).placeholder(label("shell.users.messageBody")));
        let next = body.clone();
        let subscriptions = [
            cx.subscribe_in(
                &title,
                window,
                move |_, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        next.update(cx, |state, cx| state.focus(window, cx));
                    }
                    window.refresh();
                },
            ),
            cx.subscribe_in(&body, window, |_, _, _: &InputEvent, window, _| {
                window.refresh()
            }),
        ];
        self.present(
            Modal {
                id: 0,
                kind: ModalKind::SessionMessage,
                title: tr!(
                    "shell.users.messageDialog",
                    user = session.user,
                    session = session.id
                ),
                body: Self::session_target(&session),
                args: Value::Null,
                error: None,
                message_form: Some(Rc::new(SessionMessage {
                    target: session,
                    title: title.clone(),
                    body,
                    _subscriptions: subscriptions,
                })),
                ask: None,
                shell: None,
            },
            window,
            cx,
        );
        title.update(cx, |state, cx| state.focus(window, cx));
    }

    pub(super) fn submit_session_message(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.id == id && self.overlay.dialog_leaving.is_none())
            .and_then(|m| m.message_form.as_ref())
        else {
            return;
        };
        let body = form.body.read(cx).value();
        if body.trim().is_empty() {
            return;
        }
        let target = form.target.clone();
        let title = form.title.read(cx).value();
        self.close_overlay(window, cx);
        self.send_session_message(target, title.to_string(), body.to_string(), window, cx);
    }

    pub(super) fn session_message_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let Some(form) = &modal.message_form else {
            return dialog;
        };
        let id = modal.id;
        let p = self.nav.palette;
        let body = form.body.read(cx);
        let focused = body.focus_handle(cx).is_focused(window);
        let empty = body.value().trim().is_empty();
        let message = div()
            .relative()
            .child(
                div()
                    .relative()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.control_face)
                    .when(!focused, |d| d.child(widgets::control_edge(&p)))
                    .child(
                        widgets::textarea(&form.body)
                            .appearance(false)
                            .h(px(110.))
                            .text_size(theme::font(13.))
                            .aria_label(label("shell.users.messageBody")),
                    ),
            )
            .when(focused, |d| d.child(widgets::accent_edge(p.accent, px(2.))))
            .when(self.options.test, |d| {
                d.child(layout::anchor_probe(
                    "session-message-body",
                    self.nav.anchors.clone(),
                ))
            });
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
                        .child(self.dialog_title(modal.title.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_color(p.muted)
                                .child(modal.body.clone()),
                        )
                        .child(self.text_field(
                            &form.title,
                            widgets::input(&form.title),
                            Field::Boxed,
                            label("shell.users.messageTitle").into(),
                            true,
                            window,
                            cx,
                        ))
                        .child(message),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                format!("modal-{id}-send"),
                                label("shell.users.send"),
                                None,
                                Tone::Accent,
                            )
                            .min_w(px(96.))
                            .inert_dimmed(empty)
                            .track_focus(&self.primary_focus(id, cx))
                            .when(self.options.test, |b| {
                                b.child(layout::anchor_probe(
                                    "session-message-send",
                                    self.nav.anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.submit_session_message(id, window, cx)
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
                            .when(self.options.test, |b| {
                                b.child(layout::anchor_probe(
                                    "session-message-cancel",
                                    self.nav.anchors.clone(),
                                ))
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                            ),
                        ),
                ),
            )
    }
}
