//! The page of groups: a box for each group of readings that stand together
//! on the monitor, a line for each value in it, and under them the readings
//! not shown. Everything on it is dragged as on the stage (`arrange`), from
//! either to the other, and opens the same cards.
use super::arrange::{Item, Shelf, Subject};
use super::card::About;
use super::content::sensors_bar;
use super::glide::plain;
use super::lift::{box_key, line_key};
use super::stage::SLOT;
use super::*;
use crate::frontend::layout::anchor_probe;
use crate::frontend::monitors::metric_color;
use crate::frontend::shift;

/// The least a box is wide, and how far they are apart.
const BOX: f32 = 226.;
const APART: f32 = 10.;
/// Its head, and a value's line in it.
const HEAD: f32 = 34.;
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
            .children(boxes);
        let boxes = div()
            .child(boxes)
            .child(self.settle_board(&shelves))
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

    /// What `shelf` is called on the page.
    fn shelf_name(&self, monitor: Monitor, shelf: &Shelf) -> String {
        let title = self.titled(monitor, shelf);
        if title.is_empty() {
            shelf.title.clone()
        } else {
            title
        }
    }

    /// The head of a group's box, which is called `name`.
    fn head_face(&self, id: SharedString, name: String) -> Button {
        let p = self.nav.palette;
        Button::new(id)
            .relative()
            .w_full()
            .h(px(HEAD))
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
                    .child(name),
            )
            .child(icon("ChevronRight", p.faint).size(px(12.)).flex_none())
    }

    /// The line of a value in a group's box.
    fn line_face(&self, id: SharedString, item: &Item) -> Button {
        let p = self.nav.palette;
        Button::new(id)
            .relative()
            .w_full()
            .h(px(LINE))
            .px(px(9.))
            .gap(px(8.))
            .justify_start()
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .hover(move |line| line.bg(p.control_hover))
            .cursor_grab()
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
            )
    }

    /// `what` as it stands on the page, for the pointer to take along.
    pub(super) fn board_face(
        &self,
        monitor: Monitor,
        what: &Subject,
        _: &mut Context<Self>,
    ) -> AnyElement {
        let shelves = self.shelves(monitor);
        let face = div().flex().flex_col();
        let id = |name: &str| SharedString::from(format!("lifted-{name}"));
        let lines = |items: &[&Item]| {
            let lines = items.iter();
            lines
                .map(|item| self.line_face(id(&item.reading.text()), item))
                .collect::<Vec<_>>()
        };
        match what {
            Subject::Group(of) => {
                let Some(shelf) = shelves.iter().find(|shelf| shelf.id == *of) else {
                    return face.into_any_element();
                };
                let head = self.head_face(id("head"), self.shelf_name(monitor, shelf));
                let items = shelf.items.iter().collect::<Vec<_>>();
                face.child(head).children(lines(&items)).into_any_element()
            }
            Subject::Reading(_) => {
                let items = shelves.iter().flat_map(|shelf| &shelf.items);
                let items = items
                    .filter(|item| self.drags(&item.reading))
                    .collect::<Vec<_>>();
                face.children(lines(&items)).into_any_element()
            }
        }
    }

    /// The box of one group. What is dragged leaves its place in it, tinted.
    fn group_box(&self, monitor: Monitor, shelf: &Shelf, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let what = Subject::Group(shelf.id.clone());
        let dragged = self.dragged().is_some_and(|lifting| lifting.what == what);
        let open = self.editor.card.as_ref().is_some_and(|c| c.is_of(&what));
        let glides = &self.editor.board_glides;
        let glides = |of: AnyElement, key: &str| {
            let at = Rc::default();
            shift::live(of, glides.transform(key), shift::Anchor::TopLeft, at)
        };
        let name = self.shelf_name(monitor, shelf);
        let anchor = SharedString::from(format!("board-head-{}", shelf.id));
        let head = self.head_face(anchor.clone(), name.clone());
        let head = self.holds(head, what.clone(), what, name, anchor, cx);
        let lines = shelf.items.iter().map(|item| {
            let what = Subject::Reading(item.reading.clone());
            let opens = Subject::Reading(item.saved.clone());
            let open = self.editor.card.as_ref().is_some_and(|c| c.is_of(&opens));
            let away = self.drags(&item.reading);
            let anchor = SharedString::from(format!("board-{}", item.reading.text()));
            let line = self
                .line_face(anchor.clone(), item)
                .when(open, |line| line.bg(p.accent.opacity(0.12)))
                .when(away, |line| line.opacity(0.));
            let name = self.full_name(&item.reading);
            let line = self.holds(line, what, opens, name, anchor, cx);
            let line = glides(line.into_any_element(), &line_key(&item.reading));
            div()
                .when(away, |place| place.bg(p.accent.opacity(SLOT)))
                .child(line)
        });
        let lines = lines.collect::<Vec<_>>();
        let id = SharedString::from(format!("board-group-{}", shelf.id));
        let shown = div()
            .relative()
            .min_w_0()
            .flex()
            .flex_col()
            .pb(px(4.))
            .rounded(px(7.))
            .border_1()
            .border_color(if open { p.accent } else { p.stroke })
            .bg(p.layer)
            .when(dragged, |group| group.opacity(0.))
            .child(head)
            .children(lines)
            .child(anchor_probe(id, self.nav.anchors.clone()));
        let shown = glides(shown.into_any_element(), &box_key(&shelf.id));
        // A grid's cell is as high as its line of boxes: so is the box.
        div()
            .min_w_0()
            .grid()
            .rounded(px(7.))
            .when(dragged, |place| place.bg(p.accent.opacity(SLOT)))
            .child(shown)
            .into_any_element()
    }

    /// Learns where the boxes and their lines are once they are laid out,
    /// and has what moved glide.
    fn settle_board(&self, shelves: &[Shelf]) -> impl IntoElement + use<> {
        let anchors = self.nav.anchors.clone();
        let glides = self.editor.board_glides.clone();
        let scroll = self.editor.scroll.clone();
        let boxes = shelves.iter().map(|shelf| {
            let lines = shelf.items.iter().map(|item| {
                let anchor = format!("board-{}", item.reading.text());
                (line_key(&item.reading), anchor)
            });
            let anchor = format!("board-group-{}", shelf.id);
            (box_key(&shelf.id), anchor, lines.collect::<Vec<_>>())
        });
        let boxes = boxes.collect::<Vec<_>>();
        canvas(
            move |_, _, _| {
                let anchors = anchors.borrow();
                // Where they are on the page, however far that is scrolled.
                let off = point(px(0.), scroll.offset().y);
                let place = |anchor: &str| Some(plain(anchors.get(anchor)?.origin - off));
                let now = Instant::now();
                let parts = boxes.iter().flat_map(|(key, anchor, lines)| {
                    let own = lines.iter().map(|(key, anchor)| (key, anchor));
                    std::iter::once((key, anchor)).chain(own)
                });
                let places = parts.filter_map(|(key, anchor)| Some((key.as_str(), place(anchor)?)));
                glides.settle(places, now);
                let drawn = boxes.iter().flat_map(|(key, _, lines)| {
                    let own = lines.iter();
                    let own = own.map(move |(line, _)| (line.as_str(), Some(key.as_str())));
                    std::iter::once((key.as_str(), None)).chain(own)
                });
                glides.draw(drawn, now);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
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
