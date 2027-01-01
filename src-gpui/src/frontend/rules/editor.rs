//! The rules window's editor: what the rule shown gives its program, a card
//! for each thing with its choices side by side.
use super::list::{IO_PRIORITIES, MEMORY_PRIORITIES, PRIORITIES};
use super::*;
use crate::frontend::dialogs::{SHARED_HOSTS, chip_name};
use argus_core::actions::Priority;
use argus_core::rules::RuleStats;
use argus_view_logic::cores::Means;
use widgets::Tone;

/// The widest the cards get, and what is around them in the window.
const WIDEST: f32 = 920.;
const AROUND: f32 = 272. + 12. + 24.;
/// The cards' padding and borders, off the width the map of the cores has.
const INSET: f32 = 34.;

/// One of the choices of a card.
struct Choice {
    /// What tests know it by, after the card's name.
    key: String,
    name: String,
    /// A quiet figure after the name.
    count: Option<usize>,
    on: bool,
    /// Leaves the matter as the program has it.
    keeps: bool,
    then: widgets::Handler,
}

impl Choice {
    fn new(
        key: impl Into<String>,
        name: String,
        on: bool,
        then: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self {
            key: key.into(),
            name,
            count: None,
            on,
            keeps: false,
            then: Rc::new(then),
        }
    }

    fn keep(
        on: bool,
        then: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self {
            keeps: true,
            ..Self::new("keep", label("settings.rules.keep"), on, then)
        }
    }
}

/// The choices between `levels`, the lowest first, and to keep what the
/// program has.
fn level_choices<T: Copy + PartialEq + 'static>(
    levels: &'static [(T, &'static str)],
    now: Option<T>,
    id: &str,
    set: fn(&mut ProcessRule, Option<T>),
) -> Vec<Choice> {
    let choose = |to: Option<T>| {
        let id = id.to_owned();
        move |this: &mut Desktop, _: &mut Window, cx: &mut Context<Desktop>| {
            this.change_rule(&id, move |rule| set(rule, to), cx)
        }
    };
    let levels = levels.iter().rev().map(|(level, key)| {
        let name = key.rsplit('.').next().unwrap_or(key);
        Choice::new(name, label(key), now == Some(*level), choose(Some(*level)))
    });
    std::iter::once(Choice::keep(now.is_none(), choose(None)))
        .chain(levels)
        .collect()
}

impl Desktop {
    pub(super) fn rule_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(rule) = self.shown_rule().cloned() else {
            return div().into_any_element();
        };
        let width = (f32::from(window.viewport_size().width) - AROUND).min(WIDEST);
        if let Some(open) = &mut self.rules.cores {
            open.width = width - INSET;
        }
        let p = self.nav.palette;
        let caution = (rule.priority == Some(Priority::Realtime))
            .then(|| self.rule_remark("WarningIcon", label("actions.priority.confirmBody")));
        let toggles = [true, false].map(|on| {
            let id = rule.id.clone();
            let name = label(if on { "common.on" } else { "common.off" });
            let key = if on { "on" } else { "off" };
            Choice::new(
                key,
                name,
                rule.efficiency == Some(on),
                move |this, _, cx| {
                    this.change_rule(&id, move |rule| rule.efficiency = Some(on), cx)
                },
            )
        });
        let keep = {
            let id = rule.id.clone();
            Choice::keep(rule.efficiency.is_none(), move |this, _, cx| {
                this.change_rule(&id, |rule| rule.efficiency = None, cx)
            })
        };
        let cards = [
            self.rule_card(
                "priority",
                "GaugeIcon",
                label("settings.rules.cpu"),
                None,
                level_choices(&PRIORITIES, rule.priority, &rule.id, |rule, to| {
                    rule.priority = to
                }),
                caution,
                cx,
            ),
            self.rule_card(
                "efficiency",
                "LeafIcon",
                label("common.efficiencyMode"),
                Some(label("settings.rules.efficiency.desc")),
                std::iter::once(keep).chain(toggles).collect(),
                None,
                cx,
            ),
            self.schedule_cards(&rule, window, cx),
            self.rule_card(
                "io",
                "DiskIcon",
                label("processes.menu.ioPriority"),
                Some(label("settings.rules.io")),
                level_choices(&IO_PRIORITIES, rule.io_priority, &rule.id, |rule, to| {
                    rule.io_priority = to
                }),
                None,
                cx,
            ),
            self.rule_card(
                "memory",
                "MemoryIcon",
                label("processes.menu.memoryPriority"),
                Some(label("settings.rules.memory")),
                level_choices(
                    &MEMORY_PRIORITIES,
                    rule.memory_priority,
                    &rule.id,
                    |rule, to| rule.memory_priority = to,
                ),
                None,
                cx,
            ),
        ];
        let stretch = bounce::Stretch::inside();
        let scroll = self.rules.editor_scroll.clone();
        bounce::bouncing(
            "rules-editor-bounce",
            &scroll,
            div()
                .id("rules-editor")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .pl(px(12.))
                .pr(px(24.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(WIDEST))
                        .pb(px(20.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(self.rule_header(&rule, window, cx))
                        .children(cards)
                        .child(
                            div()
                                .px(px(2.))
                                .text_size(theme::font(12.))
                                .text_color(p.muted)
                                .child(label(if self.held.settings.uses_power_rules() {
                                    "settings.rules.powerNote"
                                } else {
                                    "settings.rules.note"
                                })),
                        ),
                )
                .child(
                    scrollbar::scrollbar("rules-editor-bar", &scroll, p.dark)
                        .stretch(stretch.clone()),
                ),
            &stretch,
        )
        .into_any_element()
    }

    /// The program, what its rule has done, and its switch.
    fn rule_header(
        &self,
        rule: &ProcessRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.nav.palette;
        let processes = self.snapshot.as_deref().map(|s| s.processes.as_slice());
        let (_, process) = logic::running(processes.unwrap_or_default(), &rule.name);
        let stats = self.held.rule_stats.get();
        let stats = stats.and_then(|stats| stats.get(&rule.id));
        let id = rule.id.clone();
        let toggle = self.toggle(
            format!("rules-toggle-{id}"),
            tr!("settings.rules.toggle", name = rule.name.as_str()),
            rule.enabled,
            false,
            move |this, on, _, cx| this.change_rule(&id, move |rule| rule.enabled = on, cx),
            window,
            cx,
        );
        let id = rule.id.clone();
        let delete = self
            .btn("rules-delete", "", Some("TrashIcon"), Tone::Ghost)
            .accessibility_label(tr!("settings.rules.deleteLabel", name = rule.name.as_str()))
            .tooltip(|window, cx| widgets::tooltip(label("settings.rules.delete"), window, cx))
            .children(self.rules_anchor("delete"))
            .on_click(cx.listener(move |this, _, _, cx| this.remove_rule(&id, cx)));
        let path = rule
            .name
            .contains('\\')
            .then(|| self.rule_remark("FolderIcon", rule.name.clone()));
        let shared = SHARED_HOSTS
            .contains(&rule.name.to_ascii_lowercase().as_str())
            .then(|| {
                let text = tr!("settings.rules.shared", name = rule.name.as_str());
                self.rule_remark("InfoIcon", text)
            });
        div()
            .pb(px(4.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(self.process_icon(process, 32., cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(theme::font(20.))
                                    .line_height(rems(1.75))
                                    .font_weight(theme::LABEL_WEIGHT)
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
                                    .text_color(p.muted)
                                    .child(rule_done(rule, stats.copied().unwrap_or_default())),
                            ),
                    )
                    .child(toggle)
                    .child(delete),
            )
            .children(path)
            .children(shared)
    }

    /// A line of a card that tells of a consequence.
    fn rule_remark(&self, glyph: &str, text: String) -> AnyElement {
        let p = self.nav.palette;
        let color = if glyph == "WarningIcon" {
            p.io
        } else {
            p.accent
        };
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .text_size(theme::font(12.))
            .child(icon(glyph, color).size(px(14.)).mt(px(2.)).flex_shrink_0())
            .child(div().flex_1().min_w_0().child(text))
            .into_any_element()
    }

    /// A card: what it is about, its choices, and what goes with the one
    /// made.
    #[allow(clippy::too_many_arguments)]
    fn rule_card(
        &self,
        key: &str,
        glyph: &str,
        title: String,
        desc: Option<String>,
        choices: Vec<Choice>,
        more: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let choices: Vec<_> = choices
            .into_iter()
            .map(|choice| self.rule_choice(key, choice, cx))
            .collect();
        div()
            .px(px(16.))
            .py(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(p.stroke)
            .bg(p.layer)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon(glyph, p.muted).size(px(16.)).flex_shrink_0())
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(theme::LABEL_WEIGHT)
                            .child(title.clone()),
                    )
                    .children(desc.map(|desc| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(theme::font(12.))
                            .text_color(p.muted)
                            .child(desc)
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("rules-{key}")))
                    .role(Role::RadioGroup)
                    .aria_label(title)
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(choices),
            )
            .children(more)
            .into_any_element()
    }

    fn rule_choice(&self, card: &str, choice: Choice, cx: &mut Context<Self>) -> AnyElement {
        let p = self.nav.palette;
        let Choice {
            key,
            name,
            count,
            on,
            keeps,
            then,
        } = choice;
        self.btn(format!("rules-{card}-{key}"), name, None, Tone::Plain)
            // Keeping things as they are sets nothing: it stands back from
            // the choices that do.
            .when(on && keeps, |choice| {
                choice.border_color(p.stroke_strong).bg(p.hover_strong)
            })
            .when(on && !keeps, |choice| {
                choice.border_color(p.accent).bg(p.accent.opacity(0.14))
            })
            .role(Role::RadioButton)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .children(count.map(|count| {
                div()
                    .text_color(p.muted)
                    .font_features(theme::tabular())
                    .child(count.to_string())
            }))
            .children(self.rules_anchor(format!("{card}-{key}")))
            .on_click(cx.listener(move |this, _, window, cx| then(this, window, cx)))
            .into_any_element()
    }

    /// The cores: by the parts of the processor, or one by one on its map,
    /// and what keeps the program to them.
    fn schedule_cards(
        &self,
        rule: &ProcessRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use argus_core::rules::GameMode;
        let scope = rule.name.ends_with('\\').then(|| {
            let choices = [true, false].map(|on| {
                let id = rule.id.clone();
                Choice::new(
                    on.to_string(),
                    label(if on { "common.on" } else { "common.off" }),
                    rule.schedule.recursive == on,
                    move |this, _, cx| {
                        this.change_rule(&id, move |r| r.schedule.recursive = on, cx)
                    },
                )
            });
            self.rule_card(
                "recursive",
                "FolderIcon",
                label("settings.rules.programs.recursive"),
                None,
                choices.into(),
                None,
                cx,
            )
        });
        let slots = [
            (CoreSlot::Base, "base", "settings.rules.cores.base"),
            (CoreSlot::Launch, "launch", "settings.rules.cores.launch"),
        ]
        .map(|(slot, key, title)| {
            Choice::new(
                key,
                label(title),
                self.rules.slot == slot,
                move |this, _, cx| {
                    if this.rules.slot == slot {
                        return;
                    }
                    this.save_rule_cores(cx);
                    this.rules.slot = slot;
                    this.rules.map = false;
                    this.rules.chosen_from = None;
                    this.notify_rules(cx)
                },
            )
        });
        let slots = self.rule_card(
            "slot",
            "PowerIcon",
            label("settings.rules.cores.profile"),
            None,
            slots.into(),
            None,
            cx,
        );
        let duration = {
            let choices = [0, 5, 10, 20, 30, 60, 120].map(|seconds| {
                let id = rule.id.clone();
                let name = if seconds == 0 {
                    label("common.off")
                } else {
                    tr!("components.thresholds.seconds", seconds = seconds)
                };
                Choice::new(
                    seconds.to_string(),
                    name,
                    rule.schedule.seconds == seconds,
                    move |this, _, cx| {
                        this.change_rule(&id, move |r| r.schedule.seconds = seconds, cx)
                    },
                )
            });
            self.rule_card(
                "seconds",
                "TimerIcon",
                label("settings.rules.cores.duration"),
                None,
                choices.into(),
                None,
                cx,
            )
        };
        let games = [
            (GameMode::Normal, "normal", "processes.priority.normal"),
            (GameMode::Trigger, "trigger", "settings.rules.cores.trigger"),
            (GameMode::Exempt, "exempt", "settings.rules.cores.exempt"),
        ]
        .map(|(mode, key, title)| {
            let id = rule.id.clone();
            Choice::new(
                key,
                label(title),
                rule.schedule.game == mode,
                move |this, _, cx| this.change_rule(&id, move |r| r.schedule.game = mode, cx),
            )
        });
        let game = self.rule_card(
            "game",
            "CpuIcon",
            label("settings.rules.cores.game"),
            None,
            games.into(),
            None,
            cx,
        );
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(scope)
            .child(duration)
            .child(slots)
            .child(self.rule_cores_card(window, cx))
            .child(game)
            .children(
                (rule.schedule.game == GameMode::Trigger)
                    .then(|| self.rule_remark("InfoIcon", label("settings.rules.cores.gameHint"))),
            )
            .into_any_element()
    }

    fn rule_cores_card(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(open) = &self.rules.cores else {
            return div().into_any_element();
        };
        let picker = &open.picker;
        // Every core stands for no limit: there is nothing to draw of it.
        let limited = !picker.is_all();
        let kept = self.rules.chosen.is_some() && self.rules.unfit.is_none();
        let map = self.rules.map || (kept && limited);
        let named = open.presets().iter().any(|preset| picker.is_preset(preset));
        let mut choices = vec![Choice::keep(
            self.rules.chosen.is_none() && !self.rules.map,
            |this, window, cx| {
                this.rules.map = false;
                this.choose_cores(CoreHost::Rules, |open| open.picker.reset(), window, cx);
                this.choose_rule_cores(None, cx);
                this.notify_rules(cx);
            },
        )];
        match self.rules.slot {
            CoreSlot::Base => {}
            CoreSlot::Launch => {
                choices[0].name = label("processes.cores.all");
                choices[0].on |= kept && picker.is_all() && !self.rules.map;
            }
        }
        choices.extend(
            open.presets()
                .iter()
                .enumerate()
                .filter(|(_, preset)| {
                    self.rules.slot != CoreSlot::Launch
                        || preset.threads.len() != picker.layout.len()
                })
                .map(|(index, preset)| {
                    let on = kept && picker.is_preset(preset);
                    let mut choice = Choice::new(
                        index.to_string(),
                        chip_name(preset),
                        on,
                        move |this: &mut Desktop,
                              window: &mut Window,
                              cx: &mut Context<Desktop>| {
                            this.rules.map = false;
                            let choose = |open: &mut CorePicker| {
                                if let Some(preset) = open.presets().get(index).cloned() {
                                    open.picker.apply_preset(&preset);
                                }
                            };
                            this.choose_cores(CoreHost::Rules, choose, window, cx);
                            // The same cores again, after the map was open on them.
                            this.rule_cores_changed(cx);
                            this.notify_rules(cx);
                        },
                    );
                    choice.count = Some(preset.threads.len());
                    choice
                }),
        );
        choices.push(Choice::new(
            "custom",
            label("settings.rules.cores.custom"),
            map && !(kept && named),
            |this, _, cx| {
                this.rules.map = true;
                this.notify_rules(cx);
            },
        ));
        let unfit = self.rules.unfit.and_then(|unfit| {
            let text = match unfit {
                Unfit::Unknown => return None,
                Unfit::Missing => label("settings.rules.cores.missing"),
                Unfit::Elsewhere => label("settings.rules.cores.elsewhere"),
                Unfit::Groups => label("processes.cores.error.groups"),
            };
            Some(self.rule_remark("WarningIcon", text))
        });
        let map = map.then(|| self.rule_core_map(open, window, cx));
        let more = (map.is_some() || unfit.is_some()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(unfit)
                .children(map)
                .into_any_element()
        });
        self.rule_card(
            "cores",
            "CpuIcon",
            label("processes.menu.cores"),
            None,
            choices,
            more,
            cx,
        )
    }

    /// The map with its numbers and tools, and the means.
    fn rule_core_map(
        &self,
        open: &CorePicker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let means = open.picker.means();
        let means_choices: Vec<_> = [(Means::Sets, "sets"), (Means::Affinity, "affinity")]
            .into_iter()
            .map(|(to, key)| {
                let name = label(&format!("processes.cores.{key}.name"));
                let choice = Choice::new(key, name, means == to, move |this, window, cx| {
                    this.choose_cores(
                        CoreHost::Rules,
                        |open| open.picker.set_means(to),
                        window,
                        cx,
                    );
                });
                self.rule_choice("means", choice, cx)
            })
            .collect();
        let refused = open.refusal().or_else(|| {
            let nothing = open.picker.numbers().is_empty();
            nothing.then(|| label("processes.cores.error.none"))
        });
        let note = match &refused {
            Some(refused) => refused.clone(),
            None if means == Means::Affinity => label("processes.cores.affinity.desc"),
            None => label("processes.cores.sets.desc"),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.core_map(open, window, cx))
            .child(self.core_summary(open, window, cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("rules-means")
                            .role(Role::RadioGroup)
                            .aria_label(label("processes.menu.cores"))
                            .flex()
                            .gap(px(6.))
                            .children(means_choices),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .children(self.core_tools(open, window, cx)),
                    ),
            )
            .child(
                div()
                    .text_size(theme::font(12.))
                    .text_color(if refused.is_some() { p.danger } else { p.muted })
                    .child(note),
            )
            .into_any_element()
    }
}

/// What the rule has done so far, in a line.
fn rule_done(rule: &ProcessRule, stats: RuleStats) -> String {
    if !rule.acts() {
        return label("settings.rules.summary.noAction");
    }
    if !rule.enabled {
        return label("settings.rules.summary.disabled");
    }
    let RuleStats {
        applied,
        limited,
        denied,
        failed,
    } = stats;
    let parts: Vec<String> = [
        (applied, "settings.rules.summary.applied"),
        (limited, "settings.rules.summary.limited"),
        (denied, "settings.rules.summary.denied"),
        (failed, "settings.rules.summary.failed"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, key)| argus_core::i18n::format(key, &[("count", &count.to_string())]))
    .collect();
    if parts.is_empty() {
        return label("settings.rules.summary.notSeen");
    }
    tr!(
        "settings.rules.summary.sentence",
        parts = parts.join(&label("settings.rules.summary.separator"))
    )
}
