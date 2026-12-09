//! On-demand inspector. Only visible rows are built; sampling never queries it.
use super::*;
use argus_core::inspector::{Kind, Request};
use argus_view_logic::inspector::{cells, headings};
use gpui_kit::base::SelectableText;

impl Desktop {
    pub(in crate::frontend) fn read_inspector(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .as_mut()
            .filter(|m| m.kind == ModalKind::Inspector)
        else {
            return;
        };
        modal.args["tab"] = json!(kind);
        let request = Request {
            pid: modal.args["pid"].as_u64().unwrap_or(0) as u32,
            create_time: argus_core::ProcessBirthMs(
                modal.args["createTime"].as_i64().unwrap_or(-1),
            ),
            kind,
        };
        if self.awaits(&Answer::Inspector) {
            cx.notify();
            return;
        }
        self.overlay.inspector_generation += 1;
        self.held.forget(&Answer::Inspector);
        self.request(
            crate::app_command::AppCommand::InspectProcess(request),
            Some(Answer::Inspector),
            crate::app_command::RequestMeta {
                generation: Some(self.overlay.inspector_generation),
                ..Default::default()
            },
            window,
            cx,
        );
        window.refresh();
        cx.notify();
    }

    pub(super) fn inspector_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let kind: Kind = serde_json::from_value(modal.args["tab"].clone()).unwrap_or_default();
        let report = self
            .held
            .inspector
            .clone()
            .filter(|r| r.request.kind == kind);
        let mut tabs = div().flex().gap(px(8.));
        for tab in [Kind::Handles, Kind::Modules, Kind::Threads] {
            tabs = tabs.child(
                self.btn(
                    format!("inspect-{}", tab.key()),
                    label(&format!("details.inspector.{}", tab.key())),
                    None,
                    if tab == kind {
                        Tone::Accent
                    } else {
                        Tone::Plain
                    },
                )
                .child(layout::anchor_probe(
                    format!("inspect-{}", tab.key()),
                    self.nav.anchors.clone(),
                ))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.read_inspector(tab, window, cx)),
                ),
            );
        }
        let headers = headings(kind);
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(20.))
            .child(self.dialog_title(format!(
                "{} · {} ({})",
                modal.title,
                text(&modal.args, "name"),
                modal.args["pid"]
            )))
            .child(tabs);
        if let Some(report) = report {
            if let Some(error) = &report.error {
                content = content.child(
                    div().text_color(p.danger).child(
                        crate::errors::format_action_error(error)
                            .unwrap_or_else(|| label("details.inspector.unavailable")),
                    ),
                );
            }
            if report.incomplete {
                content = content.child(
                    div()
                        .text_color(p.muted)
                        .child(label("details.inspector.incomplete")),
                );
            }
            content = content.child(div().text_color(p.muted).child(format!(
                "{}: {}",
                label("details.inspector.entries"),
                report.entries.len()
            )));
            let header = div().flex().gap(px(8.)).children(
                headers
                    .iter()
                    .map(|key| div().flex_1().min_w_0().child(label(key))),
            );
            let list = uniform_list(
                "inspector-list",
                report.entries.len(),
                move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
                    range
                        .filter_map(|index| {
                            report.entries.get(index).map(|entry| {
                                div()
                                    .w_full()
                                    .h(px(30.))
                                    .flex()
                                    .gap(px(8.))
                                    .items_center()
                                    .text_size(theme::font(12.))
                                    .children(cells(entry).into_iter().enumerate().map(
                                        |(col, value)| {
                                            div().flex_1().min_w_0().overflow_hidden().child(
                                                SelectableText::new(
                                                    format!("inspect-{index}-{col}"),
                                                    value,
                                                ),
                                            )
                                        },
                                    ))
                            })
                        })
                        .collect::<Vec<_>>()
                },
            )
            .h(px(330.))
            .w_full();
            content = content.child(header).child(list);
        } else {
            content = content.child(div().h(px(330.)).child(label("details.inspector.loading")));
        }
        dialog
            .child(self.dialog_body(modal.id).child(content))
            .footer(
                self.measure(modal.id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                "inspector-copy",
                                label("common.edit.copy"),
                                None,
                                Tone::Plain,
                            )
                            .child(layout::anchor_probe(
                                "inspector-copy",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(report) = &this.held.inspector {
                                    let mut lines = vec![
                                        headings(report.request.kind)
                                            .iter()
                                            .map(|key| label(key))
                                            .collect::<Vec<_>>()
                                            .join("\t"),
                                    ];
                                    lines.extend(
                                        report.entries.iter().map(|entry| cells(entry).join("\t")),
                                    );
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        lines.join("\n"),
                                    ));
                                }
                            })),
                        )
                        .child(
                            self.btn(
                                "inspector-refresh",
                                label("details.inspector.refresh"),
                                None,
                                Tone::Plain,
                            )
                            .child(layout::anchor_probe(
                                "inspector-refresh",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.read_inspector(kind, window, cx),
                            )),
                        )
                        .child(
                            self.btn("inspector-close", label("common.close"), None, Tone::Plain)
                                .track_focus(&self.primary_focus(modal.id, cx))
                                .child(layout::anchor_probe(
                                    "inspector-close",
                                    self.nav.anchors.clone(),
                                ))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_overlay(window, cx)
                                })),
                        ),
                ),
            )
    }
}
