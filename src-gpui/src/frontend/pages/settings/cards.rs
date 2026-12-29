//! The frames of the settings cards (a setting, a feature with its state,
//! the outline of a card pointed out from elsewhere) and the controls they
//! share: toggles that run a command, segmented choices, inline text boxes.
//! The About and Components pages and the history's settings use them too.
use super::super::section_rail::{CardLayout, SectionCard};
use super::*;
use crate::frontend::layout::anchor_probe;

/// How far a card's body sits in under its title: past the icon and the gap
/// beside it.
pub(in crate::frontend) const BODY_INDENT: f32 = 36.;

impl Desktop {
    /// A button tests reach by its id (`clickAnchor`).
    pub(super) fn anchored(
        &self,
        id: impl Into<SharedString>,
        button: impl IntoElement,
    ) -> AnyElement {
        div()
            .relative()
            .child(button)
            .child(anchor_probe(id, self.nav.anchors.clone()))
            .into_any_element()
    }

    /// A card glyph at the cards' 20 px.
    pub(in crate::frontend) fn glyph(&self, name: &str) -> AnyElement {
        icon(name, self.nav.palette.ink)
            .size(px(20.))
            .into_any_element()
    }

    /// Keep measuring the target after its outline fades, until the
    /// location expires. Other cards have no outline or measurement.
    pub(super) fn located_tint(&self, id: &str) -> Option<f32> {
        self.nav
            .located
            .as_ref()
            .filter(|located| located.item == id)
            .map(|located| 1. - theme::ease_out((located.at.elapsed().as_secs_f32() / 1.8).min(1.)))
    }

    /// A located card's border and fill: eased
    /// from the accent and from 12 % accent back to the card's own.
    pub(super) fn located_colors(&self, tint: Option<f32>) -> (Hsla, Hsla) {
        let p = self.nav.palette;
        let tint = tint.unwrap_or_default();
        if tint <= 0. {
            return (p.stroke, p.layer);
        }
        (
            theme::mix(p.stroke, p.accent, tint),
            theme::mix(p.layer, theme::mix(p.layer, p.accent, 0.12), tint),
        )
    }

    /// The scroll of the page that a card is pointed out on.
    pub(in crate::frontend) fn located_scroll(&self) -> &ScrollHandle {
        if self.nav.page == Page::Components {
            &self.nav.components_rail.scroll
        } else {
            &self.nav.settings_rail.scroll
        }
    }

    /// A located card's 1 px accent ring just outside its border (the
    /// keyframe's `box-shadow: 0 0 0 1px`), fading with it. Absolute inside
    /// the card: a GPUI shadow would tint the translucent card under it.
    /// It notes where the card is, for the page to scroll to.
    pub(super) fn located_ring(&self, tint: Option<f32>) -> Option<AnyElement> {
        let tint = tint?;
        let layout = self.nav.located.as_ref()?.layout.clone();
        let scroll = self.located_scroll().clone();
        Some(
            div()
                .absolute()
                .top(px(-2.))
                .left(px(-2.))
                .right(px(-2.))
                .bottom(px(-2.))
                .rounded(px(7.))
                .border_1()
                .border_color(self.nav.palette.accent.opacity(tint))
                .child(
                    canvas(
                        move |ring, _, _| {
                            let offset = scroll.offset();
                            layout.set(Some(CardLayout {
                                bounds: ring - offset,
                                scroll_y: offset.y,
                            }));
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .into_any_element(),
        )
    }

    /// A card's failure as the card shows it (in its own color, set by the
    /// card): the text, and below it a link that opens the guide's section on
    /// resolving it, where there is one. The link is a ghost button whose
    /// label lines up with the text; tests reach it as `<id>-help`.
    pub(in crate::frontend) fn card_error(
        &self,
        id: &str,
        error: CardError,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(help) = error.help else {
            return error.text.into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .child(error.text)
            .child(self.help_link(id, help, cx))
            .into_any_element()
    }

    /// The link under an error that opens the guide's section on resolving
    /// it: a small ghost button pulled left by its padding, so that its label
    /// starts where the text above it does. Tests reach it as `<id>-help`.
    pub(in crate::frontend) fn help_link(
        &self,
        id: &str,
        help: crate::help::Help,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let anchor = format!("{id}-help");
        let link = self
            .btn_small(
                anchor.clone(),
                label("settings.errorHelp"),
                Some("ExternalIcon"),
                Tone::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request(
                    crate::app_command::AppCommand::OpenHelp { help },
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            }));
        div()
            .relative()
            .mt(px(2.))
            .ml(px(-8.))
            .child(link)
            .child(anchor_probe(anchor, self.nav.anchors.clone()))
            .into_any_element()
    }

    /// `card_error` for an error that may be there.
    pub(in crate::frontend) fn card_error_opt(
        &self,
        id: &str,
        error: Option<CardError>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        error.map(|error| self.card_error(id, error, cx))
    }

    /// One setting row: icon, title and description, controls on the right.
    pub(in crate::frontend) fn setting(
        &self,
        id: &str,
        glyph: AnyElement,
        title: impl IntoElement,
        desc: Option<AnyElement>,
        error: Option<AnyElement>,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        self.setting_card(id, glyph, title, desc, error, controls, None)
    }

    /// A setting with a part of its own below its title and description: a
    /// table of options, previews to choose from. The icon stays beside the
    /// title, as on the other cards, rather than in the middle of the card's
    /// height; the part lines up with the title.
    pub(in crate::frontend) fn setting_with_body_opt(
        &self,
        id: &str,
        glyph: &str,
        title: &str,
        desc: Option<&str>,
        body: AnyElement,
    ) -> SectionCard {
        let title = label(title);
        let desc = desc.map(label);
        let element = self.setting_card(
            id,
            self.glyph(glyph),
            title.clone(),
            desc.clone().map(|d| d.into_any_element()),
            None,
            Vec::new(),
            Some(body),
        );
        let terms: Vec<String> = std::iter::once(title).chain(desc).collect();
        SectionCard::new(element, terms)
    }

    pub(in crate::frontend) fn setting_with_body(
        &self,
        id: &str,
        glyph: &str,
        title: &str,
        desc: &str,
        body: AnyElement,
    ) -> SectionCard {
        self.setting_with_body_opt(id, glyph, title, Some(desc), body)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::frontend) fn setting_card(
        &self,
        id: &str,
        glyph: AnyElement,
        title: impl IntoElement,
        desc: Option<AnyElement>,
        error: Option<AnyElement>,
        controls: Vec<AnyElement>,
        body: Option<AnyElement>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let body = body.map(|body| {
            div()
                .pt(px(10.))
                .pl(px(BODY_INDENT))
                .text_size(theme::font(13.))
                .text_color(p.ink)
                .child(body)
                .into_any_element()
        });
        self.setting_frame(id, glyph, title, desc, error, controls, body)
    }

    /// A setting's card with `below` under its header, up to the card's sides:
    /// what sits there keeps its own room and indent, so that it can fold away
    /// with them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn setting_frame(
        &self,
        id: &str,
        glyph: AnyElement,
        title: impl IntoElement,
        desc: Option<AnyElement>,
        error: Option<AnyElement>,
        controls: Vec<AnyElement>,
        below: Option<AnyElement>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let tint = self.located_tint(id);
        let (border, fill) = self.located_colors(tint);
        let description = div()
            .min_w_0()
            .flex_grow(1.)
            .flex_basis(px(176.))
            .flex()
            .items_center()
            .gap(px(16.))
            // A card is at least 68 high: this less its padding and border.
            .min_h(px(42.))
            .child(
                div()
                    .w(px(20.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().child(title))
                    .when_some(desc, |d, desc| {
                        d.child(
                            div()
                                .mt(px(2.))
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(desc),
                        )
                    })
                    .when_some(error, |d, error| {
                        d.child(
                            div()
                                .mt(px(4.))
                                .text_size(theme::font(12.))
                                .text_color(p.danger)
                                .child(error),
                        )
                    }),
            );
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(8.))
            .child(description)
            .when(!controls.is_empty(), |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("setting-{id}-controls")))
                        .max_w_full()
                        .overflow_x_scroll()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.))
                        .children(controls),
                )
            });
        div()
            .id(SharedString::from(format!("setting-{id}")))
            .flex()
            .flex_col()
            .px(px(16.))
            .py(px(12.))
            .border_1()
            .border_color(border)
            .rounded(px(6.))
            .bg(fill)
            .children(self.located_ring(tint))
            .child(header)
            .children(below)
            .into_any_element()
    }

    pub(in crate::frontend) fn setting_text(
        &self,
        id: &str,
        glyph: &str,
        title: &str,
        desc: &str,
        controls: Vec<AnyElement>,
    ) -> SectionCard {
        let title = label(title);
        let desc = label(desc);
        let element = self.setting(
            id,
            self.glyph(glyph),
            title.clone(),
            Some(desc.clone().into_any_element()),
            None,
            controls,
        );
        SectionCard::new(element, [title, desc])
    }

    /// A note under a setting's description, with its icon in `color`: why
    /// the setting does not apply for now, or what to mind.
    pub(in crate::frontend) fn setting_note(
        &self,
        glyph: &str,
        color: Hsla,
        text: String,
    ) -> AnyElement {
        div()
            .mt(px(6.))
            .flex()
            .gap(px(6.))
            .text_color(self.nav.palette.ink)
            .child(div().flex_shrink_0().mt(px(1.)).child(icon(glyph, color)))
            .child(div().flex_1().min_w_0().child(text))
            .into_any_element()
    }

    /// One feature, one card (FeatureCard): what it is and its state on top;
    /// below a divider, what it reports beside what can be done.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn feature(
        &self,
        id: &str,
        glyph: &str,
        title: String,
        desc: String,
        state: String,
        tone: &str,
        note: AnyElement,
        error: Option<AnyElement>,
        controls: Vec<AnyElement>,
        footer: Option<String>,
    ) -> SectionCard {
        let terms = [title.clone(), desc.clone()];
        let p = self.nav.palette;
        let tint = self.located_tint(id);
        let (border, fill) = self.located_colors(tint);
        let element = div()
            .id(SharedString::from(format!("setting-{id}")))
            .flex()
            .flex_col()
            .border_1()
            .border_color(border)
            .rounded(px(6.))
            .bg(fill)
            .children(self.located_ring(tint))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_x(px(16.))
                    .gap_y(px(8.))
                    .px(px(16.))
                    .py(px(14.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_grow(1.)
                            .flex_basis(px(176.))
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .child(div().w(px(20.)).flex_shrink_0().child(self.glyph(glyph)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(title)
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .text_size(theme::font(12.))
                                            .text_color(p.muted)
                                            .child(desc),
                                    ),
                            ),
                    )
                    .child(self.state_pill(state, tone)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .min_h(px(52.))
                    .pl(px(52.))
                    .pr(px(16.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.stroke)
                    .flex_wrap()
                    .when(id == "taskManager", |d| d.flex_col().items_start())
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .when(id == "taskManager", |d| d.w_full())
                            .when(id != "taskManager", |d| d.flex_basis(px(140.)))
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(note)
                            .when_some(error, |d, error| {
                                d.child(div().mt(px(4.)).text_color(p.danger).child(error))
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("feature-{id}-controls")))
                            .max_w_full()
                            .overflow_x_scroll()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .when(id == "taskManager", |d| d.w_full())
                            .children(controls),
                    ),
            )
            .when_some(footer, |d, footer| {
                d.child(
                    div()
                        .pl(px(52.))
                        .pr(px(16.))
                        .pb(px(12.))
                        .text_size(theme::font(12.))
                        .text_color(p.faint)
                        .child(footer),
                )
            })
            .into_any_element();
        SectionCard::new(element, terms)
    }

    /// A settings toggle running a typed command builder, named for assistive
    /// technology by the catalog text `title`: the title of the setting it switches.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::frontend) fn setting_toggle(
        &self,
        id: &str,
        title: &str,
        value: bool,
        make: fn(bool) -> crate::app_command::AppCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.toggle(
            id.to_owned(),
            label(title),
            value,
            false,
            move |this, on, window, cx| {
                this.request(
                    make(on),
                    Some(Answer::Settings),
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                );
            },
            window,
            cx,
        )
    }

    /// A segmented choice that saves a command or a preference.
    pub(in crate::frontend) fn setting_choices(
        &self,
        key: &str,
        selected: &str,
        options: &[(&str, String)],
        make: Option<fn(&str) -> crate::app_command::UiCommand>,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.segments(
            format!("setting-{key}"),
            options
                .iter()
                .map(|(value, name)| {
                    (
                        name.clone(),
                        None,
                        if let Some(make) = make {
                            FrontendAction::Invoke(make(value))
                        } else {
                            FrontendAction::Preference(key.into(), json!(value))
                        },
                        selected == *value,
                    )
                })
                .collect(),
            cx,
        )
    }

    /// An inline text box kept across frames; Enter runs `submit`. The card
    /// draws its placeholder (`Desktop::text_field`).
    pub(super) fn inline_input(
        &mut self,
        key: &str,
        initial: &str,
        submit: fn(&mut Desktop, &mut Window, &mut Context<Desktop>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(input) = self.overlay.inputs.get(key).cloned() {
            return input;
        }
        let initial = initial.to_owned();
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(initial, window, cx);
            state
        });
        let error_key = key.to_owned();
        self.subscriptions.push(cx.subscribe_in(
            &input,
            window,
            move |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.overlay.errors.remove(&error_key);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => submit(this, window, cx),
                _ => {}
            },
        ));
        self.overlay.inputs.insert(key.into(), input.clone());
        input
    }
}
