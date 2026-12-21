//! The marks after process names (`argus_view_logic::name_marks`): one
//! card with a switch for each mark, after the leak alerts' card.
use super::*;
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
    /// The card: what the marks are for, and below, a switch for each.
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
        let mut body = div().flex().flex_col().gap(px(10.));
        for (key, title, desc) in MARKS {
            let on = match key {
                name_marks::HUNG => shown.hung,
                name_marks::SIGNATURE => shown.signature,
                name_marks::X86 => shown.x86,
                _ => shown.elevated,
            };
            let title = label(title);
            let desc = desc.map(label);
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
            terms.push(title);
            terms.extend(desc);
        }
        let element = self.setting_card(
            "nameMarks",
            self.glyph("NameMarksIcon"),
            terms[0].clone(),
            Some(terms[1].clone().into_any_element()),
            None,
            Vec::new(),
            Some(body.into_any_element()),
        );
        SectionCard::new(element, terms)
    }
}
