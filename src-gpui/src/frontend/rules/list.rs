//! The rules window's list: each rule with what it sets, and the one just
//! deleted to bring back.
use super::*;
use crate::frontend::cores as core_text;
use argus_core::actions::{IoPriority, MemoryPriority, Priority};
use argus_view_logic::search_fold;
use gpui_kit::base::Button;
use widgets::Tone;

const WIDTH: f32 = 272.;
/// More rules than this get a box to narrow the list with.
const FILTERED: usize = 8;

/// The names of the levels, highest first.
pub(super) const PRIORITIES: [(Priority, &str); 6] = [
    (Priority::Realtime, "processes.priority.realtime"),
    (Priority::High, "processes.priority.high"),
    (Priority::AboveNormal, "processes.priority.aboveNormal"),
    (Priority::Normal, "processes.priority.normal"),
    (Priority::BelowNormal, "processes.priority.belowNormal"),
    (Priority::Idle, "processes.priority.idle"),
];
/// Those a rule can give: Windows keeps the higher ones to itself.
pub(super) const IO_PRIORITIES: [(IoPriority, &str); 3] = [
    (IoPriority::Normal, "processes.ioPriority.normal"),
    (IoPriority::Low, "processes.ioPriority.low"),
    (IoPriority::VeryLow, "processes.ioPriority.veryLow"),
];
pub(super) const MEMORY_PRIORITIES: [(MemoryPriority, &str); 5] = [
    (MemoryPriority::Normal, "processes.memoryPriority.normal"),
    (
        MemoryPriority::BelowNormal,
        "processes.memoryPriority.belowNormal",
    ),
    (MemoryPriority::Medium, "processes.memoryPriority.medium"),
    (MemoryPriority::Low, "processes.memoryPriority.low"),
    (MemoryPriority::VeryLow, "processes.memoryPriority.veryLow"),
];

/// The name of `level` among `levels`.
pub(super) fn level<T: PartialEq>(levels: &[(T, &str)], level: &T) -> String {
    let found = levels.iter().find(|(known, _)| known == level);
    found.map_or_else(|| label("format.missing"), |(_, key)| label(key))
}

impl Desktop {
    /// What a rule sets, in a few words.
    fn rule_brief(&self, rule: &ProcessRule) -> String {
        let mut parts = Vec::new();
        if let Some(priority) = &rule.priority {
            let level = level(&PRIORITIES, priority);
            parts.push(tr!("settings.rules.brief.priority", level = level));
        }
        if let Some(on) = rule.efficiency {
            parts.push(label(if on {
                "common.efficiencyMode"
            } else {
                "settings.rules.efficiency.off"
            }));
        }
        if let Some(cores) = &rule.cores {
            let text = self.rule_cores_text(cores);
            parts.push(if cores.affinity {
                tr!("processes.cores.currentAffinity", cores = text)
            } else {
                text
            });
        }
        for (set, key) in [
            (rule.schedule.seconds > 0, "settings.rules.cores.launch"),
            (
                rule.schedule.game == argus_core::rules::GameMode::Trigger,
                "settings.rules.cores.trigger",
            ),
            (
                rule.schedule.game == argus_core::rules::GameMode::Normal,
                "settings.rules.cores.game",
            ),
        ] {
            if set {
                parts.push(label(key))
            }
        }
        if let Some(priority) = &rule.io_priority {
            let level = level(&IO_PRIORITIES, priority);
            parts.push(tr!("settings.rules.brief.io", level = level));
        }
        if let Some(priority) = &rule.memory_priority {
            let level = level(&MEMORY_PRIORITIES, priority);
            parts.push(tr!("settings.rules.brief.memory", level = level));
        }
        if parts.is_empty() {
            return label("settings.rules.brief.none");
        }
        parts.join(" · ")
    }

    /// The cores of a rule by the name of their part, or by number.
    fn rule_cores_text(&self, cores: &RuleCores) -> String {
        let known = self
            .processor_layout()
            .zip(self.snapshot.as_deref())
            .and_then(|(layout, snapshot)| {
                let limits = logic::limits(cores, &snapshot.hardware.cpu).ok()?;
                Some(core_text::named(&layout, &layout.effective(&limits)))
            });
        known.unwrap_or_else(|| label("processes.menu.cores"))
    }

    /// The rules, narrowed to those the text in the box names.
    fn listed_rules(&self, cx: &App) -> Vec<&ProcessRule> {
        let rules = &self.held.settings.rules;
        let typed = match &self.rules.open {
            Some(open)
                if rules
                    .iter()
                    .filter(|r| r.schedule.power == self.rules.power)
                    .count()
                    > FILTERED =>
            {
                open.filter.read(cx).value().to_string()
            }
            _ => String::new(),
        };
        let query = search_fold::fold(typed.trim());
        rules
            .iter()
            .filter(|rule| {
                rule.schedule.power == self.rules.power && search_fold::contains(&rule.name, &query)
            })
            .collect()
    }

    pub(super) fn rule_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let adding = self.adding_rule();
        let add = self
            .btn(
                "rules-add",
                label("processes.menu.addRule"),
                Some("PlusIcon"),
                Tone::Plain,
            )
            .w_full()
            .when(adding, |button| {
                button
                    .border_color(p.accent)
                    .bg(p.accent.opacity(theme::SELECTED_TINT))
            })
            .on_click(cx.listener(|this, _, window, cx| this.add_program(window, cx)))
            .children(self.rules_anchor("add"));
        let open = self.rules.open.as_ref();
        let filter = open
            .filter(|_| {
                self.held
                    .settings
                    .rules
                    .iter()
                    .filter(|r| r.schedule.power == self.rules.power)
                    .count()
                    > FILTERED
            })
            .map(|open| {
                self.text_field(
                    &open.filter,
                    widgets::input(&open.filter),
                    label("settings.rules.filter").into(),
                    true,
                    window,
                    cx,
                )
            });
        let listed = self.listed_rules(cx);
        let nothing = listed.is_empty().then(|| {
            div()
                .px(px(12.))
                .py(px(16.))
                .text_color(p.muted)
                .child(label(
                    if !self
                        .held
                        .settings
                        .rules
                        .iter()
                        .any(|r| r.schedule.power == self.rules.power)
                    {
                        "settings.rules.none"
                    } else {
                        "settings.rules.noMatch"
                    },
                ))
        });
        let shown = (!adding)
            .then(|| self.shown_rule().map(|rule| rule.id.clone()))
            .flatten();
        let rows: Vec<AnyElement> = listed
            .into_iter()
            .map(|rule| self.rule_row(rule, shown.as_ref() == Some(&rule.id), cx))
            .collect();
        let scroll = self.rules.list_scroll.clone();
        div()
            .w(px(WIDTH))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pl(px(12.))
            .pb(px(12.))
            .child(div().pr(px(scrollbar::SIZE)).child(add))
            .children(filter.map(|filter| div().pr(px(scrollbar::SIZE)).child(filter)))
            .child(
                div()
                    .id("rules-list")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_key_down(cx.listener(Self::rule_list_key))
                    .child(
                        div()
                            .id("rules-list-rows")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .pr(px(scrollbar::SIZE))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(rows)
                            .children(nothing),
                    )
                    .child(scrollbar::scrollbar("rules-list-bar", &scroll, p.dark)),
            )
            .children(self.rule_notice(cx))
            .into_any_element()
    }

    /// A rule: its program, what it sets, and whether it is off or was
    /// refused somewhere.
    fn rule_row(&self, rule: &ProcessRule, shown: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let processes = self.snapshot.as_deref().map(|s| s.processes.as_slice());
        let (_, process) = logic::running(processes.unwrap_or_default(), &rule.name);
        let stats = self.held.rule_stats.get();
        let stats = stats.and_then(|stats| stats.get(&rule.id));
        let refused =
            rule.enabled && stats.is_some_and(|s| s.live.iter().any(|c| c.state.warning()));
        let brief = if rule.enabled && stats.is_some_and(|s| !s.live.is_empty()) {
            format!(
                "{} · {}",
                verification::summary(rule, stats),
                self.rule_brief(rule)
            )
        } else if rule.enabled {
            self.rule_brief(rule)
        } else {
            format!(
                "{} · {}",
                label("settings.rules.brief.off"),
                self.rule_brief(rule)
            )
        };
        let id = rule.id.clone();
        Button::new(SharedString::from(format!("rules-row-{id}")))
            .relative()
            .track_focus(&self.focus_for(&format!("rules-row-{id}"), cx))
            .w_full()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_start()
            .gap(px(10.))
            .px(px(12.))
            .py(px(7.))
            .rounded(px(5.))
            .text_size(theme::font(13.))
            .line_height(theme::line_height())
            .text_color(p.ink)
            .when(shown, |row| row.bg(p.accent.opacity(theme::SELECTED_TINT)))
            .when(!shown, |row| row.hover(move |s| s.bg(p.hover)))
            .active(move |s| s.bg(p.press))
            .accessibility_label(format!("{}, {brief}", rule.name))
            .aria_selected(shown)
            .when(shown, |row| row.child(widgets::selection_mark(p.accent)))
            .child(
                div()
                    .flex_shrink_0()
                    .when(!rule.enabled, |icon| icon.opacity(0.45))
                    .child(self.process_icon(process, 20., cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .when(!rule.enabled, |name| name.text_color(p.muted))
                            .child(
                                rule.name
                                    .trim_end_matches('\\')
                                    .rsplit('\\')
                                    .next()
                                    .unwrap_or(&rule.name)
                                    .to_owned(),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(brief),
                    ),
            )
            .when(refused, |row| {
                row.child(icon("WarningIcon", p.io).size(px(14.)).flex_shrink_0())
            })
            .children(self.rules_anchor(format!("row-{id}")))
            .on_click(cx.listener(move |this, _, window, cx| {
                // The arrow keys go on from here.
                let focus = this.focus_for(&format!("rules-row-{id}"), cx);
                focus.focus(window, cx);
                this.show_rule(id.clone(), cx);
            }))
            .into_any_element()
    }

    /// Up and Down choose the rule before or after, Delete removes the one
    /// shown.
    fn rule_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let listed: Vec<String> = self
            .listed_rules(cx)
            .iter()
            .map(|rule| rule.id.clone())
            .collect();
        let shown = (!self.rules.adding)
            .then(|| self.shown_rule().map(|rule| rule.id.clone()))
            .flatten();
        let at = shown.and_then(|id| listed.iter().position(|listed| *listed == id));
        let to = match event.keystroke.key.as_str() {
            "up" => at.map_or(0, |at| at.saturating_sub(1)),
            "down" => at.map_or(0, |at| at + 1),
            "home" => 0,
            "end" => listed.len().saturating_sub(1),
            "delete" => {
                if let Some(at) = at {
                    let next = listed
                        .get(at + 1)
                        .or_else(|| listed.get(at.checked_sub(1)?));
                    if let Some(next) = next {
                        self.focus_for(&format!("rules-row-{next}"), cx)
                            .focus(window, cx);
                    }
                    self.remove_rule(&listed[at], cx);
                }
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        if let Some(id) = listed.get(to) {
            self.focus_for(&format!("rules-row-{id}"), cx)
                .focus(window, cx);
            self.rules.list_scroll.scroll_to_item(to);
            self.show_rule(id.clone(), cx);
        }
        cx.stop_propagation();
    }

    /// Under the list: the rule just deleted, or why nothing was saved.
    fn rule_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.nav.palette;
        let line = |text: String| {
            div()
                .mr(px(scrollbar::SIZE))
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(6.))
                .border_1()
                .border_color(p.stroke)
                .bg(p.layer_strong)
                .text_size(theme::font(12.))
                .child(div().flex_1().min_w_0().child(text))
        };
        if let Some(error) = &self.rules.error {
            return Some(line(error.clone()).text_color(p.danger).into_any_element());
        }
        let removed = self.rules.removed.as_ref()?;
        let undo = self
            .btn_small(
                "rules-undo",
                label("processes.leak.undo"),
                None,
                Tone::Plain,
            )
            .children(self.rules_anchor("undo"))
            .on_click(cx.listener(|this, _, _, cx| this.restore_rule(cx)));
        Some(
            line(tr!(
                "settings.rules.removed",
                name = removed.rule.name.as_str()
            ))
            .child(undo)
            .into_any_element(),
        )
    }
}
