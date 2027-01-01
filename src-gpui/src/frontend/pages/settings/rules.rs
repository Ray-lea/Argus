//! Rules: how many there are, and the way to the window that keeps them.
use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::rules::Show;

impl Desktop {
    pub(super) fn rules_setting(&self, cx: &mut Context<Self>) -> SectionCard {
        use argus_core::rules::RulePower;
        let separate = self.held.settings.uses_power_rules();
        let rules = self
            .held
            .settings
            .rules
            .iter()
            .filter(|r| (r.schedule.power != RulePower::Normal) == separate);
        let count = rules.clone().count();
        let enabled = rules.clone().filter(|rule| rule.enabled).count();
        let title = label("settings.rules.title");
        let desc = if count == 0 {
            label("settings.rules.none")
        } else {
            tr!("settings.rules.count", count = count, enabled = enabled)
        };
        let p = self.nav.palette;
        let modes = [
            (false, "rules-same", "settings.rules.same"),
            (true, "rules-split", "settings.rules.split"),
        ]
        .map(|(mode, id, key)| {
            self.btn(id, label(key), None, Tone::Plain)
                .when(mode == separate, |button| {
                    button.border_color(p.accent).bg(p.accent.opacity(0.14))
                })
                .aria_selected(mode == separate)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.held.settings.uses_power_rules() != mode {
                        this.save_rule_cores(cx);
                        this.edit_settings(
                            crate::frontend::backend::settings_edit::power_mode(mode),
                            window,
                            cx,
                        )
                    }
                }))
        });
        let mut terms = vec![
            title.clone(),
            label("settings.rules.window"),
            label("settings.rules.same"),
            label("settings.rules.split"),
        ];
        let lists: &[_] = if separate {
            &[
                (
                    RulePower::PluggedIn,
                    "rules-manage-ac",
                    "settings.rules.manageAc",
                ),
                (
                    RulePower::Battery,
                    "rules-manage-battery",
                    "settings.rules.manageBattery",
                ),
            ]
        } else {
            &[(RulePower::Normal, "rules-manage", "settings.rules.manage")]
        };
        let row = || div().flex().flex_wrap().gap(px(8.));
        let mut manage = row();
        for &(power, id, key) in lists {
            let text = label(key);
            terms.push(text.clone());
            manage = manage.child(
                self.btn(id, text, None, Tone::Plain)
                    .children(self.options.test.then(|| {
                        crate::frontend::layout::anchor_probe(id, self.nav.anchors.clone())
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_rules(Show::Power(power), window, cx)
                    })),
            );
        }
        terms.extend(rules.map(|rule| rule.name.clone()));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(row().children(modes))
            .children(separate.then(|| {
                div()
                    .text_color(p.muted)
                    .child(label("settings.rules.powerNote"))
            }))
            .child(manage);
        let card = self.setting_card(
            "rules",
            self.glyph("RulesIcon"),
            title,
            Some(desc.into_any_element()),
            None,
            Vec::new(),
            Some(body.into_any_element()),
        );
        SectionCard::new(card, terms)
    }
}
