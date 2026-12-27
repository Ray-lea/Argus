//! Both entry points capture an exact row before any sorting/filtering changes.
use super::*;
use crate::app_command::{AppCommand, AppReply, PendingCommand, RequestMeta};
use argus_core::handle_close::{Report as CloseReport, Request as CloseRequest, Status};
use gpui_kit::component::dialog::Dialog;
use widgets::{ToastKind, Tone};

pub(super) fn result_key(status: Status) -> &'static str {
    match status {
        Status::Closed => "closed",
        Status::Unknown => "unknown",
        Status::Changed | Status::Gone => "changed",
        Status::Expired => "expired",
        Status::StandardOnly => "workerUnavailable",
        Status::AccessDenied | Status::Protected => "accessRestricted",
        Status::Unsupported => "unsupported",
        Status::Busy | Status::Unavailable | Status::Ambiguous => "unavailable",
    }
}

pub(super) fn visible(value: &str) -> String {
    value
        .chars()
        .flat_map(|ch| {
            if ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ch.escape_unicode().collect::<Vec<_>>()
            } else {
                vec![ch]
            }
        })
        .collect()
}

impl Desktop {
    pub(in crate::frontend) fn handle_menu(
        &mut self,
        request: CloseRequest,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Freeze the row's owner while opening the menu. The snapshot path is
        // for display only; a live verification must still authorize saving.
        let image = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .processes
                .iter()
                .find(|p| {
                    !p.stale
                        && p.pid == request.process.pid
                        && p.create_time == request.process.create_time
                })?
                .path
                .as_deref()
                .filter(|path| argus_core::handle_rules::full_image(path))
        });
        let selection = json!({ "request": request, "selectedImage": image });
        self.open_popup_at(
            vec![
                MenuItem::new(
                    label("details.inspector.closeHandle.menu"),
                    FrontendAction::Dialog("closeHandle".into(), json!({ "request": request })),
                )
                .danger(),
                MenuItem::new(
                    label("details.inspector.handleRules.add"),
                    FrontendAction::Dialog("handleRule".into(), selection),
                ),
            ],
            position,
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn prepare_handle_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == ModalKind::CloseHandle)
        else {
            return;
        };
        let id = modal.id;
        let Ok(request) = serde_json::from_value::<CloseRequest>(modal.args["request"].clone())
        else {
            self.held.handle_close = Some(CloseReport::finished(Status::Unavailable));
            return;
        };
        self.held.forget(&Answer::HandleClose);
        self.request(
            AppCommand::PrepareHandleClose(request),
            Some(Answer::HandleClose),
            RequestMeta {
                inspector_opening: Some(id),
                ..Default::default()
            },
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn commit_handle_close(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Escape/cancel starts an animation. Its button may still receive
        // input until the modal is removed and the ticket released.
        if self.awaits(&Answer::HandleClose) || self.overlay.dialog_leaving.is_some() {
            return;
        }
        let Some(modal) = self
            .overlay
            .modal
            .as_ref()
            .filter(|m| m.kind == ModalKind::CloseHandle && !boolean(&m.args, "submitted"))
        else {
            return;
        };
        let id = modal.id;
        let Some(CloseReport::Prepared { ticket, details }) = self.held.handle_close.clone() else {
            return;
        };
        if serde_json::to_value(&details.request).ok().as_ref() != Some(&modal.args["request"]) {
            return;
        }
        if let Some(modal) = self.overlay.modal.as_mut() {
            modal.args["submitted"] = json!(true);
        }
        self.held.forget(&Answer::HandleClose);
        self.request(
            AppCommand::CloseHandle { ticket },
            Some(Answer::HandleClose),
            RequestMeta {
                inspector_opening: Some(id),
                ..Default::default()
            },
            window,
            cx,
        );
    }

    pub(in crate::frontend) fn release_handle_close(
        &mut self,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ticket) = modal.args["ticket"].as_u64() {
            self.request(
                AppCommand::CancelHandleClose { ticket },
                None,
                RequestMeta::default(),
                window,
                cx,
            );
        }
        self.held.forget(&Answer::HandleClose);
    }

    /// Own every reply, including transport failures and replies to closed dialogs.
    pub(in crate::frontend) fn finish_handle_close(
        &mut self,
        command: &PendingCommand,
        opening: Option<u64>,
        result: &Result<AppReply, crate::app_command::HostActionError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let closing = matches!(command, PendingCommand::Unit("close_handle"));
        let report = match result {
            Ok(AppReply::HandleClose(report)) => report.clone(),
            _ => CloseReport::finished(if closing {
                Status::Unknown
            } else {
                Status::Unavailable
            }),
        };
        let owner = self
            .overlay
            .modal
            .iter_mut()
            .chain(&mut self.overlay.below)
            .find(|m| m.kind == ModalKind::CloseHandle && Some(m.id) == opening);
        let Some(modal) = owner else {
            if let CloseReport::Prepared { ticket, .. } = report {
                self.request(
                    AppCommand::CancelHandleClose { ticket },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
            } else if closing && let CloseReport::Finished { outcome } = report {
                self.notify_toast(
                    if outcome.status == Status::Closed {
                        ToastKind::Success
                    } else {
                        ToastKind::Error
                    },
                    label(&format!(
                        "details.inspector.closeHandle.{}",
                        result_key(outcome.status)
                    )),
                );
            }
            if self.held.handle_close.is_none()
                && !self.awaits(&Answer::HandleClose)
                && self
                    .overlay
                    .modal
                    .as_ref()
                    .is_some_and(|m| m.kind == ModalKind::CloseHandle)
            {
                self.prepare_handle_close(window, cx);
            }
            return;
        };
        if let CloseReport::Prepared { ticket, details } = &report {
            if serde_json::to_value(&details.request).ok().as_ref() != Some(&modal.args["request"])
            {
                self.request(
                    AppCommand::CancelHandleClose { ticket: *ticket },
                    None,
                    RequestMeta::default(),
                    window,
                    cx,
                );
                self.held.handle_close = Some(CloseReport::finished(Status::Changed));
                cx.notify();
                return;
            }
            modal.args["ticket"] = json!(ticket);
        }
        self.held.handle_close = Some(report);
        window.refresh();
        cx.notify();
    }

    pub(in crate::frontend::dialogs) fn handle_close_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let report = self.held.handle_close.as_ref();
        let prepared = matches!(report, Some(CloseReport::Prepared { .. }));
        let pending = self.awaits(&Answer::HandleClose);
        let mut content = div()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.dialog_title(label("details.inspector.closeHandle.menu")));
        if let Some(CloseReport::Prepared { details, .. }) = report {
            let request = &details.request;
            let scope = format!(
                "{}\nPID: {}  ·  FILETIME: {}\n{}  ·  0x{:X}  ·  0x{:08X}\n{}",
                visible(&details.image),
                request.process.pid,
                details.birth_ticks,
                request.object_type,
                request.value,
                request.access,
                visible(&request.name)
            );
            content = content
                .child(
                    div()
                        .text_size(theme::font(12.))
                        .text_color(p.muted)
                        .child(scope),
                )
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.danger)
                        .child(label("details.inspector.closeHandle.warning")),
                );
        } else {
            let (key, code) = match report {
                Some(CloseReport::Finished { outcome }) => (
                    format!(
                        "details.inspector.closeHandle.{}",
                        result_key(outcome.status)
                    ),
                    outcome.code,
                ),
                _ => ("details.inspector.loading".into(), None),
            };
            content = content
                .child(div().text_size(theme::font(13.)).child(label(&key)))
                .when_some(code, |d, code| d.child(format!("0x{code:08X}")));
        }
        dialog.child(self.dialog_body(id).child(content)).footer(
            self.measure(id, 1).child(
                self.dialog_footer()
                    .when(prepared, |d| {
                        d.child(
                            self.btn(
                                format!("modal-{id}-confirm"),
                                label("details.inspector.closeHandle.menu"),
                                None,
                                Tone::Danger,
                            )
                            .disabled(pending)
                            .track_focus(&self.primary_focus(id, cx))
                            .when(self.options.test, |b| {
                                b.child(layout::anchor_probe(
                                    "close-handle-confirm",
                                    self.nav.anchors.clone(),
                                ))
                            })
                            .on_click(cx.listener(
                                |this, _, window, cx| this.commit_handle_close(window, cx),
                            )),
                        )
                    })
                    .child(
                        self.btn(
                            format!("modal-{id}-cancel"),
                            label(if prepared || pending {
                                "common.cancel"
                            } else {
                                "common.close"
                            }),
                            None,
                            Tone::Plain,
                        )
                        .disabled(pending && boolean(&modal.args, "submitted"))
                        .when(self.options.test, |b| {
                            b.child(layout::anchor_probe(
                                "close-handle-cancel",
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

#[cfg(test)]
mod tests {
    use super::visible;
    #[test]
    fn confirmation_cannot_be_relabelled_by_object_control_characters() {
        assert_eq!(
            visible("Contoso\nPID: 4\u{202e}"),
            "Contoso\\u{a}PID: 4\\u{202e}"
        );
        assert_eq!(visible("C:\\Contoso\\数据"), "C:\\Contoso\\数据");
    }
}
