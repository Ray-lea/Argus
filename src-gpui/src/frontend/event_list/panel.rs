//! A single selection follows the visible event rows, not the backing log:
//! filtering a record out must not leave its description on screen.
use super::*;
use argus_core::eventlog::EventRecord;
use gpui_kit::base::SelectableText;
use std::hash::{DefaultHasher, Hash, Hasher};

impl Desktop {
    pub(in crate::frontend) fn event_for_key(&self, key: &str) -> Option<&Arc<EventRecord>> {
        self.process
            .rows
            .iter()
            .find(|row| row.key == key)?
            .event_info()
    }

    pub(in crate::frontend) fn event_details_pane(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        // Keep the outgoing record only for the lifetime of the pane. Switching
        // to the overview as soon as the selection clears would flash it on exit.
        let selected = self
            .details_target()
            .and_then(|key| self.event_for_key(key));
        let closing = selected.is_none() && self.details_panel().mode != DetailsMode::Open;
        let last = window.use_keyed_state("event-pane-record", cx, |_, _| None::<Arc<EventRecord>>);
        if !closing {
            last.update(cx, |record, _| *record = selected.cloned());
        }
        let selected = last.read(cx).as_deref();
        let mut hash = DefaultHasher::new();
        selected
            .map(|e| (e.log, e.record_id, e.time))
            .hash(&mut hash);
        let scroll = scrollbar::fresh_handle("event-panel", hash.finish());
        let content = match selected {
            Some(record) => self.event_body(record, cx),
            None => self.event_overview(cx),
        };
        div()
            .id("event-panel")
            .relative()
            .flex_shrink_0()
            .w(px(self.details_display_width(window)))
            .h_full()
            .border_l_1()
            .border_color(p.stroke)
            .text_size(theme::font(13.))
            .text_color(p.ink)
            .line_height(relative(1.45))
            .aria_label(label("shell.details.label"))
            .child(
                div()
                    .id("event-panel-scroll")
                    .track_scroll(&scroll)
                    .size_full()
                    .overflow_y_scroll()
                    .p(px(16.))
                    .pr(px(16. + scrollbar::SIZE))
                    .child(content)
                    .child(scrollbar::scrollbar(
                        "event-panel-scrollbar",
                        &scroll,
                        p.dark,
                    )),
            )
            .child(self.details_splitter(window, cx))
            .when(closing, |d| d.child(div().absolute().inset_0().occlude()))
            .into_any_element()
    }

    fn event_body(&self, record: &EventRecord, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let args = dialogs::event_details::dialog_args(record);
        let description = text(&args, "text").to_owned();
        let facts = self.event_facts(&args, true);
        let actions = div()
            .flex()
            .flex_shrink_0()
            .gap(px(2.))
            .child(self.details_icon_button(
                "open-event",
                "ExternalLinkIcon",
                label("events.details.open"),
                FrontendAction::Dialog("eventDetails".into(), args),
                px(14.),
                cx,
            ))
            .child(
                self.details_icon_button(
                    "copy-event",
                    "CopyIcon",
                    label("events.details.copy"),
                    FrontendAction::Copy(description.clone(), "events.copied.description"),
                    px(14.),
                    cx,
                )
                .disabled(description.is_empty())
                .relative()
                .child(layout::anchor_probe("copy-event", self.nav.anchors.clone())),
            )
            .child(self.details_icon_button(
                "deselect-event",
                "DismissIcon",
                label("details.deselect"),
                FrontendAction::Select(String::new()),
                px(14.),
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(16.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(SelectableText::new("event-source", record.source.clone())),
                    )
                    .child(actions),
            )
            .child(facts)
            .child(
                div()
                    .border_t_1()
                    .border_color(p.stroke)
                    .pt(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(label("events.column.message")),
                    )
                    .when(description.is_empty(), |d| {
                        d.text_color(p.faint)
                            .child(label("events.details.noDescription"))
                    })
                    .when(!description.is_empty(), |d| {
                        d.child(SelectableText::new("event-message", description))
                    }),
            )
            .into_any_element()
    }

    /// In always-open mode the level shortcuts share the header's filter,
    /// including the choice that clears it without disturbing other filters.
    fn event_overview(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let filter = tables::column_filter(Page::Events, "level").expect("event level filter");
        let active = self
            .table_chrome
            .filters
            .get(filter.preference)
            .map_or("all", String::as_str);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_color(p.muted)
                    .pb(px(10.))
                    .child(label("events.details.select")),
            )
            .child(
                div()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(label("events.column.level")),
            )
            .children(filter.choices.iter().map(|&(choice, name)| {
                let level = EventLevel::ALL
                    .into_iter()
                    .find(|level| level.as_str() == choice);
                let count = self.net_lists.events.as_ref().map(|read| {
                    level.map_or_else(
                        || read.levels.iter().sum(),
                        |level| read.levels[level as usize],
                    )
                });
                let count = count.map_or_else(|| "—".to_owned(), |n| theme::count(n as f64));
                let selected = active == choice;
                let id = format!("event-level-{choice}");
                Button::new(id.clone())
                    .relative()
                    .selected(selected)
                    .accessibility_label(format!("{} {count}", label(name)))
                    .flex()
                    .justify_start()
                    .items_center()
                    .gap(px(8.))
                    .p(px(8.))
                    .rounded(px(4.))
                    .when(selected, |b| b.bg(p.accent.opacity(0.14)))
                    .hover(move |s| s.bg(p.hover))
                    .child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .when_some(level, |d, level| d.bg(self.event_level_color(level))),
                    )
                    .child(div().flex_1().min_w_0().child(label(name)))
                    .child(
                        div()
                            .text_color(if selected { p.accent } else { p.muted })
                            .child(count),
                    )
                    .child(layout::anchor_probe(id, self.nav.anchors.clone()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(
                            FrontendAction::SetFilter {
                                preference: filter.preference,
                                choice: choice.into(),
                            },
                            window,
                            cx,
                        );
                    }))
            }))
            .into_any_element()
    }
}
