//! The reading tabs over the chart, and what opens the reading chooser. A tab shows
//! its reading's value at the moment the page describes, in a slot as wide as
//! the reading's widest value, so that the tabs never move while values
//! change. Clicked, a tab shows its reading in the active lane; its + adds a
//! lane; dragged onto a lane it overlays it there, between lanes it adds one.
use super::lanes::slot_width;
use super::state::Drag;
use super::*;

/// A tab's width besides its name and value: padding, swatch, gaps, the +
/// and the border.
const TAB_PARTS: f32 = 10. + 8. + 7. + 7. + 7. + 18. + 4. + 2.;

/// What the reading chooser is opened for (`chooser`).
pub(super) struct ReadingMenu<'a> {
    /// Its title (a locale key), if it needs one.
    pub(super) title: Option<&'static str>,
    /// The reading shown checked.
    pub(super) current: Option<&'a str>,
    /// Readings left out.
    pub(super) exclude: &'a [String],
    /// Whether readings drawn as two lines (disk, network) may be chosen.
    pub(super) pairs: bool,
    /// A first choice of none, checked while `current` is none.
    pub(super) none: Option<Command>,
    /// Whether each reading's + adds a lane for it.
    pub(super) add: bool,
}

impl Desktop {
    pub(super) fn history_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let bits = self.history_bits();
        let points = self.perf.history.points.as_ref();
        let index = self.history_read_index();
        let lanes = self.perf.history.live_lanes().collect::<Vec<_>>();
        let multi = lanes.len() > 1;
        let active = self.perf.history.active_lane().reading.clone();
        let value_size = theme::font(13.);
        // One line however narrow the window: the tabs that do not fit scroll
        // sideways (the wheel scrolls them there), "More readings" stays at
        // its end.
        let tabs_scroll = window
            .use_keyed_state("history-tabs-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let mut row = div().flex().flex_none().items_center().gap(px(4.));
        let ids = self.history_tab_ids();
        let tabs_shown = ids
            .iter()
            .filter_map(|id| self.history_reading(id))
            .map(|reading| {
                let slot = slot_width(
                    &reading.widest_samples(bits),
                    value_size,
                    FontWeight::SEMIBOLD,
                    window,
                    cx,
                );
                let name = theme::text_width(&reading.name, theme::font(13.), window, cx);
                (reading, slot, name)
            })
            .collect::<Vec<_>>();
        // Where the tabs with their values do not fit the line, they leave the
        // values to the lanes' titles; only then do any left over scroll.
        // (The room is the line's as laid out last: it does not change with
        // the tabs.)
        let room = tabs_scroll.bounds().size.width;
        let natural = tabs_shown
            .iter()
            .map(|(_, slot, name)| f32::from(*slot + *name) + TAB_PARTS)
            .sum::<f32>()
            + 4. * tabs_shown.len().saturating_sub(1) as f32;
        let compact = room > px(0.) && natural > f32::from(room);
        for (reading, width, _) in tabs_shown {
            let id = &reading.id;
            let shown = lanes.iter().any(|lane| lane.reading == *id);
            let overlaid = lanes
                .iter()
                .any(|lane| lane.overlay.as_deref() == Some(id.as_str()));
            let current = multi && active == *id;
            let value = points
                .zip(index)
                .and_then(|(points, index)| reading.value(points, index))
                .map(|v| reading.format(v, bits))
                .unwrap_or_else(|| label("format.missing"));
            let reading_id = id.clone();
            let add_id = id.clone();
            let show_id = id.clone();
            let group = SharedString::from(format!("history-tab-{id}"));
            // Shown in a lane: tinted in its colour. The active lane's reading
            // (with several lanes) is ringed 2 px wide, an overlaid one
            // outlined in dashes, both in the reading's own colour (3:1 and
            // more against the page). The 1 px border is always there, so that
            // no state moves the tabs; the ring lies over it.
            let border = if overlaid && !current {
                reading.color
            } else {
                gpui_kit::gpui::transparent_black()
            };
            row = row.child(
                div()
                    .id(group.clone())
                    // A press starts a drag, which shows the reading as it ends.
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if matches!(event, ClickEvent::Keyboard(_)) {
                            this.history_command(Command::Show(show_id.clone()), window, cx);
                        }
                    }))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .pl(px(10.))
                    .pr(px(4.))
                    .h(px(30.))
                    .relative()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(border)
                    .when(overlaid && !current, |d| d.border_dashed())
                    .when(current, |d| {
                        // Over the border: children start inside it.
                        d.child(
                            div()
                                .absolute()
                                .top(px(-1.))
                                .bottom(px(-1.))
                                .left(px(-1.))
                                .right(px(-1.))
                                .rounded(px(6.))
                                .border_2()
                                .border_color(reading.color),
                        )
                    })
                    .text_color(if shown { p.ink } else { p.muted })
                    .when(shown, |d| d.bg(reading.color.opacity(0.15)))
                    .when(!shown, |d| d.hover(move |s| s.bg(p.hover_strong)))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(8.))
                            .rounded(px(2.))
                            .bg(reading.color)
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .text_size(theme::font(13.))
                            .whitespace_nowrap()
                            .child(reading.name.clone()),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .min_w(width)
                                .text_right()
                                .text_size(value_size)
                                .when(reading.recorded, |d| {
                                    d.text_color(p.ink).font_weight(FontWeight::SEMIBOLD)
                                })
                                .when(!reading.recorded, |d| d.text_color(p.faint))
                                .font_features(theme::tabular())
                                .whitespace_nowrap()
                                .child(value),
                        )
                    })
                    .child(
                        // Shown on hover, its room kept so that the tabs stay put.
                        div()
                            .id(SharedString::from(format!("history-tab-add-{id}")))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .opacity(0.)
                            .group_hover(group, |s| s.opacity(1.))
                            .hover(move |s| s.bg(p.hover_strong))
                            .child(icon("PlusIcon", p.muted).size(px(12.)))
                            .tooltip(|window, cx| {
                                widgets::tooltip(label("history.tab.add"), window, cx)
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.history_command(Command::AddLane(add_id.clone()), window, cx)
                            })),
                    )
                    .tooltip(|window, cx| widgets::tooltip(label("history.tab.title"), window, cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.perf.history.drag = Some(Drag::Reading {
                                id: reading_id.clone(),
                                start: event.position,
                                at: event.position,
                                moved: false,
                                target: None,
                            });
                            cx.notify();
                        }),
                    )
                    .map(|d| self.pressable(d, reading.name.clone())),
            );
        }
        let exclude = ids.clone();
        let wheel_scroll = tabs_scroll.clone();
        let tabs = div()
            .id("history-tabs")
            .flex_1()
            .min_w_0()
            .flex()
            .track_scroll(&tabs_scroll)
            .map(|tabs| scrollbar::follows_focus(tabs, &tabs_scroll, Axis::Horizontal))
            .overflow_x_scroll()
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                // An upright wheel moves the tabs along while they overflow,
                // a page at a time by the strip's width.
                let max = wheel_scroll.max_offset().x;
                let width = wheel_scroll.bounds().size.width;
                let delta = event.pixel_delta_in(
                    window.line_height(),
                    size(width, width),
                    window.scale_factor(),
                );
                if max <= px(0.) || delta.y == px(0.) || delta.x != px(0.) {
                    return;
                }
                let offset = wheel_scroll.offset();
                let x = (offset.x + delta.y).clamp(-max, px(0.));
                if x != offset.x {
                    wheel_scroll.set_offset(point(x, offset.y));
                    cx.stop_propagation();
                    this.history_redraw(window, cx);
                }
            }))
            .child(row);
        let row = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .child(tabs);
        let row = row.child(
            div()
                .id("history-tab-more")
                .flex_shrink_0()
                .relative()
                .flex()
                .items_center()
                .gap(px(4.))
                .px(px(10.))
                .h(px(30.))
                .rounded(px(6.))
                .text_size(theme::font(13.))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover_strong).text_color(p.ink))
                .child(label("history.tab.more"))
                .child(icon("ChevronDown", p.muted).size(px(13.)))
                .child(layout::anchor_probe(
                    "history-tab-more",
                    self.nav.anchors.clone(),
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let current = this.perf.history.active_lane().reading.clone();
                    let menu = ReadingMenu {
                        title: Some("history.menu.showTitle"),
                        current: Some(&current),
                        exclude: &exclude,
                        pairs: true,
                        none: None,
                        add: true,
                    };
                    this.history_open_readings(menu, Command::Show, "history-tab-more", window, cx);
                }))
                .map(|d| self.pressable(d, label("history.tab.more"))),
        );
        row.child(self.history_add_lane(cx)).into_any_element()
    }
}
