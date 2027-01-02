//! A lane's title row, one line over its plot: what the left axis is of on
//! the left, the reading laid over it, on the right axis, on the right. What
//! moves, changes or removes a lane shows under the pointer, in places kept
//! for it: nothing moves as it comes.
use super::*;

/// The title's value, and the words beside it.
const VALUE: f32 = 13.;
const SMALL: f32 = 12.;

/// Plots as wide as this hold both readings' names and values in every
/// language; in narrower ones they are measured.
const AMPLE: f32 = 560.;
/// What stands around the lane's name and value, and around its overlay's:
/// marks, gaps and what shows under the pointer.
const AROUND_NAME: f32 = 54.;
const AROUND_OVERLAY: f32 = 54.;

impl Desktop {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn history_lane_header(
        &self,
        lane: &Lane,
        draw: &LaneDraw,
        axes: &Axes,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = lane.id;
        let multi = draw.multi;
        let group = lane_group(id);
        // The observation's tabs show their reading in the active lane:
        // marked as a selected row is.
        let active =
            multi && self.perf.history.source == Source::Watch && self.perf.history.active == id;
        let height = title_height(draw.height);
        let mut row = div()
            .flex_none()
            .h(px(height * draw.presence))
            .opacity(draw.presence)
            .overflow_hidden()
            .flex()
            .items_center()
            .relative()
            .rounded(px(6.))
            .when(active, |d| {
                d.bg(p.accent.opacity(theme::SELECTED_TINT))
                    .child(widgets::selection_mark(p.accent))
            });
        // Over the left axis: the grip.
        let gutter = div().w(px(GUTTER)).flex_shrink_0().h_full().flex();
        row = row.child(if multi {
            gutter.child(
                div()
                    .id(("history-grip", id))
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(4.))
                    .cursor_grab()
                    .opacity(0.)
                    .group_hover(group.clone(), |s| s.opacity(1.))
                    .child(icon("GripIcon", p.muted).size(px(14.)))
                    .tooltip(|window, cx| widgets::tooltip(label("history.lane.grip"), window, cx))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.perf.history.lanes_order.press(event.position);
                            this.perf.history.drag = Some(Drag::Lane {
                                id,
                                start: event.position,
                                moved: false,
                            });
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
        } else {
            gutter
        });
        row = row.child(self.history_lane_name(lane, height, cx));
        // The highest and the average, or a pair's parts, and the process
        // laid over the lane: those that do not fit wrap out of sight whole
        // rather than being cut off.
        let mut extras = div()
            .flex_1()
            .min_w_0()
            .h(px(height))
            .overflow_hidden()
            .flex()
            .flex_wrap()
            .items_center()
            // A line high, so that the first of them too wraps away.
            .child(div().w(px(0.)).h_full());
        if let Some(reading) = self.history_reading(&lane.reading) {
            row = row.child(
                self.history_title_value(reading, draw, VALUE, window, cx)
                    .ml(px(4.))
                    .mr(px(12.)),
            );
            extras = extras.children(self.history_title_stats(reading, draw, window, cx));
            extras = extras.children(self.history_title_curve(reading, id, cx));
        }
        row = row
            .child(extras)
            .child(self.history_overlay_title(lane, draw, axes, height, window, cx));
        // Over the right axis: what removes the lane.
        let gutter = div()
            .w(px(GUTTER))
            .flex_shrink_0()
            .h_full()
            .flex()
            .items_center();
        row.child(if multi {
            gutter.child(
                div()
                    .id(("history-lane-remove", id))
                    .relative()
                    .ml(px(4.))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .hover(move |s| s.bg(p.hover_strong))
                    .child(icon("CloseIcon", p.muted).size(px(14.)))
                    .child(layout::anchor_probe(
                        format!("history-lane-remove-{id}"),
                        self.nav.anchors.clone(),
                    ))
                    .tooltip(|window, cx| {
                        widgets::tooltip(label("history.lane.remove"), window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.history_command(Command::RemoveLane(id), window, cx)
                    })),
            )
        } else {
            gutter
        })
        .into_any_element()
    }

    /// Whether the title is too narrow for both readings' names and values:
    /// the overlay's value goes then, before either name is cut off. A click
    /// on the overlay still changes it or takes it off.
    fn history_title_tight(
        &self,
        reading: &Reading,
        overlay: &Reading,
        draw: &LaneDraw,
        window: &Window,
        cx: &App,
    ) -> bool {
        if draw.plot_width >= AMPLE {
            return false;
        }
        let bits = self.history_bits();
        let width = |reading: &Reading, size: f32, weight: FontWeight| {
            let size = theme::font(size);
            let name = slot_width(
                std::slice::from_ref(&reading.long),
                size,
                weight,
                window,
                cx,
            );
            let values = reading.widest_samples(bits);
            let value = slot_width(&values, size, FontWeight::SEMIBOLD, window, cx);
            f32::from(name + value)
        };
        let own = width(reading, VALUE, FontWeight::SEMIBOLD) + AROUND_NAME;
        let other = width(overlay, SMALL, FontWeight::NORMAL) + AROUND_OVERLAY;
        own + other > draw.plot_width
    }

    /// The lane's reading, which a click changes.
    fn history_lane_name(&self, lane: &Lane, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let id = lane.id;
        let (name, color) = self.history_reading(&lane.reading).map_or_else(
            || (lane.reading.clone(), p.muted),
            |reading| (reading.long.clone(), reading.color),
        );
        let current = lane.reading.clone();
        let anchor = format!("history-lane-name-{id}");
        div()
            .id(("history-lane-name", id))
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .pr(px(2.))
            .h(px(height.min(22.)))
            .rounded(px(4.))
            .min_w_0()
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover_strong))
            .child(div().size(px(8.)).rounded(px(2.)).bg(color).flex_shrink_0())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::font(VALUE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
                    .child(name),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .opacity(0.)
                    .group_hover(lane_group(id), |s| s.opacity(1.))
                    .child(icon("ChevronDown", p.muted).size(px(13.))),
            )
            .child(layout::anchor_probe(
                anchor.clone(),
                self.nav.anchors.clone(),
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.perf.history.active = id;
                let menu = ReadingMenu {
                    title: None,
                    current: Some(&current),
                    exclude: &[],
                    pairs: true,
                    none: None,
                    // The presets add their lanes in one place (`history_add_lane`).
                    add: this.perf.history.source == Source::Watch,
                    toggles: false,
                };
                let make = move |reading| Command::Reading(id, reading);
                this.history_open_readings(menu, make, &anchor, window, cx);
            }))
            .into_any_element()
    }

    /// A reading's value now, in a slot as wide as its widest.
    fn history_title_value(
        &self,
        reading: &Reading,
        draw: &LaneDraw,
        size: f32,
        window: &Window,
        cx: &App,
    ) -> Div {
        let bits = self.history_bits();
        let samples = reading.widest_samples(bits);
        let size = theme::font(size);
        let value = self
            .perf
            .history
            .points
            .as_ref()
            .zip(draw.read_index)
            .and_then(|(points, index)| reading.value(points, index))
            .map_or_else(
                || label("format.missing"),
                |value| reading.format(value, bits),
            );
        div()
            .flex_shrink_0()
            .min_w(slot_width(&samples, size, FontWeight::SEMIBOLD, window, cx))
            .text_size(size)
            .text_color(self.nav.palette.ink)
            .font_weight(FontWeight::SEMIBOLD)
            .font_features(theme::tabular())
            .whitespace_nowrap()
            .child(value)
    }

    /// A pair's two values, or the highest and the average of any other
    /// reading over the window shown.
    fn history_title_stats(
        &self,
        reading: &Reading,
        draw: &LaneDraw,
        window: &Window,
        cx: &App,
    ) -> Vec<Div> {
        let p = self.nav.palette;
        let bits = self.history_bits();
        let size = theme::font(SMALL);
        let samples = reading.widest_samples(bits);
        if let Some((first, second)) = &reading.parts {
            let width = slot_width(&samples, size, FontWeight::NORMAL, window, cx);
            let values = self
                .perf
                .history
                .points
                .as_ref()
                .zip(draw.read_index)
                .and_then(|(points, index)| reading.part_values(points, index));
            let part = |name: &String, value: Option<f64>, color: Hsla| {
                div()
                    .flex_shrink_0()
                    .mr(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(size)
                    .text_color(p.muted)
                    .whitespace_nowrap()
                    .child(charts::swatch(color, false, px(12.)))
                    .child(name.clone())
                    .child(
                        div()
                            .min_w(width)
                            .font_features(theme::tabular())
                            .text_color(p.ink)
                            .child(value.map_or_else(
                                || label("format.missing"),
                                |value| reading.format(value, bits),
                            )),
                    )
            };
            return vec![
                part(first, values.map(|v| v.0), reading.color),
                part(second, values.map(|v| v.1), reading.color.opacity(0.5)),
            ];
        }
        let Some((highest, average)) = self.history_window_stats(reading, draw) else {
            return Vec::new();
        };
        let stat = |text: fn(&str) -> String, value: f64| {
            let widest = samples
                .iter()
                .map(|sample| text(sample))
                .collect::<Vec<_>>();
            div()
                .flex_shrink_0()
                .mr(px(10.))
                .min_w(slot_width(&widest, size, FontWeight::NORMAL, window, cx))
                .text_size(size)
                .text_color(p.muted)
                .font_features(theme::tabular())
                .whitespace_nowrap()
                .child(text(&reading.format(value, bits)))
        };
        vec![
            stat(|value| tr!("history.metric.peak", value = value), highest),
            stat(
                |value| tr!("history.metric.average", value = value),
                average,
            ),
        ]
    }

    /// The highest and the average of `reading` in the window shown, as its
    /// curve has them.
    fn history_window_stats(&self, reading: &Reading, draw: &LaneDraw) -> Option<(f64, f64)> {
        let points = draw.points?;
        let (from, to) = (draw.window.0.floor() as i64, draw.window.1.ceil() as i64);
        let end = self.history_curve_end(points);
        let key = reading.main_key();
        let average = points.average(key, from, to, end)?;
        let mut highest = points.highest(key, Part::Mean, from, to, end)?;
        // In buckets, the highest reading inside them, as the band shows it.
        if points.bucket >= BANDED {
            for key in [Some(key), reading.peak.as_deref()].into_iter().flatten() {
                if let Some(high) = points.highest(key, Part::High, from, to, end) {
                    highest = highest.max(high);
                }
            }
        }
        Some((highest, average))
    }

    /// The process laid over the lane, and what takes it off.
    fn history_title_curve(
        &self,
        reading: &Reading,
        id: u64,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.nav.palette;
        let name = self
            .perf
            .history
            .curve
            .clone()
            .filter(|_| reading.process_curve().is_some())?;
        Some(
            div()
                .id(("history-curve", id))
                .flex_shrink_0()
                .mr(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(8.))
                .pr(px(2.))
                .h(px(20.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.stroke_strong)
                .text_size(theme::font(SMALL))
                .child(charts::swatch(p.ink.opacity(0.6), true, px(12.)))
                .child(div().text_color(p.muted).whitespace_nowrap().child(name))
                .child(
                    div()
                        .id(("history-curve-remove", id))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.hover))
                        .child(icon("CloseIcon", p.muted).size(px(12.)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.history_command(Command::Curve(None), window, cx)
                        })),
                )
                .into_any_element(),
        )
    }

    /// The lane's second reading, over its axis on the right: a click changes
    /// it, its × takes it off. Without one, what adds it.
    fn history_overlay_title(
        &self,
        lane: &Lane,
        draw: &LaneDraw,
        axes: &Axes,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let id = lane.id;
        let group = lane_group(id);
        let primary = lane.reading.clone();
        let anchor = format!("history-overlay-{id}");
        let probe = layout::anchor_probe(anchor.clone(), self.nav.anchors.clone());
        let size = theme::font(SMALL);
        let overlay = lane
            .overlay
            .as_deref()
            .and_then(|overlay| self.history_reading(overlay));
        let shape = div()
            .id(("history-overlay", id))
            .relative()
            .flex()
            .items_center()
            .h(px(height.min(22.)))
            .rounded(px(4.))
            .text_size(size)
            .text_color(p.muted)
            .whitespace_nowrap()
            .cursor_pointer()
            .child(probe);
        let Some(overlay) = overlay else {
            return shape
                .flex_shrink_0()
                .gap(px(4.))
                .px(px(6.))
                .opacity(0.)
                .group_hover(group, |s| s.opacity(1.))
                .hover(move |s| s.bg(p.hover_strong).text_color(p.ink))
                .child(icon("PlusIcon", p.muted).size(px(12.)))
                .child(label("history.overlay.add"))
                .tooltip(|window, cx| {
                    widgets::tooltip(label("history.overlay.addTitle"), window, cx)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    let menu = ReadingMenu {
                        title: Some("history.menu.overlayTitle"),
                        current: None,
                        exclude: std::slice::from_ref(&primary),
                        pairs: true,
                        none: None,
                        add: false,
                        toggles: false,
                    };
                    let make = move |reading| Command::Overlay(id, Some(reading));
                    this.history_open_readings(menu, make, &anchor, window, cx);
                }))
                .into_any_element();
        };
        let tight = self
            .history_reading(&lane.reading)
            .is_some_and(|reading| self.history_title_tight(reading, overlay, draw, window, cx));
        // Without the privileged service it has no records: it says so instead.
        let missing = overlay.service && !overlay.recorded;
        let shown = if tight {
            div()
                .flex_shrink_0()
                .children(missing.then(|| icon("ShieldAlertIcon", p.io).size(px(12.))))
        } else if missing {
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.))
                .text_color(p.faint)
                .child(label("history.menu.needsService"))
                .child(icon("ShieldAlertIcon", p.io).size(px(12.)))
        } else {
            let peak = self
                .history_window_stats(overlay, draw)
                .filter(|_| !overlay.is_pair());
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .child(self.history_title_value(overlay, draw, SMALL, window, cx))
                .children(peak.filter(|_| draw.plot_width > 620.).map(|(highest, _)| {
                    let bits = self.history_bits();
                    let text = |value: String| tr!("history.metric.peak", value = value);
                    let widest = overlay
                        .widest_samples(bits)
                        .into_iter()
                        .map(text)
                        .collect::<Vec<_>>();
                    div()
                        .min_w(slot_width(&widest, size, FontWeight::NORMAL, window, cx))
                        .font_features(theme::tabular())
                        .child(text(overlay.format(highest, bits)))
                }))
        };
        let current = overlay.id.clone();
        // Which axis it reads on is plain from its place over it; told where
        // it shares the other one.
        let tip = if axes.shared {
            format!(
                "{} · {}",
                label("history.overlay.change"),
                label("history.overlay.shared")
            )
        } else {
            label("history.overlay.change")
        };
        // Before the name, away from what removes the lane.
        let remove = div()
            .id(("history-overlay-remove", id))
            .relative()
            .size(px(18.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .opacity(0.)
            .group_hover(group, |s| s.opacity(1.))
            .hover(move |s| s.bg(p.hover_strong))
            .child(icon("CloseIcon", p.muted).size(px(12.)))
            .child(layout::anchor_probe(
                format!("history-overlay-remove-{id}"),
                self.nav.anchors.clone(),
            ))
            .tooltip(|window, cx| widgets::tooltip(label("history.overlay.remove"), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.history_command(Command::Overlay(id, None), window, cx)
            }));
        let change = shape
            .flex_shrink(1.)
            .min_w_0()
            .gap(px(6.))
            .px(px(6.))
            .hover(move |s| s.bg(p.hover_strong))
            .child(charts::swatch(overlay.color, false, px(10.)))
            .child(div().min_w_0().truncate().child(overlay.long.clone()))
            .child(shown)
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                let menu = ReadingMenu {
                    title: Some("history.menu.overlayTitle"),
                    current: Some(&current),
                    exclude: std::slice::from_ref(&primary),
                    pairs: true,
                    none: Some(Command::Overlay(id, None)),
                    add: false,
                    toggles: false,
                };
                let make = move |reading| Command::Overlay(id, Some(reading));
                this.history_open_readings(menu, make, &anchor, window, cx);
            }));
        div()
            .flex()
            .flex_shrink(1.)
            .min_w_0()
            .items_center()
            .children((!tight).then_some(remove))
            .child(change)
            .into_any_element()
    }
}

/// A lane as one thing under the pointer.
pub(super) fn lane_group(id: u64) -> SharedString {
    format!("history-lane-{id}").into()
}

/// A title's height in a lane `height` tall: lower where the curve needs the
/// room more.
pub(super) fn title_height(height: f32) -> f32 {
    if height < 110. { 20. } else { HEADER }
}
