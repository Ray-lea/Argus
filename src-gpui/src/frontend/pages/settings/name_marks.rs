//! The marks after process names (`argus_view_logic::name_marks`): one
//! card, after the leak alerts' card, that says how many are on and unfolds
//! a switch for each.
use super::super::section_rail::folding;
use super::*;
use crate::frontend::layout::anchor_probe;
use argus_view_logic::name_marks;

/// Each mark's preference, its title and what it covers, in the order the
/// marks follow a name.
const MARKS: [(&str, &str, Option<&str>); 4] = [
    (
        name_marks::HUNG,
        "settings.nameMarks.hung",
        Some("settings.nameMarks.hungDesc"),
    ),
    (
        name_marks::SIGNATURE,
        "settings.nameMarks.signature",
        Some("settings.nameMarks.signatureDesc"),
    ),
    (
        name_marks::ELEVATED,
        "settings.nameMarks.elevated",
        Some("settings.nameMarks.elevatedDesc"),
    ),
    (name_marks::X86, "settings.nameMarks.x86", None),
];

impl Desktop {
    /// The card: what the marks are for and how many are on, and unfolded
    /// below, a switch for each. A search for one of them unfolds it, too.
    pub(super) fn name_marks_setting(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SectionCard {
        let p = self.nav.palette;
        let shown = name_marks::Shown::load(&self.prefs);
        let mut terms = vec![
            label("settings.nameMarks.title"),
            label("settings.nameMarks.desc"),
        ];
        // In from the edge as the cards' bodies are, and folding away with the
        // room above it.
        let mut body = div()
            .pt(px(10.))
            .pl(px(cards::BODY_INDENT))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(theme::font(13.))
            .text_color(p.ink);
        let (mut count, mut found) = (0, false);
        for (key, title, desc) in MARKS {
            let on = match key {
                name_marks::HUNG => shown.hung,
                name_marks::SIGNATURE => shown.signature,
                name_marks::X86 => shown.x86,
                _ => shown.elevated,
            };
            count += usize::from(on);
            let title = label(title);
            let desc = desc.map(label);
            let own: Vec<String> = [title.clone()].into_iter().chain(desc.clone()).collect();
            found |= self.section_search_finds("settings", &own, cx);
            let switch = self.toggle(
                key,
                title.clone(),
                on,
                false,
                move |this, on, window, cx| this.preference(key, json!(on), window, cx),
                window,
                cx,
            );
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(title.clone())
                            .when_some(desc.clone(), |d, desc| {
                                d.child(
                                    div()
                                        .text_size(theme::font(12.))
                                        .text_color(p.muted)
                                        .child(desc),
                                )
                            }),
                    )
                    .child(switch),
            );
            terms.extend(own);
        }
        let open = self.nav.name_marks_open || found;
        let summary = div()
            .text_size(theme::font(12.))
            .font_features(theme::tabular())
            .text_color(p.muted)
            .child(tr!(
                "settings.nameMarks.summary",
                on = count,
                total = MARKS.len()
            ));
        let mut controls = vec![summary.into_any_element()];
        // Nothing to fold while a search holds it open.
        if !found {
            let toggle = SharedString::from("nameMarks-toggle");
            controls.push(
                self.btn_small(
                    toggle.clone(),
                    label(if open {
                        "common.collapse"
                    } else {
                        "common.expand"
                    }),
                    None,
                    Tone::Ghost,
                )
                .aria_expanded(open)
                .child(self.moving_icon(
                    &toggle,
                    if open { "ChevronUp" } else { "ChevronDown" },
                    Some(p.ink),
                    Some(px(12.)),
                ))
                .child(self.icon_probe(&toggle))
                .when(self.options.test, |button| {
                    button.child(anchor_probe(toggle.clone(), self.nav.anchors.clone()))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.nav.name_marks_open = !this.nav.name_marks_open;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        let switches = folding(
            "nameMarks-switches".into(),
            open,
            0,
            0.,
            body.into_any_element(),
            window,
            cx,
        );
        let element = self.setting_frame(
            "nameMarks",
            self.glyph("NameMarksIcon"),
            terms[0].clone(),
            Some(terms[1].clone().into_any_element()),
            None,
            controls,
            switches,
        );
        SectionCard::new(element, terms)
    }
}
