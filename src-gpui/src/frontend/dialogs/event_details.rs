//! An event log record in full (`ModalKind::EventDetails`): its level, time,
//! source, event ID and log, and the whole description, which the list shows
//! one line of; a button copies the description.
use super::super::*;
use super::Modal;
use argus_core::eventlog::{EventLevel, EventRecord};
use gpui_kit::component::dialog::Dialog;
use widgets::Tone;

/// What the dialog shows of `record`, as `open_dialog` keeps it: the title,
/// the description as its body and the facts as its arguments.
pub(in crate::frontend) fn dialog_args(record: &EventRecord) -> Value {
    json!({
        "name": record.source,
        "provider": record.provider,
        "level": record.level.as_str(),
        "time": record.time,
        "eventId": record.event_id,
        "log": record.log.as_str(),
        "text": argus_view_logic::events::full_text(record),
    })
}

impl Desktop {
    /// The pane uses the source as its heading and has less room for labels.
    pub(in crate::frontend) fn event_facts(&self, args: &Value, pane: bool) -> AnyElement {
        let p = self.nav.palette;
        let level = EventLevel::ALL
            .into_iter()
            .find(|level| Some(level.as_str()) == args["level"].as_str())
            .unwrap_or_default();
        let dot = self.event_level_color(level);
        let source = text(args, "name");
        let provider = text(args, "provider");
        let mut facts: Vec<(String, AnyElement)> = vec![
            (
                label("events.column.level"),
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(div().size(px(7.)).rounded_full().bg(dot))
                    .child(label(&format!("events.level.{}", level.as_str())))
                    .into_any_element(),
            ),
            (
                label("events.column.time"),
                pages::date_time(number(args, "time")).into_any_element(),
            ),
        ];
        if !pane {
            facts.push((
                label("events.column.source"),
                source.to_owned().into_any_element(),
            ));
        }
        // The provider as recorded, where the source shows it shorter.
        if !provider.is_empty() && provider != source {
            facts.push((
                label("events.details.provider"),
                provider.to_owned().into_any_element(),
            ));
        }
        facts.push((
            label("events.column.eventId"),
            args["eventId"]
                .as_u64()
                .unwrap_or_default()
                .to_string()
                .into_any_element(),
        ));
        facts.push((
            label("events.column.log"),
            label(&format!("events.log.{}", text(args, "log"))).into_any_element(),
        ));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(facts.into_iter().map(|(name, value)| {
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .text_size(theme::font(13.))
                    .child(
                        div()
                            .when(pane, |d| d.w(relative(0.32)))
                            .when(!pane, |d| d.w(px(96.)))
                            .flex_shrink_0()
                            .text_color(p.muted)
                            .child(name),
                    )
                    .child(div().flex_1().min_w_0().text_color(p.ink).child(value))
            }))
            .into_any_element()
    }

    pub(super) fn event_details_dialog(
        &self,
        dialog: Dialog,
        modal: &Modal,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let p = self.nav.palette;
        let id = modal.id;
        let args = &modal.args;
        let grid = self.event_facts(args, false);
        let description = text(args, "text").to_owned();
        let document = scrollbar::fresh_handle("event-description", id);
        let copied = description.clone();
        dialog
            .child(
                self.dialog_body(id).child(
                    div()
                        .pt(px(22.))
                        .px(px(24.))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(self.dialog_title(modal.title.clone()))
                        .child(grid)
                        .child(
                            div()
                                .id(("event-description", id))
                                .track_scroll(&document)
                                .max_h(px(360.))
                                .overflow_y_scroll()
                                .p(px(12.))
                                // The gutter is kept (`scrollbar-gutter: stable`).
                                .pr(px(12. + scrollbar::SIZE))
                                .border_1()
                                .border_color(p.stroke)
                                .rounded(px(6.))
                                .bg(p.layer)
                                .text_size(theme::font(13.))
                                .line_height(relative(1.5))
                                .text_color(if description.is_empty() {
                                    p.faint
                                } else {
                                    p.ink
                                })
                                .child(if description.is_empty() {
                                    label("events.details.noDescription")
                                } else {
                                    description
                                })
                                .child(
                                    scrollbar::scrollbar(
                                        "event-description-scrollbar",
                                        &document,
                                        p.dark,
                                    )
                                    .border(1.),
                                ),
                        ),
                ),
            )
            .footer(
                self.measure(id, 1).child(
                    self.dialog_footer()
                        .child(
                            self.btn(
                                format!("modal-{id}-copy"),
                                label("events.details.copy"),
                                Some("CopyIcon"),
                                Tone::Plain,
                            )
                            .min_w(px(96.))
                            .disabled(copied.is_empty())
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.act(
                                        FrontendAction::Copy(
                                            copied.clone(),
                                            "events.copied.description",
                                        ),
                                        window,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(self.close_button(id, cx)),
                ),
            )
    }
}
