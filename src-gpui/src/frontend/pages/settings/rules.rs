//! Rules: how many there are, and the way to the window that keeps them.
use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::rules::Show;

impl Desktop {
    pub(super) fn rules_setting(&self, cx: &mut Context<Self>) -> SectionCard {
        let rules = &self.held.settings.rules;
        let enabled = rules.iter().filter(|rule| rule.enabled).count();
        let title = label("settings.rules.title");
        let desc = if rules.is_empty() {
            label("settings.rules.none")
        } else {
            tr!(
                "settings.rules.count",
                count = rules.len(),
                enabled = enabled
            )
        };
        let manage = label("settings.rules.manage");
        let open = self
            .btn("rules-manage", manage.clone(), None, Tone::Plain)
            .children(self.options.test.then(|| {
                crate::frontend::layout::anchor_probe("rules-manage", self.nav.anchors.clone())
            }))
            .on_click(cx.listener(|this, _, window, cx| this.open_rules(Show::Rules, window, cx)))
            .into_any_element();
        let card = self.setting(
            "rules",
            self.glyph("RulesIcon"),
            title.clone(),
            Some(desc.into_any_element()),
            None,
            vec![open],
        );
        let programs = rules.iter().map(|rule| rule.name.clone());
        let terms: Vec<String> = [title, manage, label("settings.rules.window")]
            .into_iter()
            .chain(programs)
            .collect();
        SectionCard::new(card, terms)
    }
}
