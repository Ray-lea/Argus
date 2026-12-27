//! The list of a page's sections on its left (Settings, Components): it
//! marks the section in view as the page scrolls, a click scrolls smoothly
//! to a section, and a search box at its top filters the page's cards. It
//! shows where the page leaves room for it beside the column of cards.
use super::*;
use crate::frontend::widgets::Tone;
use argus_view_logic::section_search;
use gpui_kit::base::ElementExt;

const MIN_RAIL: f32 = 180.;
const NAV_LEFT: f32 = 14.;
const NAV_RIGHT: f32 = 12.;
const NAV_GAP: f32 = 10.;
const DOT: f32 = 6.;
const GAP: f32 = 32.;
/// The column of cards beside the list: this wide while the page has the
/// room, then wider by half of the room beyond, up to `WIDEST`.
const CONTENT: f32 = 780.;
const WIDEST: f32 = 960.;
/// The page's width at most that leaves no room for a list of the shortest
/// names.
const NARROW: f32 = 900.;

/// The room the cards of a section keep between them.
const CARD_GAP: f32 = 4.;
/// A card's unfolding: its height on the Fluent move curve, the cards after
/// the first a little later each, up to `FOLD_STAGGER_MOST`; folding away is
/// quicker and all at once.
const FOLD_OPEN_MS: u64 = 300;
const FOLD_CLOSE_MS: u64 = 200;
const FOLD_STAGGER_MS: u64 = 24;
const FOLD_STAGGER_MOST: u64 = 120;
/// How far a card's content slides as it unfolds or folds away.
const FOLD_SLIDE: f32 = 8.;

/// A card pointed out from elsewhere: what `locate_setting` opened a page at.
pub(in crate::frontend) struct Located {
    /// The card's id.
    pub item: String,
    pub at: Instant,
    pub layout: Rc<Cell<Option<CardLayout>>>,
}

/// Measured together in prepaint, after GPUI clamps the scroll range.
#[derive(Clone, Copy)]
pub(in crate::frontend) struct CardLayout {
    /// Where the card would be with the page not scrolled.
    pub bounds: Bounds<Pixels>,
    pub scroll_y: Pixels,
}

impl Located {
    pub(in crate::frontend) fn new(item: &str) -> Self {
        Self {
            item: item.to_owned(),
            at: Instant::now(),
            layout: Rc::default(),
        }
    }
}

/// Open at the section's top, or keep the current top after a relayout.
/// Where that would leave `card` (its top and bottom) out of the view, the
/// card's middle is at the view's instead, or its top at the view's top when
/// it is taller. All but `view`, the view's height, are measured from the top
/// of the page's content; `most` is how far that scrolls.
fn opening_offset(
    preferred_top: Pixels,
    card: Option<(Pixels, Pixels)>,
    view: Pixels,
    most: Pixels,
) -> Pixels {
    let within = |top: Pixels| (-top).max(-most).min(px(0.));
    let offset = within(preferred_top);
    match card {
        Some((top, bottom)) if top + offset < px(0.) || bottom + offset > view => {
            within(top - ((view - (bottom - top)) / 2.).max(px(0.)))
        }
        _ => offset,
    }
}

/// One card inside a section, paired with the localized text searched by the
/// section rail's search box.
pub(in crate::frontend) struct SectionCard {
    pub terms: Vec<String>,
    pub element: AnyElement,
    /// A setting of a feature that may be off: shown only while it is on.
    pub fold: Option<Fold>,
}

/// Whether a card of a feature's settings shows (`SectionCard::folded`).
pub(in crate::frontend) struct Fold {
    /// Names the card among the page's: what its unfolding is kept under.
    pub key: SharedString,
    pub open: bool,
}

impl SectionCard {
    pub(in crate::frontend) fn new(
        element: AnyElement,
        terms: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            terms: terms.into_iter().filter(|t| !t.is_empty()).collect(),
            element,
            fold: None,
        }
    }

    /// A setting that matters only while its feature is on: the card folds
    /// away while `open` is false and unfolds when it turns true, its height
    /// easing as its content fades and slides. A search shows it either
    /// way. A card folded already stays under its first key, shown only
    /// while both say so.
    pub(in crate::frontend) fn folded(mut self, key: impl Into<SharedString>, open: bool) -> Self {
        self.fold = Some(match self.fold.take() {
            Some(fold) => Fold {
                key: fold.key,
                open: fold.open && open,
            },
            None => Fold {
                key: key.into(),
                open,
            },
        });
        self
    }

    pub(in crate::frontend) fn with_terms(
        mut self,
        extra: impl IntoIterator<Item = String>,
    ) -> Self {
        self.terms
            .extend(extra.into_iter().filter(|t| !t.is_empty()));
        self
    }
}

/// Folds `content` away while `open` is false and unfolds it, `delay` ms
/// later, when it turns true: its height eases between none and its own,
/// the content fading in as there is room for it and sliding into place.
/// `gap` is the room its parent keeps above it, folded away with it. None
/// once folded; `content` is needed while it folds away, too. Under reduced
/// motion it shows and goes at once.
pub(in crate::frontend) fn folding(
    id: SharedString,
    open: bool,
    delay: u64,
    gap: f32,
    content: AnyElement,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let policy = if open {
        theme::fluent(FOLD_OPEN_MS, theme::ease_move).delay(std::time::Duration::from_millis(delay))
    } else {
        theme::fluent(FOLD_CLOSE_MS, theme::ease_move)
    };
    let unfolded = gpui_kit::base::motion::transition(
        id.clone(),
        if open { 1f32 } else { 0. },
        policy,
        window,
        cx,
    );
    // The content's height as last laid out, its gap included: what an
    // unfolding eases to. Unknown before it is first laid out, which is in
    // the first frame of its first unfolding, all but closed anyway.
    let height = window
        .use_keyed_state(SharedString::from(format!("{id}-height")), cx, |_, _| {
            Rc::new(Cell::new(0f32))
        })
        .read(cx)
        .clone();
    if !open && unfolded <= 0. {
        return None;
    }
    let measured = height.clone();
    let content = div()
        .relative()
        .flex_shrink_0()
        .pt(px(gap))
        .child(content)
        .child(
            canvas(
                move |bounds, _, _| measured.set(f32::from(bounds.size.height)),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        );
    // Over the gap above it, which its content keeps instead.
    let frame = div().id(id).mt(px(-gap)).flex().flex_col();
    if open && unfolded >= 1. {
        return Some(frame.child(content).into_any_element());
    }
    // The content shows once there is room for some of it, and leaves
    // before the room does.
    let shown = ((unfolded - 0.2) / 0.8).clamp(0., 1.);
    Some(
        frame
            .h(px(height.get() * unfolded))
            .overflow_hidden()
            .child(content.opacity(shown).top(px((unfolded - 1.) * FOLD_SLIDE)))
            .into_any_element(),
    )
}

/// A page's sections, the scroll they follow and the one marked in the list.
pub(in crate::frontend) struct SectionRail {
    pub scroll: ScrollHandle,
    /// The section marked in the list (index into the currently visible sections).
    pub current: usize,
    /// Key of the currently marked section, as last rendered.
    current_key: Option<&'static str>,
    /// Whether a non-empty search query was applied on the last render.
    filtering: bool,
    /// Keys of the currently visible sections, for test inspection.
    visible_sections: Vec<&'static str>,
    /// Number of visible cards across visible sections, for test inspection.
    visible_cards: usize,
    /// Last applied search query, used to reset scroll when the query changes.
    last_query: String,
    /// A section to show once the page is laid out (opening it there).
    target: Option<usize>,
    /// The page's width, as last laid out.
    width: Rc<Cell<Pixels>>,
    /// A section was picked in the list or opened: it stays marked until the
    /// page is scrolled by hand.
    picked: bool,
    /// The target was set before the last layout and waits for the next.
    jump_wait: bool,
    /// The smooth scroll to a picked section: from, to and its start.
    glide: Option<(Pixels, Pixels, Instant)>,
    /// The section at the top of the view and its top as last laid out,
    /// from the first section's: kept in place while what is above it
    /// changes height (`hold_anchor`).
    anchor: Option<(usize, Pixels)>,
    /// The sections shown differ from those last laid out (a search began,
    /// changed or ended): their bounds are not yet those of this frame's.
    relaid: bool,
    /// Keys of the cards folded away, for test inspection.
    folded: Vec<SharedString>,
}

impl Default for SectionRail {
    fn default() -> Self {
        Self {
            scroll: ScrollHandle::new(),
            current: 0,
            current_key: None,
            filtering: false,
            visible_sections: Vec::new(),
            visible_cards: 0,
            last_query: String::new(),
            target: None,
            width: Rc::new(Cell::new(px(0.))),
            picked: false,
            jump_wait: false,
            glide: None,
            anchor: None,
            relaid: false,
            folded: Vec::new(),
        }
    }
}

/// An entry of the list.
pub(super) struct RailEntry {
    /// The section's key: the entry's id and test anchor `<page>-nav-<key>`.
    pub key: &'static str,
    pub name: String,
    pub icon: &'static str,
    /// An accent dot after the name: none for an entry that never shows one,
    /// or whether it shows (room is kept for it either way).
    pub dot: Option<bool>,
}

/// A section with its rail entry, searchable cards, and any floating overlays
/// that stay attached whenever the section has visible cards.
pub(super) struct RailSection {
    pub entry: RailEntry,
    /// Its name stands over its cards; not where they say it themselves.
    pub headed: bool,
    pub cards: Vec<SectionCard>,
    pub overlays: Vec<AnyElement>,
}

impl SectionRail {
    /// Shows `index` when the page is next laid out, marking it.
    pub(in crate::frontend) fn open_at(&mut self, index: usize) {
        self.current = index;
        self.current_key = None;
        self.filtering = false;
        self.jump_wait = false;
        self.target = Some(index);
        self.glide = None;
    }

    fn reset_scroll(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.current = 0;
        self.current_key = None;
        self.stop_following();
        self.anchor = None;
    }

    /// A scroll gesture takes precedence even in the frame between
    /// requesting a section and first measuring its cards.
    fn stop_following(&mut self) {
        self.picked = false;
        self.target = None;
        self.jump_wait = false;
        self.glide = None;
    }

    /// The scrollbar emits no scroll event. A track press starts a glide,
    /// while dragging the thumb changes the offset directly.
    /// Compare with the last painted offset, not the one we requested:
    /// a shorter page may have clamped the latter during layout.
    fn observe_scroll(&mut self, painted_y: Pixels) {
        if self.scroll.offset().y != painted_y || self.scroll.gliding() {
            self.stop_following();
        }
    }

    /// Keeps the section at the top of the view where it is while what is
    /// above it changes height, as a browser anchors its scrolling: a note
    /// unfolding in an earlier section, when a switch further down turns a
    /// monitor on, moves the offset with it instead of the page under the
    /// pointer. It reads the last layout, so it follows a frame late: a step
    /// of an unfolding, not a sudden jump. Not while a picked section is
    /// scrolled to, nor in the frame the sections shown change.
    fn hold_anchor(&mut self, count: usize) {
        let handle = self.scroll.clone();
        let busy = self.target.is_some() || self.glide.is_some() || self.relaid;
        let Some(first) = handle.bounds_for_item(0).filter(|_| !busy && count > 0) else {
            self.anchor = None;
            return;
        };
        // From the first section's top: what the offset does not move.
        let top_of = |index: usize| {
            handle
                .bounds_for_item(index)
                .map(|bounds| bounds.top() - first.top())
        };
        let mut offset = handle.offset();
        if let Some((index, was)) = self.anchor
            && index < count
            && let Some(now) = top_of(index)
            && (now - was).abs() > px(0.01)
        {
            offset.y = (offset.y - (now - was)).min(px(0.));
            handle.set_offset(offset);
        }
        // The last section that starts at or above the top of the view.
        let view = -offset.y + px(0.5);
        self.anchor = (0..count)
            .map_while(|index| top_of(index).map(|top| (index, top)))
            .take_while(|&(_, top)| top <= view)
            .last();
    }

    /// The section at the top of the view, as last drawn, and how far its
    /// top is above the view's, to a tenth of a pixel: below it, under the
    /// page's padding, for the first section scrolled to the top (test
    /// only).
    fn at_top(&self) -> Option<Value> {
        let handle = &self.scroll;
        let view = handle.bounds().top();
        // The items' bounds are where they are laid out, before the scroll.
        let scrolled = handle.offset().y;
        let tops: Vec<_> = (0..self.visible_sections.len())
            .map_while(|index| {
                handle
                    .bounds_for_item(index)
                    .map(|b| (index, b.top() + scrolled))
            })
            .collect();
        let (index, top) = tops
            .iter()
            .rev()
            .find(|&&(_, top)| top <= view + px(0.5))
            .or(tops.first())
            .copied()?;
        let above = (f32::from(view - top) * 10.).round() / 10.;
        Some(json!({ "key": self.visible_sections[index], "above": above }))
    }

    /// Moves the mark with the scroll, unless a section was just picked;
    /// shows a section opened, with the card pointed out in it (`located`,
    /// where it is with the page not scrolled) in view, and plays a picked section's
    /// smooth scroll.
    fn follow(&mut self, count: usize, located: Option<CardLayout>, window: &mut Window, cx: &App) {
        if count == 0 {
            self.current = 0;
            self.target = None;
            self.glide = None;
            return;
        }
        let handle = self.scroll.clone();
        let container = handle.bounds();
        let card = located.map(|layout| {
            self.observe_scroll(layout.scroll_y);
            let card = layout.bounds;
            (
                card.top() - container.top(),
                card.bottom() - container.top(),
            )
        });
        let show_from =
            |top| opening_offset(top, card, container.size.height, handle.max_offset().y);
        let opening = self.target.is_some();
        if let Some(index) = self.target.take() {
            // Wait for one layout after the request: the page may be arriving,
            // or its text may have reflowed (a language change) since the last.
            let fresh = std::mem::replace(&mut self.jump_wait, false);
            self.current = index;
            self.picked = true;
            match handle.bounds_for_item(index) {
                Some(child) if fresh && container.size.height > px(0.) => {
                    let target = show_from(child.top() - container.top());
                    handle.set_offset(point(px(0.), target));
                    self.glide = None;
                }
                _ => {
                    self.target = Some(index);
                    self.jump_wait = true;
                    window.request_animation_frame();
                }
            }
        }
        if let Some((from, to, start)) = self.glide {
            let t = (start.elapsed().as_secs_f32() / 0.3).min(1.);
            let y = from
                + (to - from)
                    * if cx.reduce_motion() {
                        1.
                    } else {
                        theme::ease_out(t)
                    };
            handle.set_offset(point(px(0.), y));
            if t >= 1. || cx.reduce_motion() {
                self.glide = None;
            } else {
                window.request_animation_frame();
            }
        }
        self.hold_anchor(count);
        // A late status reply can grow a card within the same section.
        // Keep the target in view until the user takes over the scroll.
        if !opening && self.picked && card.is_some() && self.glide.is_none() {
            let offset = handle.offset();
            let y = show_from(-offset.y);
            if (y - offset.y).abs() > px(0.5) {
                handle.set_offset(point(offset.x, y));
            }
        }
        if self.picked || container.size.height <= px(0.) {
            return;
        }
        // The sections shown changed in this frame (a search began, changed
        // or ended): their bounds and the scroll range are still the last
        // layout's, so the mark is placed in the next frame. Folding cards
        // draw more frames anyway; under reduced motion nothing else would.
        if self.relaid {
            window.request_animation_frame();
            return;
        }
        let h = f32::from(container.size.height);
        let y = -f32::from(handle.offset().y);
        let max = f32::from(handle.max_offset().y);
        let start = (y / (h / 2.)).min(1.);
        let end = (1. - (max - y) / (h / 2.)).max(0.);
        let line = h * (0.1 + 0.25 * start + 0.6 * end);
        let mut current = 0;
        for index in 0..count {
            if let Some(child) = handle.bounds_for_item(index)
                && f32::from(child.top() - container.top()) - y <= line
            {
                current = index;
            }
        }
        if y >= max - 4. && max > 0. {
            current = count - 1;
        }
        self.current = current;
    }

    /// Scrolls at once so that `bounds`, where an element was last drawn, is
    /// in the middle of the page as far as it scrolls (test only): what a
    /// click on its section leaves out of view. The mark follows the scroll.
    pub(in crate::frontend) fn reveal(&mut self, bounds: Bounds<Pixels>) {
        let handle = &self.scroll;
        let target = (handle.offset().y - (bounds.center().y - handle.bounds().center().y))
            .max(-handle.max_offset().y)
            .min(px(0.));
        handle.set_offset(point(px(0.), target));
        self.stop_following();
    }

    /// Scrolls smoothly to a section picked in the list; it stays marked
    /// until the page is scrolled by hand.
    fn jump(&mut self, index: usize, cx: &App) {
        self.current = index;
        self.picked = true;
        let handle = &self.scroll;
        let Some(child) = handle.bounds_for_item(index) else {
            return;
        };
        let container = handle.bounds();
        let target = (container.top() - child.top())
            .max(-handle.max_offset().y)
            .min(px(0.));
        if cx.reduce_motion() {
            handle.set_offset(point(px(0.), target));
        } else {
            self.glide = Some((handle.offset().y, target, Instant::now()));
        }
    }
}

fn section_search_key(page: &str) -> String {
    format!("{page}Search")
}

impl Desktop {
    /// Returns the section rail page key when the active page has a section rail.
    pub(in crate::frontend) fn section_search_page(&self) -> Option<&'static str> {
        match self.nav.page {
            Page::Settings => Some("settings"),
            Page::Components => Some("components"),
            _ => None,
        }
    }

    /// The search box at the top of a section rail; it keeps its text across
    /// page switches and is stored in `overlay.inputs` under `<page>Search`.
    fn section_search_input(
        &mut self,
        page: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let key = section_search_key(page);
        if let Some(input) = self.overlay.inputs.get(key.as_str()).cloned() {
            return input;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        self.subscriptions
            .push(cx.subscribe_in(&input, window, move |_, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
        self.overlay.inputs.insert(key, input.clone());
        input
    }

    /// Whether the search on `page` finds `terms`, by themselves: a card whose
    /// parts are folded away shows them when the search is for one of them.
    pub(in crate::frontend) fn section_search_finds(
        &self,
        page: &'static str,
        terms: &[String],
        cx: &App,
    ) -> bool {
        let Some(input) = self.overlay.inputs.get(section_search_key(page).as_str()) else {
            return false;
        };
        let tokens = section_search::parse_query(&input.read(cx).value());
        !tokens.is_empty() && section_search::card_matches(&tokens, "", terms)
    }

    /// Whether the active page's section search box currently has keyboard focus.
    pub(in crate::frontend) fn section_searching(&self, window: &Window, cx: &App) -> bool {
        let Some(page) = self.section_search_page() else {
            return false;
        };
        let key = section_search_key(page);
        self.overlay
            .inputs
            .get(key.as_str())
            .is_some_and(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Current text of the section search box for `page`.
    pub(in crate::frontend) fn section_search_query(&self, page: &str, cx: &App) -> String {
        let key = section_search_key(page);
        self.overlay
            .inputs
            .get(key.as_str())
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Clears the section search box for `page` and resets its scroll state.
    pub(in crate::frontend) fn clear_section_search(
        &mut self,
        page: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = section_search_key(page);
        if let Some(input) = self.overlay.inputs.get(key.as_str()).cloned()
            && !input.read(cx).value().is_empty()
        {
            input.update(cx, |state, cx| state.set_value("", window, cx));
        }
        let rail = match page {
            "settings" => &mut self.nav.settings_rail,
            "components" => &mut self.nav.components_rail,
            _ => return,
        };
        if !rail.last_query.is_empty() || rail.filtering {
            rail.last_query.clear();
            rail.filtering = false;
            rail.reset_scroll();
        }
    }

    /// Focuses the active page's section search box (Ctrl+F on Settings or
    /// Components) and selects its existing text.
    pub(in crate::frontend) fn focus_section_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.section_search_page() else {
            return false;
        };
        let input = self.section_search_input(page, window, cx);
        Self::focus_search_input(&input, window, cx);
        cx.notify();
        true
    }

    /// The section marked in the settings' and the components' lists, and
    /// the left and the width of each page's cards as last drawn (test only).
    pub(in crate::frontend) fn section_rail_state(&self) -> Value {
        let anchors = self.nav.anchors.borrow();
        let cards = |page: &str| {
            anchors
                .get(format!("{page}-cards").as_str())
                .map(|bounds| [f32::from(bounds.left()), f32::from(bounds.size.width)])
        };
        let active = |rail: &SectionRail, all: &[&'static str]| {
            if rail.filtering {
                rail.current_key
            } else {
                rail.current_key.or_else(|| all.get(rail.current).copied())
            }
        };
        // The card pointed out, and whether all of it is in the page's view.
        let located = self.nav.located.as_ref().map(|located| {
            let scroll = self.located_scroll();
            let view = scroll.bounds();
            let shown = located.layout.get().is_some_and(|layout| {
                let card = layout.bounds + scroll.offset();
                card.top() >= view.top() && card.bottom() <= view.bottom()
            });
            json!({ "item": located.item, "shown": shown })
        });
        json!({
            "located": located,
            "settings": active(&self.nav.settings_rail, &super::settings::SECTIONS),
            "components": active(&self.nav.components_rail, &super::components::SECTIONS),
            "cards": { "settings": cards("settings"), "components": cards("components") },
            "search": {
                "settings": {
                    "sections": &self.nav.settings_rail.visible_sections,
                    "cards": self.nav.settings_rail.visible_cards,
                },
                "components": {
                    "sections": &self.nav.components_rail.visible_sections,
                    "cards": self.nav.components_rail.visible_cards,
                },
            },
            "folded": {
                "settings": &self.nav.settings_rail.folded,
                "components": &self.nav.components_rail.folded,
            },
            "atTop": {
                "settings": self.nav.settings_rail.at_top(),
                "components": self.nav.components_rail.at_top(),
            },
        })
    }

    fn section_search_box(
        &self,
        page: &'static str,
        input: &Entity<InputState>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let p = self.nav.palette;
        let state = input.read(cx);
        let value = state.value();
        let empty = value.is_empty();
        let filled = !value.trim().is_empty();
        let focused = state.focus_handle(cx).is_focused(window);
        let placeholder: SharedString = label("settings.search.placeholder").into();
        let hover = p.control_hover;
        let (border, background) = if filled {
            (
                p.accent.opacity(0.55),
                theme::mix(p.control_face, p.accent, 0.09),
            )
        } else if focused {
            (p.stroke, p.layer_strong)
        } else {
            (p.stroke, p.control_face)
        };
        let edge = if focused {
            Some(px(2.))
        } else {
            filled.then_some(px(1.))
        };
        let face = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(background)
            .when(!filled && !focused, |d| d.hover(move |s| s.bg(hover)))
            .when(edge.is_none(), |d| d.child(widgets::control_edge(&p)))
            .when(empty, |d| {
                d.child(widgets::placeholder(
                    placeholder.clone(),
                    px(34.),
                    px(10.),
                    &p,
                ))
            })
            .child(
                widgets::input(input)
                    .appearance(false)
                    .cleanable(true)
                    .h_full()
                    .pl(px(9.))
                    .gap(px(9.))
                    .text_size(theme::font(13.))
                    .aria_label(placeholder)
                    .prefix(icon("SearchIcon", if filled { p.accent } else { p.muted })),
            );
        let anchor = SharedString::from(format!("{page}-search"));
        let (test, anchors) = (self.options.test, self.nav.anchors.clone());
        div()
            .id(anchor.clone())
            .relative()
            .w_full()
            .h(px(32.))
            .child(face)
            .when_some(edge, |d, width| {
                d.child(widgets::accent_edge(p.accent, width))
            })
            .when(test, |d| {
                d.child(
                    canvas(
                        move |bounds, _, _| {
                            anchors.borrow_mut().insert(anchor.clone(), bounds);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .into_any_element()
    }

    /// A section's card as drawn: as it is, or, for a feature's setting
    /// (`SectionCard::folded`), unfolding while the feature is on and folding
    /// away while it is off (`folding`), a little after the section's folding
    /// cards before it (`rank`); none once folded away. The gap above it
    /// goes with it, so that the cards around close up. A search shows it
    /// at once.
    fn fold_card(
        &self,
        page: &'static str,
        card: SectionCard,
        rank: usize,
        filtering: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Some(fold) = card.fold.filter(|_| !filtering) else {
            return Some(card.element);
        };
        let stagger = (rank as u64 * FOLD_STAGGER_MS).min(FOLD_STAGGER_MOST);
        let id = SharedString::from(format!("{page}-fold-{}", fold.key));
        folding(id, fold.open, stagger, CARD_GAP, card.element, window, cx)
    }

    /// A page of sections in a scrolled column, the list of them on its left
    /// where the page leaves room for it, with a search box at the top of the
    /// list to filter cards. `page` names the page's elements (`<page>-content`,
    /// `<page>-search`, `<page>-nav-<key>`); `rail` is where its state lives.
    pub(super) fn section_page(
        &mut self,
        page: &'static str,
        rail: fn(&mut Desktop) -> &mut SectionRail,
        sections: Vec<RailSection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search_input = self.section_search_input(page, window, cx);
        let query = search_input.read(cx).value().to_string();
        let search_focused = search_input.read(cx).focus_handle(cx).is_focused(window);
        let tokens = section_search::parse_query(&query);
        let filtering = !tokens.is_empty();

        // Keep the rail width anchored to all sections so filtering never
        // shifts the column of cards horizontally.
        let controls = NAV_LEFT + f32::from(window.rem_size()) + NAV_GAP + NAV_RIGHT;
        let rail_width = sections.iter().fold(MIN_RAIL, |width, section| {
            let text = theme::text_width(&section.entry.name, theme::font(13.), window, cx);
            let dot = if section.entry.dot.is_some() {
                NAV_GAP + DOT
            } else {
                0.
            };
            width.max(f32::from(text.ceil()) + controls + dot)
        });

        let visible: Vec<RailSection> = if filtering {
            sections
                .into_iter()
                .filter_map(|mut section| {
                    let section_name = section.entry.name.clone();
                    section.cards.retain(|card| {
                        section_search::card_matches(&tokens, &section_name, &card.terms)
                    });
                    (!section.cards.is_empty()).then_some(section)
                })
                .collect()
        } else {
            sections
        };

        let count = visible.len();
        let visible_sections: Vec<&'static str> = visible.iter().map(|s| s.entry.key).collect();
        // A search shows the cards of a feature that is off too.
        let folded: Vec<SharedString> = visible
            .iter()
            .flat_map(|section| &section.cards)
            .filter_map(|card| card.fold.as_ref())
            .filter(|fold| !fold.open && !filtering)
            .map(|fold| fold.key.clone())
            .collect();
        let visible_cards: usize =
            visible.iter().map(|s| s.cards.len()).sum::<usize>() - folded.len();
        // Use the previous layout for the jump. Only cards still in this
        // layout will supply fresh bounds after a search or a fold.
        let located = self
            .nav
            .located
            .as_ref()
            .and_then(|located| located.layout.take());
        {
            let state = rail(self);
            if state.last_query != query {
                state.last_query = query;
                state.reset_scroll();
            }
            state.filtering = filtering;
            state.relaid = state.visible_sections != visible_sections;
            state.visible_sections = visible_sections;
            state.visible_cards = visible_cards;
            state.folded = folded;
            if state.current >= count {
                state.current = 0;
            }
            state.follow(count, located, window, cx);
            state.current_key = visible.get(state.current).map(|s| s.entry.key);
        }
        let p = self.nav.palette;
        let state = rail(self);
        let (scroll, selected, measured) =
            (state.scroll.clone(), state.current, state.width.clone());
        let width = f32::from(measured.get());
        let width = if width > 0. {
            width
        } else {
            f32::from(window.viewport_size().width) - 24.
        };
        // The gutter is kept (`scrollbar-gutter: stable`): the container query
        // and the centring see the width beside it.
        let width = width - scrollbar::SIZE;
        // Only whether the list fits beside the cards follows the measured
        // width; the column itself is sized by layout, so that it follows the
        // window in the frame it is resized in (laid out from a measurement,
        // every step of a slow resize drew one frame at the previous width
        // and the text wrapped back and forth).
        let threshold = NARROW + (rail_width - MIN_RAIL);
        let narrow = width <= threshold;
        let least = rail_width + GAP + CONTENT;
        let lead = if narrow { 0. } else { rail_width + GAP };
        let most = if narrow { least } else { lead + WIDEST };
        // A row 4 px in from the page's sides holding one column: the page's
        // width up to `least`, then half of the room beyond, up to `most`;
        // the margins either side share the rest, so that it stays centred.
        // The sections, and the list over them.
        let margin = || div().flex_grow(0.5).flex_basis(px(0.));
        let framed = |column: Div| {
            div()
                .w_full()
                .flex()
                .child(margin())
                .child(
                    column
                        .flex_grow(1.)
                        .flex_basis(px(least))
                        .min_w_0()
                        .max_w(px(most)),
                )
                .child(margin())
        };
        let (test, anchors) = (self.options.test, self.nav.anchors.clone());

        let mut rail_entries: Vec<(RailEntry, usize)> = Vec::with_capacity(visible.len());
        let mut rendered_sections: Vec<AnyElement> = Vec::with_capacity(visible.len());
        for (index, section) in visible.into_iter().enumerate() {
            let match_count = section.cards.len();
            let key = section.entry.key;
            let heading = section.entry.name.clone();
            // The folding cards of a section unfold one after another.
            let mut rank = 0;
            let mut cards = Vec::with_capacity(match_count);
            for card in section.cards {
                let folds = card.fold.is_some();
                cards.extend(self.fold_card(page, card, rank, filtering, window, cx));
                rank += usize::from(folds);
            }
            let block = div()
                .id(SharedString::from(format!("{page}-{key}")))
                .w_full()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(CARD_GAP))
                .map(|block| {
                    if section.headed {
                        block.child(
                            div()
                                .mt(px(if index == 0 { 6. } else { 28. }))
                                .mb(px(6.))
                                .text_size(theme::font(14.))
                                .font_weight(theme::LABEL_WEIGHT)
                                .text_color(p.ink)
                                .child(heading),
                        )
                    } else {
                        block.pt(px(if index == 0 { 0. } else { 12. }))
                    }
                })
                .children(cards)
                .children(section.overlays)
                .into_any_element();
            // Where tests read the cards' column: the first section's.
            let block = if test && index == 0 {
                let anchors = anchors.clone();
                let anchor = SharedString::from(format!("{page}-cards"));
                div()
                    .relative()
                    .child(block)
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                anchors.borrow_mut().insert(anchor.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .into_any_element()
            } else {
                block
            };
            rendered_sections.push(
                framed(div().pl(px(lead)).child(block))
                    .flex_shrink_0()
                    .into_any_element(),
            );
            rail_entries.push((section.entry, match_count));
        }

        if rendered_sections.is_empty() && filtering {
            let clear_anchor = SharedString::from(format!("{page}-search-clear"));
            let clear_button = {
                let btn = self
                    .btn(
                        clear_anchor.clone(),
                        label("shell.search.clear"),
                        None,
                        Tone::Plain,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.clear_section_search(page, window, cx);
                        cx.notify();
                    }));
                if test {
                    let anchors = anchors.clone();
                    let anchor = clear_anchor.clone();
                    div()
                        .relative()
                        .child(btn)
                        .child(
                            canvas(
                                move |bounds, _, _| {
                                    anchors.borrow_mut().insert(anchor.clone(), bounds);
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .into_any_element()
                } else {
                    btn.into_any_element()
                }
            };
            let empty_card = div()
                .mt(px(6.))
                .w_full()
                .px(px(24.))
                .py(px(36.))
                .border_1()
                .border_color(p.stroke)
                .rounded(px(6.))
                .bg(p.layer)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(12.))
                .child(icon("SearchIcon", p.faint).size(px(20.)))
                .child(
                    div()
                        .text_size(theme::font(13.))
                        .text_color(p.muted)
                        .child(label("settings.search.noMatch")),
                )
                .child(clear_button);
            rendered_sections.push(
                framed(div().pl(px(lead)).child(empty_card))
                    .flex_shrink_0()
                    .into_any_element(),
            );
        }

        let narrow_search = (narrow && (filtering || search_focused)).then(|| {
            framed(div().pb(px(10.)).child(self.section_search_box(
                page,
                &search_input,
                window,
                cx,
            )))
            .flex_shrink_0()
        });

        let stretch = bounce::Stretch::inside();
        let body = div()
            .id(SharedString::from(format!("{page}-content")))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col()
            .items_center()
            .pl(px(4.))
            .pr(px(4. + scrollbar::SIZE))
            .pt(px(4.))
            .pb(px(32.))
            .children(narrow_search)
            .children(rendered_sections)
            .on_scroll(cx.listener(move |this, _, _, _| rail(this).stop_following()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| rail(this).stop_following()),
            )
            .child(
                scrollbar::scrollbar(
                    SharedString::from(format!("{page}-scrollbar")),
                    &scroll,
                    p.dark,
                )
                .stretch(stretch.clone()),
            );
        let body = bounce::bouncing(
            SharedString::from(format!("{page}-bounce")),
            &scroll,
            body,
            &stretch,
        );

        let mark = gpui_kit::base::motion::transition(
            format!("{page}-nav-mark"),
            selected as f32 * 38.,
            theme::fluent(250, theme::ease_move),
            window,
            cx,
        );
        let nav_items = (!rail_entries.is_empty()).then(|| {
            div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(mark))
                        .h(px(36.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(p.stroke)
                        .bg(p.layer_strong)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(8.))
                                .w(px(3.))
                                .h(px(18.))
                                .rounded(px(2.))
                                .bg(p.accent),
                        ),
                )
                .children(rail_entries.into_iter().enumerate().map(
                    |(index, (entry, match_count))| {
                        let current = index == selected;
                        let control = SharedString::from(format!("{page}-nav-{}", entry.key));
                        gpui_kit::base::Button::new(control.clone())
                            .relative()
                            .h(px(36.))
                            .pl(px(NAV_LEFT))
                            .pr(px(NAV_RIGHT))
                            .gap(px(NAV_GAP))
                            .line_height(theme::line_height())
                            .justify_start()
                            .rounded(px(6.))
                            .text_color(if current { p.ink } else { p.muted })
                            .when(!current, |b| {
                                b.hover(move |s| s.bg(p.hover).text_color(p.ink))
                            })
                            .role(Role::Tab)
                            .accessibility_label(entry.name.clone())
                            .child(self.moving_icon(&control, entry.icon, None, None))
                            // Only an entry that changes under the pointer draws again for it.
                            .when(!current, |b| b.child(self.icon_probe(&control)))
                            .child(
                                div()
                                    .when(filtering, |d| d.min_w_0().truncate())
                                    .when(!filtering, |d| d.whitespace_nowrap())
                                    .child(entry.name),
                            )
                            .when(filtering, |b| {
                                b.child(
                                    div()
                                        .ml_auto()
                                        .flex_shrink_0()
                                        .text_size(theme::font(11.))
                                        .text_color(if current { p.muted } else { p.faint })
                                        .child(match_count.to_string()),
                                )
                            })
                            .when(!filtering && entry.dot == Some(true), |b| {
                                b.child(div().ml_auto().size(px(DOT)).rounded_full().bg(p.accent))
                            })
                            // Where tests take hold of it.
                            .when(test, |b| {
                                let anchors = anchors.clone();
                                let anchor = control.clone();
                                b.child(
                                    canvas(
                                        move |bounds, _, _| {
                                            anchors.borrow_mut().insert(anchor.clone(), bounds);
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.nav.located = None;
                                rail(this).jump(index, cx);
                                cx.notify();
                            }))
                            // The list lies over the cards: a press here is not one in
                            // them, which would hand the mark back to the scroll before
                            // the click and send it down to the last section first.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    },
                ))
        });
        let rail_column = div()
            .absolute()
            .top(px(4.))
            .left_0()
            .w(px(rail_width))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.section_search_box(page, &search_input, window, cx))
            .children(nav_items);
        // Over the scrolled column, in the same place as its sections.
        let list = div()
            .absolute()
            .inset_0()
            .pl(px(4.))
            .pr(px(4. + scrollbar::SIZE))
            .child(framed(div().relative().child(rail_column)));
        let owner = cx.entity().downgrade();
        div()
            .size_full()
            .min_h_0()
            .px(px(12.))
            .child(
                div()
                    .relative()
                    .size_full()
                    .on_prepaint(move |bounds, window, cx| {
                        let width = bounds.size.width;
                        if measured.replace(width) == width {
                            return;
                        }
                        // Drawn again only when the list moves in or out.
                        if (f32::from(width) - scrollbar::SIZE <= threshold) != narrow {
                            window.defer(cx, move |_, cx| {
                                let _ = owner.update(cx, |_, cx| cx.notify());
                            });
                        }
                    })
                    .child(body)
                    .when(!narrow, |d| d.child(list)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{SectionRail, opening_offset};
    use gpui_kit::{Pixels, point, px};

    #[test]
    fn scrollbar_input_cancels_a_deferred_jump_even_at_an_endpoint() {
        let mut rail = SectionRail::default();
        rail.open_at(3);
        rail.picked = true;
        rail.jump_wait = true;
        rail.scroll.set_offset(point(px(0.), px(-120.)));
        // The requested offset was clamped to the one measured in prepaint.
        rail.observe_scroll(px(-120.));
        assert_eq!(rail.target, Some(3));
        assert!(rail.picked && rail.jump_wait);
        // A thumb drag since prepaint takes over before the deferred jump.
        rail.scroll.set_offset(point(px(0.), px(0.)));
        rail.observe_scroll(px(-120.));
        assert!(rail.target.is_none());
        assert!(!rail.picked && !rail.jump_wait);
    }

    /// In a view 500 high over a page that scrolls 3000.
    fn opened(section: f32, card: Option<(f32, f32)>) -> Pixels {
        opening_offset(
            px(section),
            card.map(|(top, bottom)| (px(top), px(bottom))),
            px(500.),
            px(3000.),
        )
    }

    #[test]
    fn a_card_in_view_leaves_the_section_at_the_top() {
        assert_eq!(opened(800., None), px(-800.));
        assert_eq!(opened(800., Some((840., 908.))), px(-800.));
        // Up to the view's bottom edge.
        assert_eq!(opened(800., Some((1232., 1300.))), px(-800.));
    }

    #[test]
    fn a_card_below_the_view_is_scrolled_to_its_middle() {
        assert_eq!(opened(800., Some((1233., 1301.))), px(-1017.));
        assert_eq!(opened(0., Some((1400., 1500.))), px(-1200.));
        // One taller than the view shows from its top.
        assert_eq!(opened(0., Some((1400., 2000.))), px(-1400.));
    }

    #[test]
    fn opening_stays_within_what_the_page_scrolls() {
        assert_eq!(opened(3300., None), px(-3000.));
        assert_eq!(opened(3300., Some((3400., 3468.))), px(-3000.));
        assert_eq!(opened(2900., Some((3410., 3478.))), px(-3000.));
    }
}
