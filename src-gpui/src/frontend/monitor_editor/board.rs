//! The page of groups: a box for each group of readings that stand together
//! on the monitor, a line for each value in it, and under them the readings
//! not shown. Everything on it is dragged as on the stage (`arrange`), from
//! either to the other, and opens the same cards.
use super::arrange::{Shelf, Subject};
use super::card::About;
use super::content::sensors_bar;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::metric_color;

/// The least a box is wide, and how far they are apart.
const BOX: f32 = 226.;
const APART: f32 = 10.;
/// A value's line in it.
const LINE: f32 = 30.;

/// How many boxes stand beside each other in `room`.
fn boxes_across(room: f32) -> u16 {
    ((room + APART) / (BOX + APART)).floor().max(1.) as u16
}

impl Desktop {
    /// The groups of `monitor` and what it could show as well, in `room`.
    pub(super) fn group_cards(
        &self,
        monitor: Monitor,
        room: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let shelves = self.shelves(monitor);
        let (chosen, _) = self.monitor_readings(monitor);
        let mut cards = Vec::new();
        cards.extend(self.chosen_sensor_bar(sensors_bar(monitor), chosen, cx));
        let ways = self.grouping_chips(monitor, cx);
        let mut boxes = shelves
            .iter()
            .map(|shelf| self.group_box(monitor, shelf, cx))
            .collect::<Vec<_>>();
        boxes.push(self.new_box());
        let boxes = div()
            .grid()
            .grid_cols(boxes_across(room))
            .gap(px(APART))
            .children(boxes)
            .into_any_element();
        let note = label("components.editor.group.note");
        cards.push(self.headed(note, vec![ways], boxes));
        if !self.unshown(monitor).is_empty() {
            let chips = self.unshown_chips(monitor, "board-add", cx);
            let heading = label("components.editor.group.unshown");
            cards.push(self.headed(heading, Vec::new(), chips));
        }
        cards
    }

    /// What groups the readings anew: a group a device, or what they tell.
    fn grouping_chips(&self, monitor: Monitor, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let now = self.grouped_by(monitor);
        let chips = [("device", false), ("use", true)].map(|(name, by_use)| {
            let id = SharedString::from(format!("group-by-{name}"));
            let on = now == Some(by_use);
            self.btn_small(
                id.clone(),
                label(&format!("components.editor.group.by.{name}")),
                None,
                Tone::Plain,
            )
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .when(on, |chip| {
                chip.border_color(p.accent).bg(p.accent.opacity(0.12))
            })
            .children(self.editor_anchor(id))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.group_by(by_use, window, cx);
            }))
        });
        div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .children(chips)
            .into_any_element()
    }

    /// The box of one group.
    fn group_box(&self, monitor: Monitor, shelf: &Shelf, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let what = Subject::Group(shelf.id.clone());
        let dragged = self.dragged().is_some_and(|lifting| lifting.what == what);
        let open = self.editor.card.as_ref().is_some_and(|c| c.is_of(&what));
        let title = self.titled(monitor, shelf);
        let name = if title.is_empty() {
            shelf.title.clone()
        } else {
            title
        };
        let anchor = SharedString::from(format!("board-head-{}", shelf.id));
        let head = Button::new(anchor.clone())
            .relative()
            .w_full()
            .h(px(34.))
            .px(px(8.))
            .gap(px(6.))
            .justify_start()
            .rounded_t(px(6.))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .hover(move |head| head.bg(p.control_hover))
            .cursor_grab()
            .child(icon("GripIcon", p.faint).size(px(13.)).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(name.clone()),
            )
            .child(icon("ChevronRight", p.faint).size(px(12.)).flex_none());
        let head = self.holds(head, what.clone(), what, name, anchor, cx);
        let lines = shelf.items.iter().map(|item| {
            let what = Subject::Reading(item.reading.clone());
            let opens = Subject::Reading(item.saved.clone());
            let open = self.editor.card.as_ref().is_some_and(|c| c.is_of(&opens));
            let dragged = dragged || self.drags(&item.reading);
            let anchor = SharedString::from(format!("board-{}", item.reading.text()));
            let line = Button::new(anchor.clone())
                .relative()
                .w_full()
                .h(px(LINE))
                .px(px(9.))
                .gap(px(8.))
                .justify_start()
                .text_size(theme::font(13.))
                .line_height(theme::line_height())
                .text_color(p.ink)
                .when(open, |line| line.bg(p.accent.opacity(0.12)))
                .hover(move |line| line.bg(p.control_hover))
                .cursor_grab()
                .when(dragged, |line| line.opacity(0.4))
                .child(
                    div()
                        .flex_none()
                        .w(px(3.))
                        .h(px(14.))
                        .rounded(px(1.5))
                        .bg(metric_color(item.reading.metric, p)),
                )
                .child(div().flex_1().min_w_0().truncate().child(item.name.clone()))
                .child(
                    div()
                        .flex_none()
                        .max_w(relative(0.5))
                        .truncate()
                        .text_color(if item.quiet { p.faint } else { p.muted })
                        .font_features(theme::tabular())
                        .child(item.value.clone()),
                );
            let name = self.full_name(&item.reading);
            self.holds(line, what, opens, name, anchor, cx)
        });
        let lines = lines.collect::<Vec<_>>();
        let id = SharedString::from(format!("board-group-{}", shelf.id));
        div()
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .pb(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(if open { p.accent } else { p.stroke })
            .bg(p.layer)
            .when(dragged, |group| group.opacity(0.4))
            .child(head)
            .children(lines)
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .into_any_element()
    }

    /// Where a reading is let go for a group of its own.
    fn new_box(&self) -> AnyElement {
        let p = self.nav.palette;
        let over = self.dragged().is_some_and(|lifting| lifting.last);
        div()
            .relative()
            .min_w_0()
            .min_h(px(72.))
            .p(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(7.))
            .border_1()
            .border_dashed()
            .border_color(if over { p.accent } else { p.stroke_strong })
            .when(over, |new| new.bg(p.accent.opacity(0.1)))
            .text_size(theme::font(12.))
            .text_color(if over { p.ink } else { p.muted })
            .text_center()
            .child(label("components.editor.group.new"))
            .child(anchor_probe("board-new", self.nav.anchors.clone()))
            .into_any_element()
    }

    /// A chip for each reading `monitor` could show as well, known to tests
    /// by `prefix`: a click adds it, and it can be dragged to its place.
    pub(super) fn unshown_chips(
        &self,
        monitor: Monitor,
        prefix: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chips = self.unshown(monitor).into_iter().map(|reading| {
            let id = SharedString::from(format!("{prefix}-{}", reading.text()));
            let name = self.full_name(&reading);
            let chip = self
                .btn_small(id.clone(), name, Some("PlusIcon"), Tone::Plain)
                .relative()
                .h(px(parts::CHIP))
                .flex_none()
                .max_w_full()
                .children(self.editor_anchor(id));
            self.droppable(chip, reading.clone(), cx)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if !this.click_dropped(event) {
                        this.add_reading(&reading, window, cx);
                    }
                }))
        });
        let chips = chips.collect::<Vec<_>>();
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(chips)
            .into_any_element()
    }

    /// ＋ on the stage: a card with the readings not shown, and where what is
    /// dragged gets a group of its own after the others.
    pub(super) fn plus(&self, cx: &mut Context<Self>) -> Button {
        let p = self.nav.palette;
        let tip = label("components.editor.group.add");
        let over = self.dragged().is_some_and(|lifting| lifting.last);
        Button::new("editor-plus")
            .absolute()
            .rounded(px(5.))
            .border_1()
            .border_dashed()
            .border_color(hsla(0., 0., 1., if over { 1. } else { 0.6 }))
            .bg(if over {
                p.accent
            } else {
                hsla(0., 0., 0.05, 0.6)
            })
            .hover(|plus| plus.bg(hsla(0., 0., 0.05, 0.85)))
            .accessibility_label(tip.clone())
            .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
            .track_focus(&self.focus_for("editor-plus", cx))
            .focus_visible(move |plus| plus.border_color(p.accent))
            .child(icon("PlusIcon", hsla(0., 0., 1., 0.94)).size(px(12.)))
            .child(anchor_probe("editor-plus", self.nav.anchors.clone()))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                let keyboard = matches!(event, ClickEvent::Keyboard(_));
                let anchor = "editor-plus".into();
                this.open_card(About::Unshown, anchor, keyboard, window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::boxes_across;

    #[test]
    fn as_many_boxes_stand_beside_each_other_as_have_room() {
        for (room, across) in [(100., 1), (460., 1), (462., 2), (530., 2), (1000., 4)] {
            assert_eq!(boxes_across(room), across, "{room}");
        }
    }
}
