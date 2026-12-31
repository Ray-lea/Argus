//! The card beside what was clicked on the stage or the page of groups: what
//! can be changed of that reading or that group, without leaving the page
//! under it. Tabs in it lead from the group to each of its readings and back.
//! It stays where it opened while the monitor changes; a press anywhere else
//! closes it.
use super::arrange::{Shelf, Subject};
use super::*;
use crate::frontend::mirror::PlacedAt as _;
use crate::frontend::widgets::{ButtonExt, Handler};
use crate::settings::DeskStyle;

const WIDTH: f32 = 330.;
/// How wide it is with choices as pictures in it, three beside each other or
/// two, and what of that is around them.
const PICTURED: [f32; 2] = [552., 376.];
const AROUND: f32 = 30.;
/// How far it stays from what was clicked, and from the window's edges.
const APART: f32 = 10.;
const MARGIN: f32 = 10.;
/// The room under what it is of that a card makes do with, scrolling, before
/// it goes over that.
const ENOUGH: f32 = 340.;

/// What is open in the card.
pub(super) struct Card {
    pub what: About,
    /// What was clicked, as tests know it, and what it keeps clear of: left,
    /// top, right and bottom in the window.
    anchor: String,
    at: [f32; 4],
    scroll: ScrollHandle,
    /// What is done less often was just asked for: it comes into view.
    reveal: bool,
}

/// What a card is of.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum About {
    Held(Subject),
    /// The readings the monitor does not show, to add.
    Unshown,
}

impl Card {
    /// A reading as saved, a group as `group:<id>`, or `add`.
    pub fn test_state(&self) -> Value {
        match &self.what {
            About::Held(Subject::Reading(reading)) => json!(reading.text()),
            About::Held(Subject::Group(id)) => json!(format!("group:{id}")),
            About::Unshown => json!("add"),
        }
    }

    /// The reading it is of, if of one.
    pub fn reading(&self) -> Option<&Reading> {
        match &self.what {
            About::Held(Subject::Reading(reading)) => Some(reading),
            _ => None,
        }
    }

    pub fn is_of(&self, what: &Subject) -> bool {
        matches!(&self.what, About::Held(of) if of == what)
    }
}

/// What a card holds: its title and, under what scrolls where the window is
/// too low for all of it, what it ends with.
struct Parts {
    head: AnyElement,
    /// The group and its readings, to turn the card to.
    tabs: Option<AnyElement>,
    body: Vec<AnyElement>,
    /// Where in the body what is done less often starts.
    less_often: usize,
    foot: Option<AnyElement>,
}

/// Where a card as wide as `width` goes for what is at `at` (left, top,
/// right and bottom) in a window of `view`: its left edge and its top. Under
/// it, or `beside` it on the side the interface runs to (`mirrored`: the
/// left) where that has room.
fn placed(at: [f32; 4], view: (f32, f32), width: f32, beside: bool, mirrored: bool) -> (f32, f32) {
    let [left, top, right, bottom] = at;
    let most = (view.0 - width - MARGIN).max(MARGIN);
    if !beside {
        let middle = (left + right - width) / 2.;
        return (middle.clamp(MARGIN, most), bottom + APART);
    }
    let after = right + APART;
    let before = left - APART - width;
    let fits = |x: f32| (MARGIN..=most).contains(&x);
    let ways = if mirrored {
        [before, after]
    } else {
        [after, before]
    };
    let x = ways.into_iter().find(|x| fits(*x)).unwrap_or(ways[0]);
    (x.clamp(MARGIN, most), (top - MARGIN).max(MARGIN))
}

/// How high a card gets whose top goes at `top` in a window `view` high: under
/// what it is of (not `beside` it) no higher than leaves that in sight,
/// where there is room enough.
fn tallest(top: f32, view: f32, beside: bool) -> f32 {
    let under = view - top - MARGIN;
    if !beside && under >= ENOUGH {
        under
    } else {
        view - 2. * MARGIN
    }
}

/// How wide a card with pictures in it is for what is at `at` in a window
/// `view` wide: as wide as fits, `beside` what it is of where it stands there.
fn pictured(at: [f32; 4], view: f32, beside: bool) -> f32 {
    let [left, _, right, _] = at;
    let room = if beside {
        (view - right).max(left) - APART - MARGIN
    } else {
        view - 2. * MARGIN
    };
    let fits = PICTURED.into_iter().find(|width| *width <= room);
    fits.unwrap_or(PICTURED[1])
}

/// What a card keeps clear of for what was clicked, `at`: under it all of the
/// `whole` monitor; `beside` it too where a window `view` wide has the room
/// for a card there.
fn clear_of(at: [f32; 4], whole: [f32; 4], view: f32, beside: bool) -> [f32; 4] {
    if !beside {
        return [at[0], at[1], at[2], at[3].max(whole[3])];
    }
    let room = (view - whole[2]).max(whole[0]) - APART - MARGIN;
    if room >= PICTURED[1] {
        [whole[0], at[1], whole[2], at[3]]
    } else {
        at
    }
}

/// `panel` over the window at `left`, its top at `top` or, where it is too
/// high for that, as much further up as it needs. The rest of the window
/// takes the pointer as ever.
pub(super) fn over_window(
    panel: impl IntoElement,
    (left, top): (f32, f32),
    width: f32,
    window: &Window,
) -> Div {
    let view = window.viewport_size();
    div().w(view.width).h(view.height).child(
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left_at(px(left))
            .w(px(width))
            .pb(px(MARGIN))
            .flex()
            .flex_col()
            // It gives way to the panel, which does not.
            .child(div().flex_basis(px(top)).min_h(px(MARGIN)))
            .child(panel),
    )
}

impl Desktop {
    /// Opens the card of `what` beside what tests know as `anchor`. From
    /// the `keyboard` the card takes the focus.
    pub(super) fn open_card(
        &mut self,
        what: About,
        anchor: String,
        keyboard: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.card_at(&anchor, window);
        self.editor.card = Some(Card {
            what,
            anchor,
            at,
            scroll: ScrollHandle::new(),
            reveal: false,
        });
        self.editor.said = None;
        self.editor.lifting = None;
        self.follow_hint(tour::Hint::Reading);
        if keyboard {
            let close = self.focus_for("editor-card-close", cx);
            close.focus(window, cx);
        }
        self.notify_editor(cx);
    }

    /// Whether a card stands beside what it is of, not under it: the panel on
    /// the desktop leaves it the room.
    fn cards_beside(&self) -> bool {
        self.editor.subject == Monitor::Desktop
            && self.held.settings.desktop_monitor.layout == DeskLayout::Panel
    }

    /// What the card opened by `anchor` stands at: that alone, or all of the
    /// monitor on the stage where the window has the room, for what the card
    /// changes to stay in sight. From left to right, and from the top.
    fn card_at(&self, anchor: &str, window: &Window) -> [f32; 4] {
        let anchors = self.nav.anchors.borrow();
        let sides =
            |of: Bounds<Pixels>| [of.left(), of.top(), of.right(), of.bottom()].map(f32::from);
        let at = sides(anchors.get(anchor).copied().unwrap_or_default());
        let whole = anchors.get("editor-monitor").copied();
        let whole = whole.filter(|_| anchor.starts_with("stage-"));
        whole.map_or(at, |whole| {
            let view = f32::from(window.viewport_size().width);
            clear_of(at, sides(whole), view, self.cards_beside())
        })
    }

    /// Turns the card to `what`, where it is.
    fn turn_card(&mut self, what: Subject, cx: &mut Context<Self>) {
        if let Some(card) = &mut self.editor.card {
            card.what = About::Held(what);
            card.scroll = ScrollHandle::new();
        }
        self.notify_editor(cx);
    }

    /// Closes the card and puts the focus back on what it was of.
    pub(super) fn close_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.editor.card.take() {
            let spot = self.focus_for(&card.anchor, cx);
            spot.focus(window, cx);
        }
        self.notify_editor(cx);
    }

    /// The card, while one is open, and the text boxes of its names.
    pub(super) fn card_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let monitor = self.editor.subject;
        let Some(card) = &self.editor.card else {
            self.sync_names(&[], window, cx);
            return None;
        };
        let (about, at, more) = (card.what.clone(), card.at, self.editor.card_more);
        let beside = self.cards_beside();
        // What the taskbar and the tiles draw of a reading is to choose; the
        // other styles leave but its colour.
        let pictures = match (&about, monitor) {
            (About::Unshown, _) => false,
            (_, Monitor::Taskbar) => true,
            (_, Monitor::Desktop) => self.held.settings.desktop_monitor.style == DeskStyle::Tiles,
        };
        let width = if pictures {
            pictured(at, f32::from(window.viewport_size().width), beside)
        } else {
            WIDTH
        };
        let parts = match about {
            About::Held(what) => {
                self.held_parts(monitor, &what, (more, width - AROUND), window, cx)
            }
            About::Unshown => {
                self.sync_names(&[], window, cx);
                self.unshown_parts(monitor, cx)
            }
        };
        let Some(parts) = parts else {
            // Taken off or unplugged, it takes its card along.
            self.editor.card = None;
            self.sync_names(&[], window, cx);
            return None;
        };
        let scroll = self.editor.card.as_mut().map(|card| {
            if std::mem::take(&mut card.reveal) {
                card.scroll.scroll_to_top_of_item(parts.less_often);
            }
            card.scroll.clone()
        });
        let scroll = scroll.unwrap_or_default();
        let p = self.nav.palette;
        let view = window.viewport_size();
        let place = placed(
            at,
            (f32::from(view.width), f32::from(view.height)),
            width,
            beside,
            gpui_kit::gpui::is_right_to_left_interface(),
        );
        let panel = div()
            .id("editor-card")
            .flex_shrink_0()
            .max_h(px(tallest(place.1, f32::from(view.height), beside)))
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.stroke_strong)
            .rounded(px(8.))
            .bg(widgets::solid(p.flyout))
            .text_color(p.ink)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                // The colour picker stands over it.
                if this.overlay.color_picker.is_some() {
                    return;
                }
                this.editor.card = None;
                this.notify_editor(cx);
            }))
            .child(
                div()
                    .flex_none()
                    .p(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(parts.head)
                    .children(parts.tabs),
            )
            .child(
                div()
                    .relative()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("editor-card-body")
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .px(px(14.))
                            .pb(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .children(parts.body),
                    )
                    .child(scrollbar::scrollbar("editor-card-scroll", &scroll, p.dark)),
            )
            .children(parts.foot);
        Some(
            deferred(
                anchored()
                    .position(point(px(0.), px(0.)))
                    .child(over_window(panel, place, width, window)),
            )
            .with_priority(gpui_kit::base::POPUP_PRIORITY - 2)
            .into_any_element(),
        )
    }

    /// What the card of the readings not shown holds: a chip each.
    fn unshown_parts(&self, monitor: Monitor, cx: &mut Context<Self>) -> Option<Parts> {
        let head = self.card_head(
            label("components.editor.group.add"),
            String::new(),
            self.nav.palette.accent,
            cx,
        );
        let chips = self.unshown_chips(monitor, "card-add", cx);
        Some(Parts {
            head,
            tabs: None,
            body: vec![chips],
            less_often: 0,
            foot: None,
        })
    }

    /// What the card of `what` holds in `room`, with what is done less often
    /// where `more` shows; none once the monitor does not show it.
    fn held_parts(
        &mut self,
        monitor: Monitor,
        what: &Subject,
        (more, room): (bool, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Parts> {
        let shelves = self.shelves(monitor);
        let of = match what {
            Subject::Reading(reading) => shelves
                .iter()
                .position(|shelf| shelf.items.iter().any(|item| item.saved == *reading)),
            Subject::Group(id) => shelves.iter().position(|shelf| shelf.id == *id),
        }?;
        let shelf = &shelves[of];
        let names = match what {
            Subject::Reading(reading) => self.reading_fields(monitor, of, reading),
            Subject::Group(_) => self.group_field(monitor, of),
        };
        self.sync_names(&names.fields, window, cx);
        let p = self.nav.palette;
        let fields = self.name_fields(&names.fields, window, cx);
        let swap = names
            .pair
            .map(|(key, on)| self.swap_button(monitor, key, on, cx).into_any_element());
        let named = (!fields.is_empty() || swap.is_some()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .gap(px(6.))
                        .children(fields),
                )
                .children(swap)
                .into_any_element()
        });
        let mut body = Vec::new();
        body.extend(named);
        let dress = match what {
            Subject::Reading(reading) => {
                self.reading_dress(monitor, (of, shelf), reading, room, window, cx)
            }
            Subject::Group(_) => self.group_dress(monitor, of, shelf, room, window, cx),
        };
        body.extend(dress.first);
        let (title, said, color) = match what {
            Subject::Reading(reading) => {
                let mut values = Vec::new();
                for item in &shelf.items {
                    if item.saved == *reading {
                        values.push(item.value.clone());
                    }
                }
                let color = self.reading_color(monitor, reading);
                (self.full_name(reading), values.join("  "), color)
            }
            Subject::Group(_) => {
                let count = shelf.readings().len();
                (
                    self.titled(monitor, shelf),
                    tr!("components.editor.group.count", count = count),
                    shelf.color(p),
                )
            }
        };
        let head = self.card_head(title, said, color, cx);
        let tabs = Some(self.card_tabs(what, shelf, cx));
        let acts = self.card_acts(what, of, shelf, cx);
        let opens = !acts.is_empty() || !dress.more.is_empty();
        let acts = (!acts.is_empty() && more).then(|| {
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(acts)
                .into_any_element()
        });
        let foot = self.card_foot(what, opens.then_some(more), cx);
        let less_often = body.len();
        body.extend(acts);
        if more {
            body.extend(dress.more);
        }
        Some(Parts {
            head,
            tabs,
            body,
            less_often,
            foot: Some(foot),
        })
    }

    /// A card's `title` beside its `color`, what is `said` of it, and what
    /// closes it.
    fn card_head(
        &self,
        title: String,
        said: String,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let close = label("common.close");
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_none()
                    .w(px(3.))
                    .h(px(16.))
                    .rounded(px(1.5))
                    .bg(color),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(relative(0.62))
                    .truncate()
                    .text_size(theme::font(14.))
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(title),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(said),
            )
            .child(
                self.btn_small("editor-card-close", "", Some("DismissIcon"), Tone::Ghost)
                    .accessibility_label(close.clone())
                    .tooltip(move |window, cx| widgets::tooltip(close.clone(), window, cx))
                    .track_focus(&self.focus_for("editor-card-close", cx))
                    .children(self.editor_anchor("editor-card-close"))
                    .on_click(cx.listener(|this, _, window, cx| this.close_card(window, cx))),
            )
            .into_any_element()
    }

    /// `content` of the card under a quiet `title`.
    pub(super) fn card_part(&self, title: &str, content: AnyElement) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(self.nav.palette.muted)
                    .child(label(title)),
            )
            .child(content)
            .into_any_element()
    }

    /// The group and each of its readings, `what` the card is of marked: the
    /// same in every card of the group, for one click to lead to any other.
    fn card_tabs(&self, what: &Subject, shelf: &Shelf, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let tab = |id: SharedString, name: String, of: Subject, cx: &mut Context<Self>| {
            let on = of == *what;
            Button::new(id.clone())
                .relative()
                .h(px(24.))
                .max_w_full()
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .text_size(theme::font(12.))
                .line_height(theme::line_height())
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |tab| tab.child(widgets::segment_face(p)))
                // Of the marked one too (`sheet_tabs`).
                .hover(move |tab| {
                    if on {
                        tab
                    } else {
                        tab.bg(p.hover).text_color(p.ink)
                    }
                })
                .role(Role::Tab)
                .aria_selected(on)
                .accessibility_label(name.clone())
                .child(div().relative().min_w_0().truncate().child(name))
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.turn_card(of.clone(), cx);
                }))
        };
        let whole = label("components.editor.card.whole");
        let group = Subject::Group(shelf.id.clone());
        let mut tabs = vec![tab("editor-card-group".into(), whole, group, cx)];
        let mut last = None;
        for item in &shelf.items {
            if last == Some(&item.saved) {
                continue;
            }
            last = Some(&item.saved);
            let id = SharedString::from(format!("card-reading-{}", item.saved.text()));
            let what = Subject::Reading(item.saved.clone());
            let name = if item.saved == item.reading {
                item.name.clone()
            } else {
                argus_view_logic::monitor_projection::option_name(item.saved.metric)
            };
            tabs.push(tab(id, name, what, cx));
        }
        div()
            .flex()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(6.))
                    .bg(p.control_face)
                    .border_1()
                    .border_color(p.stroke)
                    .children(tabs),
            )
            .into_any_element()
    }

    /// What is done less often with `what`, of the group at `index`.
    fn card_acts(
        &self,
        what: &Subject,
        index: usize,
        shelf: &Shelf,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let act = |name: &'static str, cx: &mut Context<Self>, then: Handler| {
            let id = SharedString::from(format!("editor-card-{name}"));
            self.btn_small(
                id.clone(),
                label(&format!("components.editor.card.{name}")),
                None,
                Tone::Plain,
            )
            .children(self.editor_anchor(id))
            .on_click(cx.listener(move |this, _, window, cx| then(this, window, cx)))
            .into_any_element()
        };
        let mut acts = Vec::new();
        let several = shelf.readings().len() > 1;
        match what {
            Subject::Reading(reading) if several => {
                let reading = reading.clone();
                let then: Handler = Rc::new(move |this: &mut Self, window, cx| {
                    this.part_reading(&reading, window, cx);
                });
                acts.push(act("alone", cx, then));
            }
            // A pair by itself is parted into its rates.
            Subject::Reading(_) if shelf.items.len() > 1 => {
                let id = shelf.id.clone();
                let then: Handler = Rc::new(move |this: &mut Self, window, cx| {
                    this.split_group(&id, window, cx);
                });
                acts.push(act("split", cx, then));
            }
            Subject::Reading(_) => {}
            Subject::Group(id) => {
                if shelf.items.len() > 1 {
                    let id = id.clone();
                    let then: Handler = Rc::new(move |this: &mut Self, window, cx| {
                        this.split_group(&id, window, cx);
                    });
                    acts.push(act("split", cx, then));
                }
                if index > 0 {
                    let id = id.clone();
                    let then: Handler = Rc::new(move |this: &mut Self, window, cx| {
                        if let Some(joined) = this.join_group(&id, window, cx) {
                            this.turn_card(Subject::Group(joined), cx);
                        }
                    });
                    acts.push(act("join", cx, then));
                }
            }
        }
        acts
    }

    /// The end of the card of `what`: what moves it, takes it off, and
    /// shows what is done less often (`more`: whether that shows, none where
    /// there is nothing).
    fn card_foot(&self, what: &Subject, more: Option<bool>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let ways = self.ways_to_step(what);
        let moves = [
            ("earlier", "ArrowLeftIcon", false, ways[0]),
            ("later", "ArrowRightIcon", true, ways[1]),
        ]
        .map(|(name, glyph, later, there)| {
            let id = SharedString::from(format!("editor-card-{name}"));
            let tip = label(&format!("components.editor.card.{name}"));
            let moved = what.clone();
            self.btn_small(id.clone(), "", Some(glyph), Tone::Plain)
                .inert_dimmed(!there)
                .accessibility_label(tip.clone())
                .tooltip(move |window, cx| widgets::tooltip(tip.clone(), window, cx))
                .children(self.editor_anchor(id))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.step_subject(&moved, later, window, cx);
                }))
        });
        let removed = what.clone();
        div()
            .flex_none()
            .px(px(14.))
            .py(px(12.))
            .border_t_1()
            .border_color(p.stroke)
            .flex()
            .items_center()
            .gap(px(6.))
            .children(moves)
            .child(
                self.btn_small(
                    "editor-card-remove",
                    label("components.editor.remove"),
                    None,
                    Tone::Plain,
                )
                .children(self.editor_anchor("editor-card-remove"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_off(&removed, window, cx);
                })),
            )
            .child(div().flex_1())
            .children(more.map(|more| {
                let name = if more { "less" } else { "more" };
                self.btn_small(
                    "editor-card-more",
                    label(&format!("components.editor.card.{name}")),
                    None,
                    Tone::Ghost,
                )
                .text_color(p.accent)
                .aria_expanded(more)
                .children(self.editor_anchor("editor-card-more"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.editor.card_more = !more;
                    if let Some(card) = &mut this.editor.card {
                        card.reveal = !more;
                    }
                    this.notify_editor(cx);
                }))
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{APART, ENOUGH, MARGIN, PICTURED, clear_of, pictured, placed, tallest};

    const VIEW: (f32, f32) = (1000., 700.);

    #[test]
    fn a_card_opens_under_what_was_clicked_within_the_window() {
        let under = |left, right| placed([left, 100., right, 140.], VIEW, 300., false, false);
        assert_eq!(under(400., 500.), (300., 140. + APART));
        assert_eq!(under(0., 40.).0, MARGIN);
        assert_eq!(under(950., 1000.).0, 1000. - 300. - MARGIN);
    }

    #[test]
    fn a_card_leaves_the_monitor_in_sight_where_there_is_room() {
        let at = [80., 100., 120., 130.];
        let beside = |at, whole| clear_of(at, whole, 1000., true);
        assert_eq!(beside(at, [60., 50., 390., 300.]), [60., 100., 390., 130.]);
        assert_eq!(beside(at, [60., 50., 700., 300.]), at);
        let at = [700., 100., 740., 130.];
        let whole = [600., 50., 950., 300.];
        assert_eq!(beside(at, whole), [600., 100., 950., 130.]);
        // Under a bar it is under all of it, also from a name over that.
        let whole = [600., 135., 950., 190.];
        assert_eq!(clear_of(at, whole, 1000., false), [700., 100., 740., 190.]);
    }

    #[test]
    fn a_card_under_the_monitor_scrolls_rather_than_covers_it() {
        assert_eq!(tallest(200., 700., false), 700. - 200. - MARGIN);
        // Too little there: it goes further up.
        let low = 700. - MARGIN - ENOUGH + 1.;
        assert_eq!(tallest(low, 700., false), 700. - 2. * MARGIN);
        assert_eq!(tallest(200., 700., true), 700. - 2. * MARGIN);
    }

    #[test]
    fn a_card_with_pictures_is_as_wide_as_leaves_what_it_is_of_in_sight() {
        let [three, two] = PICTURED;
        assert_eq!(pictured([400., 100., 500., 140.], 1000., false), three);
        assert_eq!(pictured([20., 100., 380., 140.], 1000., true), three);
        assert_eq!(pictured([20., 100., 480., 140.], 1000., true), two);
        assert_eq!(pictured([400., 100., 500., 140.], 500., false), two);
        // On the other side of it where that has more room.
        assert_eq!(pictured([700., 0., 900., 50.], 1000., true), three);
    }

    #[test]
    fn beside_the_panel_it_opens_where_the_interface_runs_to() {
        let at = [350., 200., 450., 260.];
        let beside = |mirrored| placed(at, VIEW, 300., true, mirrored);
        assert_eq!(beside(false), (450. + APART, 200. - MARGIN));
        assert_eq!(beside(true).0, 350. - APART - 300.);
        // The other side has room where that one does not.
        let right = placed([700., 0., 900., 50.], VIEW, 300., true, false);
        assert_eq!(right, (700. - APART - 300., MARGIN));
        // Neither: as near as the window lets it.
        let wide = placed([100., 0., 900., 50.], VIEW, 300., true, false);
        assert_eq!(wide.0, 1000. - 300. - MARGIN);
    }
}
