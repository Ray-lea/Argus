//! What the onboarding's first step says about where Argus comes from: free
//! and open source, able to act with administrator rights, so to be downloaded
//! from the project's own two places only. Each is a card that shows its full
//! address and opens it, so a copy from elsewhere can be told by comparison.
use super::super::*;
use crate::app_command::AppCommand;
use std::ops::Range;

/// The size of a card's mark.
const MARK: f32 = 36.;

/// The text without its `<b>…</b>`, and where the marked part lies in it.
fn marked(template: &str) -> (String, Option<Range<usize>>) {
    let parts = template
        .split_once("<b>")
        .and_then(|(before, rest)| Some((before, rest.split_once("</b>")?)));
    match parts {
        Some((before, (marked, after))) => (
            format!("{before}{marked}{after}"),
            Some(before.len()..before.len() + marked.len()),
        ),
        None => (template.to_owned(), None),
    }
}

impl Desktop {
    /// The declaration and the two cards, with the only website named below.
    pub(super) fn onboarding_sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let homepage = text(argus_app::config::manifest(), "homepage");
        let (intro, lead) = marked(&label("onboarding.welcome.intro"));
        let lead = lead.map(|range| {
            (
                range,
                HighlightStyle {
                    color: Some(p.ink),
                    font_weight: Some(theme::LABEL_WEIGHT),
                    ..Default::default()
                },
            )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .flex_shrink_0()
            .child(
                div()
                    .text_color(p.muted)
                    .child(StyledText::new(intro).with_highlights(lead)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    // Side by side where both addresses show in full, one
                    // above the other in small windows and with large text.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(self.source_card(
                                "website",
                                widgets::logo(MARK).into_any_element(),
                                homepage,
                                p.accent,
                                || AppCommand::OpenHomepage,
                                cx,
                            ))
                            .child(self.source_card(
                                "repository",
                                widgets::github_mark(MARK, &p).into_any_element(),
                                crate::updater::REPO,
                                p.ink,
                                || AppCommand::OpenRepository,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(tr!(
                                "onboarding.welcome.only",
                                site = widgets::shown_address(homepage)
                            )),
                    ),
            )
            .into_any_element()
    }

    /// One of the two places, in the colours of its card on the About page
    /// (`project_link`): the whole card opens the address it shows.
    fn source_card(
        &self,
        id: &'static str,
        mark: AnyElement,
        url: &str,
        tone: Hsla,
        command: fn() -> AppCommand,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let title = label(&format!("settings.about.links.{id}.title"));
        let lifted = theme::mix(p.layer, tone, 0.12);
        // Muted where the link is drawn in ink, as on the About page.
        let address = if tone == p.ink {
            p.muted
        } else {
            theme::mix(tone, p.ink, 0.25)
        };
        let anchors = self.nav.anchors.clone();
        let anchor = SharedString::from(format!("onboarding-source-{id}"));
        gpui_kit::base::Button::new(anchor.clone())
            .relative()
            .flex_auto()
            .min_w_0()
            .flex()
            .items_center()
            .justify_start()
            .gap(px(10.))
            .px(px(14.))
            .py(px(12.))
            .border_1()
            .border_color(tone.opacity(0.28))
            .rounded(px(8.))
            .bg(theme::mix(p.layer, tone, 0.06))
            .hover(move |s| s.bg(lifted).border_color(tone.opacity(0.55)))
            .role(Role::Link)
            .accessibility_label(title.clone())
            .child(mark)
            .child(
                div()
                    .flex_auto()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .line_height(relative(1.4))
                    .child(
                        div()
                            .truncate()
                            .font_family(theme::display_font())
                            .text_size(theme::font(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::font(12.))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(address)
                            .child(widgets::shown_address(url).to_owned()),
                    ),
            )
            .child(icon("ExternalIcon", p.muted).size(px(14.)).flex_shrink_0())
            // Where tests take hold of it.
            .when(self.options.test, |d| {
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
            .on_click(cx.listener(move |this, _, window, cx| {
                this.request(
                    command(),
                    None,
                    crate::app_command::RequestMeta::default(),
                    window,
                    cx,
                )
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::marked;

    #[test]
    fn the_marked_part_is_found_wherever_it_stands() {
        assert_eq!(marked("<b>One.</b> Two."), ("One. Two.".into(), Some(0..4)));
        // Byte offsets, as the highlights take them.
        assert_eq!(marked("一<b>二。</b>三"), ("一二。三".into(), Some(3..9)));
    }

    #[test]
    fn a_text_without_a_whole_mark_stays_as_written() {
        assert_eq!(marked("One."), ("One.".into(), None));
        assert_eq!(marked("<b>One."), ("<b>One.".into(), None));
    }
}
