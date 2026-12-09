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

/// One card inside a section, paired with the localized text searched by the
/// section rail's search box.
pub(in crate::frontend) struct SectionCard {
    pub terms: Vec<String>,
    pub element: AnyElement,
}

impl SectionCard {
    pub(in crate::frontend) fn new(
        element: AnyElement,
        terms: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            terms: terms.into_iter().filter(|t| !t.is_empty()).collect(),
            element,
        }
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
    pub cards: Vec<SectionCard>,
    pub overlays: Vec<AnyElement>,
}

impl SectionRail {
    /// Shows `index` when the page is next laid out, marking it.
    pub(in crate::frontend) fn open_at(&mut self, index: usize) {
        self.current = index;
        self.current_key = None;
        self.filtering = false;
        self.target = Some(index);
    }

    fn reset_scroll(&mut self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.current = 0;
        self.current_key = None;
        self.target = None;
        self.picked = false;
        self.jump_wait = false;
        self.glide = None;
    }

    /// Moves the mark with the scroll, unless a section was just picked;
    /// shows a section opened, and plays a picked section's smooth scroll.
    fn follow(&mut self, count: usize, window: &mut Window, cx: &App) {
        if count == 0 {
            self.current = 0;
            self.target = None;
            self.glide = None;
            return;
        }
        let handle = self.scroll.clone();
        let container = handle.bounds();
        if let Some(index) = self.target.take() {
            // Wait for one layout after the request: the page may be arriving,
            // or its text may have reflowed (a language change) since the last.
            let fresh = std::mem::replace(&mut self.jump_wait, false);
            self.current = index;
            self.picked = true;
            match handle.bounds_for_item(index) {
                Some(child) if fresh && container.size.height > px(0.) => {
                    let target = (container.top() - child.top())
                        .max(-handle.max_offset().y)
                        .min(px(0.));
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
        if self.picked || container.size.height <= px(0.) {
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
        self.target = None;
        self.glide = None;
        self.picked = false;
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
        input.update(cx, |state, cx| state.focus(window, cx));
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        });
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
        json!({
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
        let mac = theme::mac();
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
            (if mac { p.accent } else { p.stroke }, p.layer_strong)
        } else {
            (p.stroke, p.control_face)
        };
        let edge = if mac {
            None
        } else if focused {
            Some(px(2.))
        } else {
            filled.then_some(px(1.))
        };
        let face = div()
            .relative()
            .size_full()
            .flex()
            .items_center()
            .rounded(px(if mac { 6. } else { 4. }))
            .border_1()
            .border_color(border)
            .bg(background)
            .when(!filled && !focused, |d| d.hover(move |s| s.bg(hover)))
            .when(edge.is_none() && !mac, |d| {
                d.child(widgets::control_edge(&p))
            })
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
            .h(px(if mac { 28. } else { 32. }))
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
        let visible_cards: usize = visible.iter().map(|s| s.cards.len()).sum();
        {
            let state = rail(self);
            if state.last_query != query {
                state.last_query = query;
                state.reset_scroll();
            }
            state.filtering = filtering;
            state.visible_sections = visible_sections;
            state.visible_cards = visible_cards;
            if state.current >= count {
                state.current = 0;
            }
            state.follow(count, window, cx);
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
            let cards = section.cards.into_iter().map(|card| card.element);
            let block = div()
                .id(SharedString::from(format!("{page}-{key}")))
                .w_full()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .child(
                    div()
                        .mt(px(if index == 0 { 6. } else { 28. }))
                        .mb(px(6.))
                        .text_size(theme::font(14.))
                        .font_weight(theme::LABEL_WEIGHT)
                        .text_color(p.ink)
                        .child(heading),
                )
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
            .on_scroll(cx.listener(move |this, _, _, _| rail(this).picked = false))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, _| rail(this).picked = false),
            )
            .child(scrollbar::scrollbar(
                SharedString::from(format!("{page}-scrollbar")),
                &scroll,
                p.dark,
            ));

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
                        // macOS marks the chosen section with the filled entry
                        // alone; Windows adds the 1 px ring and accent bar.
                        .border_1()
                        .border_color(if theme::mac() {
                            gpui_kit::gpui::transparent_black()
                        } else {
                            p.stroke
                        })
                        .bg(if theme::mac() {
                            p.hover_strong
                        } else {
                            p.layer_strong
                        })
                        .when(!theme::mac(), |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(8.))
                                    .w(px(3.))
                                    .h(px(18.))
                                    .rounded(px(2.))
                                    .bg(p.accent),
                            )
                        }),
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
