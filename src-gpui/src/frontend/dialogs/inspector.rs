//! On-demand inspector, using the page bar's segments and compact table styles.
use super::*;
use argus_core::inspector::{Kind, Request};
use argus_view_logic::inspector::{cells, headings};
use gpui_kit::base::SelectableText;

// Keep identifiers compact; devote the remaining room to object names and paths.
fn column(kind: Kind, index: usize) -> Div {
    let width = match (kind, index) {
        (Kind::Handles, 0) => Some(80.),
        (Kind::Handles, 1) => Some(150.),
        (Kind::Handles, 3) => Some(110.),
        (Kind::Modules, 0) => Some(160.),
        (Kind::Modules, 1) => Some(105.),
        (Kind::Threads, 0 | 2) => Some(65.),
        (Kind::Threads, 1) => Some(145.),
        (Kind::Threads, 3) => Some(75.),
        (Kind::Threads, 4) => Some(105.),
        (Kind::Threads, 5) => Some(135.),
        _ => None,
    };
    let cell = div().h_full().px(px(10.)).flex().items_center().min_w_0();
    match width {
        Some(width) => cell.w(px(width)).flex_shrink_0(),
        None => cell.flex_1(),
    }
}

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
        self.overlay.inspector_scroll = UniformListScrollHandle::new();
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
        let choices = [Kind::Handles, Kind::Modules, Kind::Threads]
            .into_iter()
            .map(|tab| {
                (
                    label(&format!("details.inspector.{}", tab.key())),
                    None,
                    FrontendAction::InspectTab(tab),
                    kind == tab,
                )
            })
            .collect();
        let heading = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .size(px(36.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .bg(p.layer_strong)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("AppIcon", p.muted).size(px(20.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(theme::font(16.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .truncate()
                            .child(text(&modal.args, "name").to_owned()),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(format!("{}  ·  PID {}", modal.title, modal.args["pid"])),
                    ),
            )
            .child(
                self.inspector_tool("inspector-copy", "CopyIcon", label("common.edit.copy"))
                    .inert(report.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(report) = &this.held.inspector {
                            let mut lines = vec![
                                headings(report.request.kind)
                                    .iter()
                                    .map(|key| label(key))
                                    .collect::<Vec<_>>()
                                    .join("\t"),
                            ];
                            lines
                                .extend(report.entries.iter().map(|entry| cells(entry).join("\t")));
                            cx.write_to_clipboard(ClipboardItem::new_string(lines.join("\n")));
                        }
                    })),
            )
            .child(
                self.inspector_tool(
                    "inspector-refresh",
                    "RefreshIcon",
                    label("details.inspector.refresh"),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.read_inspector(kind, window, cx)),
                ),
            );
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .child(self.segments("inspector-tabs", choices, cx));
        let headers = headings(kind);
        let header = div()
            .h(px(32.))
            .w_full()
            .flex()
            .bg(p.layer_strong)
            .border_b_1()
            .border_color(p.stroke)
            .text_size(theme::font(12.))
            .text_color(p.muted)
            .children(headers.iter().enumerate().map(|(index, key)| {
                column(kind, index)
                    .border_r_1()
                    .border_color(p.stroke)
                    .child(div().truncate().child(label(key)))
            }));
        let mut table = div()
            .id("inspector-table")
            .w_full()
            .min_w(px(780.))
            .overflow_hidden()
            .border_1()
            .border_color(p.stroke)
            .rounded(px(6.))
            .bg(p.layer)
            .child(header);
        let status;
        if let Some(report) = report {
            status = format!(
                "{}  {}",
                theme::count(report.entries.len() as f64),
                label("details.inspector.entries")
            );
            if let Some(error) = &report.error {
                table = table.child(
                    div().p(px(12.)).text_color(p.danger).child(
                        crate::errors::format_action_error(error)
                            .unwrap_or_else(|| label("details.inspector.unavailable")),
                    ),
                );
            }
            let scroll = self.overlay.inspector_scroll.clone();
            let base_scroll = scroll.0.borrow().base_handle.clone();
            let list = uniform_list(
                "inspector-list",
                report.entries.len(),
                move |range: std::ops::Range<usize>, _: &mut Window, _: &mut App| {
                    range
                        .filter_map(|index| {
                            report.entries.get(index).map(|entry| {
                                div()
                                    .id(("inspect-row", index))
                                    .w_full()
                                    .h(px(29.))
                                    .flex()
                                    .items_center()
                                    .border_b_1()
                                    .border_color(p.stroke.opacity(0.35))
                                    .text_size(theme::font(12.))
                                    .text_color(p.ink)
                                    .hover(move |style| style.bg(p.hover))
                                    .children(cells(entry).into_iter().enumerate().map(
                                        |(col, value)| {
                                            column(kind, col).overflow_hidden().child(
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
            .h(px(290.))
            .w_full()
            .track_scroll(&scroll);
            table = table.child(div().relative().child(list).child(scrollbar::scrollbar(
                "inspector-scrollbar",
                &base_scroll,
                p.dark,
            )));
        } else {
            status = label("details.inspector.loading");
            table = table.child(
                div()
                    .h(px(290.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.faint)
                    .child(status.clone()),
            );
        }
        let mut content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(heading)
            .child(toolbar);
        if self
            .held
            .inspector
            .as_ref()
            .is_some_and(|r| r.request.kind == kind && r.incomplete)
        {
            content = content.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("details.inspector.incomplete")),
            );
        }
        content = content.child(
            div()
                .id("inspector-horizontal")
                .overflow_x_scroll()
                .child(table),
        );
        dialog
            .child(self.dialog_body(modal.id).child(content))
            .footer(
                self.measure(modal.id, 1).child(
                    self.dialog_footer()
                        .child(
                            div()
                                .flex_1()
                                .text_size(theme::font(12.))
                                .text_color(p.faint)
                                .child(status),
                        )
                        .child(
                            self.btn("inspector-close", label("common.close"), None, Tone::Plain)
                                .min_w(px(80.))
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

    fn inspector_tool(
        &self,
        id: &'static str,
        glyph: &str,
        name: String,
    ) -> gpui_kit::base::Button {
        let tip = name.clone();
        self.btn_small_glyph(id, "", glyph, 15., Tone::Ghost)
            .size(px(28.))
            .accessibility_label(name)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .child(layout::anchor_probe(id, self.nav.anchors.clone()))
    }
}
