//! Rules: the priority and efficiency mode given to processes by name, and
//! how often each rule was applied, denied or failed.
use argus_core::actions::Priority;
use argus_core::rules::{ProcessRule, RuleStats};

use super::super::section_rail::SectionCard;
use super::*;
use crate::frontend::backend::settings_edit;
use crate::frontend::widgets::{ButtonExt, Field, Tone};

/// The priorities a rule can give, highest first, each with the text that
/// names it.
const RULE_PRIORITIES: [(Priority, &str); 6] = [
    (Priority::Realtime, "processes.priority.realtime"),
    (Priority::High, "processes.priority.high"),
    (Priority::AboveNormal, "processes.priority.aboveNormal"),
    (Priority::Normal, "processes.priority.normal"),
    (Priority::BelowNormal, "processes.priority.belowNormal"),
    (Priority::Idle, "processes.priority.idle"),
];

impl Desktop {
    // ---- Rules ------------------------------------------------------------------

    fn add_rule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(input) = self.overlay.inputs.get("ruleDraft").cloned() else {
            return;
        };
        let name = input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let in_flight = self.awaits(&Answer::Settings);
        if settings_edit::rule_shown_now(&self.held.settings.rules, &name, in_flight).is_some() {
            self.overlay.errors.insert(
                "ruleDraft".into(),
                tr!("settings.rules.exists", name = name).into(),
            );
            cx.notify();
            return;
        }
        let id = format!(
            "native-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let rule = ProcessRule {
            id: id.clone(),
            name,
            enabled: true,
            priority: None,
            efficiency: Some(true),
        };
        // Shown once saved; a rule the program has already is shown instead.
        self.nav.focus_rule = Some((id, Instant::now()));
        self.edit_settings(settings_edit::add_rule(rule), window, cx);
        input.update(cx, |state, cx| state.set_value("", window, cx));
        self.overlay.errors.remove("ruleDraft");
        cx.notify();
    }

    /// Saves the rules with `change` made to the rule `id`.
    fn update_rule(
        &mut self,
        id: &str,
        change: impl Fn(&mut ProcessRule) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = id.to_owned();
        let edit = settings_edit::rules(move |rules| {
            for rule in rules.iter_mut().filter(|rule| rule.id == id) {
                change(rule);
            }
        });
        self.edit_settings(edit, window, cx);
    }

    pub(super) fn rule_cards(
        &mut self,
        cards: &mut Vec<SectionCard>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.nav.palette;
        let input = self.inline_input(
            "ruleDraft",
            "",
            |this, window, cx| this.add_rule(window, cx),
            window,
            cx,
        );
        let draft = input.read(cx).value().trim().to_owned();
        let add = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().w(px(220.)).child(self.text_field(
                &input,
                widgets::input(&input),
                Field::Boxed,
                label("settings.rules.placeholder").into(),
                true,
                window,
                cx,
            )))
            .child(
                self.btn("rule-add", label("settings.rules.add"), None, Tone::Plain)
                    .inert(draft.is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.add_rule(window, cx))),
            )
            .into_any_element();
        cards.push(SectionCard::new(
            self.setting(
                "rules",
                self.glyph("BoltIcon"),
                label("settings.rules.title"),
                Some(label("settings.rules.desc").into_any_element()),
                self.overlay
                    .errors
                    .get("ruleDraft")
                    .map(|error| error.text.clone().into_any_element()),
                vec![add],
            ),
            [
                label("settings.rules.title"),
                label("settings.rules.desc"),
                label("settings.rules.placeholder"),
            ],
        ));
        let stats = self.held.rule_stats.get();
        for rule in &self.held.settings.rules {
            let id = rule.id.clone();
            let name = rule.name.as_str();
            let enabled = rule.enabled;
            let process = self.snapshot.as_ref().and_then(|s| {
                s.processes
                    .iter()
                    .find(|q| model::same_executable_name(&q.name, name))
            });
            let summary = if rule.priority.is_none() && rule.efficiency.is_none() {
                label("settings.rules.summary.noAction")
            } else if !enabled {
                label("settings.rules.summary.disabled")
            } else {
                let RuleStats {
                    applied,
                    denied,
                    failed,
                } = stats
                    .and_then(|stats| stats.get(&rule.id))
                    .copied()
                    .unwrap_or_default();
                if applied == 0 && denied == 0 && failed == 0 {
                    label("settings.rules.summary.notSeen")
                } else {
                    let mut parts = vec![];
                    if applied > 0 {
                        parts.push(tr!("settings.rules.summary.applied", count = applied));
                    }
                    if denied > 0 {
                        parts.push(tr!("settings.rules.summary.denied", count = denied));
                    }
                    if failed > 0 {
                        parts.push(tr!("settings.rules.summary.failed", count = failed));
                    }
                    tr!(
                        "settings.rules.summary.sentence",
                        parts = parts.join(&label("settings.rules.summary.separator"))
                    )
                }
            };
            // Keeping the priority comes first, then the priorities.
            let priority = {
                let id = id.clone();
                let options = std::iter::once(label("settings.rules.priority.keep"))
                    .chain(RULE_PRIORITIES.iter().map(|(_, key)| {
                        tr!("settings.rules.priority.option", priority = label(key))
                    }))
                    .collect();
                let current = match rule.priority {
                    None => Some(0),
                    Some(priority) => RULE_PRIORITIES
                        .iter()
                        .position(|(known, _)| *known == priority)
                        .map(|index| index + 1),
                };
                self.select(
                    format!("rule-priority-{id}"),
                    tr!("settings.rules.priority.label", name = name),
                    options,
                    current,
                    false,
                    move |this, index, window, cx| {
                        let priority = index.checked_sub(1).map(|index| RULE_PRIORITIES[index].0);
                        this.update_rule(&id, move |rule| rule.priority = priority, window, cx);
                    },
                    cx,
                )
            };
            let efficiency = {
                let id = id.clone();
                let current = match rule.efficiency {
                    None => 0,
                    Some(true) => 1,
                    Some(false) => 2,
                };
                self.select(
                    format!("rule-efficiency-{id}"),
                    tr!("settings.rules.efficiency.label", name = name),
                    vec![
                        label("settings.rules.efficiency.keep"),
                        label("settings.rules.efficiency.on"),
                        label("settings.rules.efficiency.off"),
                    ],
                    Some(current),
                    false,
                    move |this, index, window, cx| {
                        let efficiency = match index {
                            1 => Some(true),
                            2 => Some(false),
                            _ => None,
                        };
                        this.update_rule(&id, move |rule| rule.efficiency = efficiency, window, cx);
                    },
                    cx,
                )
            };
            let toggle = {
                let id = id.clone();
                self.toggle(
                    format!("rule-toggle-{id}"),
                    tr!("settings.rules.toggle", name = name),
                    enabled,
                    false,
                    move |this, on, window, cx| {
                        this.update_rule(&id, move |rule| rule.enabled = on, window, cx)
                    },
                    window,
                    cx,
                )
            };
            let delete = {
                let id = id.clone();
                self.btn_small(
                    format!("rule-delete-{id}"),
                    "",
                    Some("DismissIcon"),
                    Tone::Ghost,
                )
                .accessibility_label(tr!("settings.rules.deleteLabel", name = name))
                .tooltip(|window, cx| widgets::tooltip(label("settings.rules.delete"), window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let id = id.clone();
                    let edit =
                        settings_edit::rules(move |rules| rules.retain(|rule| rule.id != id));
                    this.edit_settings(edit, window, cx);
                }))
                .into_any_element()
            };
            let focused = self
                .nav
                .focus_rule
                .as_ref()
                .is_some_and(|(rule, _)| *rule == id);
            let card = self.setting(
                &format!("rule-{id}"),
                self.process_icon(process, 20., cx),
                div()
                    .font_weight(theme::LABEL_WEIGHT)
                    .child(name.to_owned()),
                Some(summary.clone().into_any_element()),
                None,
                vec![priority, efficiency, toggle, delete],
            );
            let element = if focused {
                div()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.accent)
                    .child(card)
                    .into_any_element()
            } else {
                card
            };
            cards.push(SectionCard::new(element, [name.to_owned(), summary]));
        }
    }
}
