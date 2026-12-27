//! A process detail dialog composed from the page toolbar and table primitives.
use super::*;
use argus_core::inspector::{Kind, Request};
use argus_view_logic::inspector::{export_text, headings};
mod close;
mod results;
mod rules;
mod search;
mod table;
pub(in crate::frontend) use search::Search;
pub(in crate::frontend) use table::InspectionTable;

fn marked(
    text: String,
    filter: &argus_view_logic::inspector::search::Filter,
    p: Palette,
) -> AnyElement {
    let ranges = filter.highlights(&text);
    if ranges.is_empty() {
        return text.into_any_element();
    }
    StyledText::new(text)
        .with_highlights(ranges.into_iter().map(|r| {
            (
                r,
                HighlightStyle {
                    background_color: Some(p.accent.opacity(0.24)),
                    font_weight: Some(theme::LABEL_WEIGHT),
                    ..Default::default()
                },
            )
        }))
        .into_any_element()
}

impl Desktop {
    pub(in crate::frontend::dialogs) fn release_inspection(&mut self) {
        self.held.forget(&Answer::Inspector);
        self.overlay.inspector_table = None;
        self.overlay.inspection_search = Default::default();
        for key in Kind::ALL
            .map(Kind::key)
            .into_iter()
            .chain(["objectQuery", "processQuery"])
        {
            self.overlay.forms.remove(key);
        }
    }

    pub(in crate::frontend) fn read_inspector(
        &mut self,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self
            .overlay
            .modal
            .iter_mut()
            .chain(self.overlay.below.iter_mut())
            .find(|m| m.kind == ModalKind::Inspector)
        else {
            return;
        };
        modal.args["tab"] = json!(kind);
        self.overlay.inspection_search.stale = false;
        self.overlay.inspection_search.locate = None;
        let opening = modal.id;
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
        if !(self.options.fixture.is_some()
            && self
                .held
                .inspector
                .as_ref()
                .is_some_and(|report| report.request == request))
        {
            self.held.forget(&Answer::Inspector);
        }
        self.request(
            crate::app_command::AppCommand::InspectProcess(request),
            Some(Answer::Inspector),
            crate::app_command::RequestMeta {
                generation: Some(self.overlay.inspector_generation),
                inspector_opening: Some(opening),
                ..Default::default()
            },
            window,
            cx,
        );
        window.refresh();
        cx.notify();
    }

    pub(super) fn inspector_dialog(
        &mut self,
        dialog: Dialog,
        modal: &Modal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Dialog {
        if boolean(&modal.args, "global") {
            return self.object_search_dialog(dialog, modal, window, cx);
        }
        let p = self.nav.palette;
        let kind: Kind = serde_json::from_value(modal.args["tab"].clone()).unwrap_or_default();
        let report = self
            .held
            .inspector
            .clone()
            .filter(|r| r.request.kind == kind);
        let choices = Kind::ALL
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
        // Use the same instance and icon resolution as the process details pane.
        let process = self.snapshot.as_deref().and_then(|s| {
            s.processes.iter().find(|p| {
                Some(p.pid as u64) == modal.args["pid"].as_u64()
                    && Some(p.create_time.0) == modal.args["createTime"].as_i64()
            })
        });
        let image = process
            .map(|process| self.details_process_icon(process, window, cx))
            .unwrap_or_else(|| icon("AppIcon", p.muted).size(px(32.)).into_any_element());
        let heading = div().flex().items_center().gap(px(12.)).child(image).child(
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
                        .child(format!("{} · PID {}", modal.title, modal.args["pid"])),
                ),
        );
        // Actions belong beside the view switch, as on Argus's page bars.
        let toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(self.segments("inspector-tabs", choices, cx))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        self.tool_face("inspector-copy", "", Some("CopyIcon"), false)
                            .accessibility_label(label("common.edit.copy"))
                            .inert_dimmed(report.is_none())
                            .tooltip(|window, cx| {
                                widgets::tooltip(label("common.edit.copy"), window, cx)
                            })
                            .child(layout::anchor_probe(
                                "inspector-copy",
                                self.nav.anchors.clone(),
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(report) = &this.held.inspector {
                                    let headers = headings(report.request.kind)
                                        .iter()
                                        .map(|key| label(key))
                                        .collect::<Vec<_>>();
                                    let text = export_text(report, &headers);
                                    this.copy_text(text, label("details.inspector.title"), cx);
                                }
                            })),
                    )
                    .child(
                        self.tool_button(
                            "inspector-refresh",
                            "",
                            Some("RefreshIcon"),
                            FrontendAction::InspectTab(kind),
                            false,
                            cx,
                        )
                        .accessibility_label(label("details.inspector.refresh"))
                        .tooltip(|window, cx| {
                            widgets::tooltip(label("details.inspector.refresh"), window, cx)
                        })
                        .child(layout::anchor_probe(
                            "inspector-refresh",
                            self.nav.anchors.clone(),
                        )),
                    ),
            );
        let input = self.overlay.forms[kind.key()].clone();
        let field = self.text_field(
            &input,
            widgets::input(&input).cleanable(true),
            label("shell.search.short").into(),
            true,
            window,
            cx,
        );
        let table = self.inspection_table(kind, report.clone(), window, cx);
        let mut filters = div().flex().items_center().gap(px(10.)).child(
            div()
                .flex_1()
                .min_w_0()
                .child(field)
                .child(layout::anchor_probe(
                    "inspector-search",
                    self.nav.anchors.clone(),
                )),
        );
        let search = &self.overlay.inspection_search;
        let visible = search.visible;
        if kind == Kind::Handles {
            let mut options = vec![label("details.inspector.allTypes")];
            options.extend(
                search
                    .types
                    .iter()
                    .map(|(name, count)| format!("{name} ({count})")),
            );
            let mut names = search
                .types
                .iter()
                .map(|(s, _)| s.clone())
                .collect::<Vec<_>>();
            if let Some(t) = &search.object_type
                && !names.contains(t)
            {
                names.push(t.clone());
                options.push(format!("{t} (0)"));
            }
            let selected = search
                .object_type
                .as_ref()
                .and_then(|t| names.iter().position(|s| s == t))
                .map_or(0, |i| i + 1);
            filters = filters.child(div().w(px(200.)).child(self.select(
                "inspection-type",
                label("details.inspector.type"),
                options,
                Some(selected),
                false,
                move |this, index, window, cx| {
                    this.overlay.inspection_search.object_type =
                        index.checked_sub(1).and_then(|i| names.get(i).cloned());
                    window.refresh();
                    cx.notify();
                },
                cx,
            )));
        }
        let status = report
            .as_ref()
            .map(|r| {
                format!(
                    "{}  {}",
                    if visible == r.entries.len() {
                        theme::count(visible as f64)
                    } else {
                        format!(
                            "{} / {}",
                            theme::count(visible as f64),
                            theme::count(r.entries.len() as f64)
                        )
                    },
                    label("details.inspector.entries")
                )
            })
            .unwrap_or_else(|| label("details.inspector.loading"));
        let mut content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(heading)
            .child(toolbar)
            .child(filters);
        if self.overlay.inspection_search.stale {
            content = content.child(
                div()
                    .text_color(p.muted)
                    .text_size(theme::font(12.))
                    .child(label("details.inspector.stale")),
            );
        }
        if let Some(error) = report.as_ref().and_then(|r| r.error.as_ref()) {
            content = content.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.danger)
                    .child(
                        crate::errors::format_action_error(error)
                            .unwrap_or_else(|| label("details.inspector.unavailable")),
                    ),
            );
        }
        if report.as_ref().is_some_and(|r| r.incomplete) {
            content = content.child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("details.inspector.incomplete")),
            );
        }
        content = content.child(table);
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
}
