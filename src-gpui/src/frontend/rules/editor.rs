//! The rules window's editor: what the rule shown gives its program, a card
//! for each thing with its choices side by side.
use super::list::{IO_PRIORITIES, MEMORY_PRIORITIES, PRIORITIES};
use super::*;
use crate::frontend::dialogs::{SHARED_HOSTS, chip_name};
use argus_core::actions::Priority;
use argus_view_logic::cores::Means;
use widgets::{ButtonExt, Tone};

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
    glyph: Option<&'static str>,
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
            glyph: None,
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
        for slot in [CoreSlot::Base, CoreSlot::Launch] {
            if let Some(open) = &mut self.rules[slot].cores {
                open.width = width - INSET;
            }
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
                                    .child(verification::summary(rule, stats)),
                            ),
                    )
                    .child(toggle)
                    .child(delete),
            )
            .children(self.verification_details(rule, stats, cx))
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
                    .when(key == "game", |row| {
                        row.child(
                            self.btn("rules-game-info", "", Some("InfoIcon"), Tone::Ghost)
                                .accessibility_label(label("settings.rules.cores.hybrid"))
                                .tooltip(|window, cx| {
                                    widgets::wrapping_tooltip(
                                        label("settings.rules.cores.hybrid").into(),
                                        px(350.),
                                        window,
                                        cx,
                                    )
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rules.game_help = !this.rules.game_help;
                                    this.notify_rules(cx);
                                })),
                        )
                    })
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
            glyph,
            on,
            keeps,
            then,
        } = choice;
        let help = match (card, key.as_str()) {
            ("game", "normal") => Some("settings.rules.cores.normalHint"),
            ("game", "trigger") => Some("settings.rules.cores.gameHint"),
            ("game", "exempt") => Some("settings.rules.cores.excludeHint"),
            _ => None,
        };
        self.btn(format!("rules-{card}-{key}"), name, glyph, Tone::Plain)
            .when_some(help, |button, key| {
                button.tooltip(move |window, cx| {
                    widgets::wrapping_tooltip(label(key).into(), px(350.), window, cx)
                })
            })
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

    fn edit_grace(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((editing, input)) = &self.rules.duration
            && editing == id
        {
            input.read(cx).focus_handle(cx).focus(window, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.notify_rules(cx),
            InputEvent::PressEnter { .. } => this.save_grace(cx),
            _ => {}
        })
        .detach();
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.rules.duration = Some((id.to_owned(), input));
        self.notify_rules(cx);
    }

    fn save_grace(&mut self, cx: &mut Context<Self>) {
        let Some((id, input)) = &self.rules.duration else {
            return;
        };
        let Some(seconds) = logic::launch_seconds(&input.read(cx).value()) else {
            return;
        };
        let id = id.clone();
        if self.shown_rule().is_none_or(|r| r.id != id) {
            return;
        }
        self.rules.duration = None;
        self.change_rule(&id, move |r| r.schedule.seconds = seconds, cx);
        self.notify_rules(cx);
    }

    fn grace_card(
        &self,
        rule: &ProcessRule,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const PRESETS: [u32; 5] = [0, 5, 10, 20, 30];
        let current = rule.schedule.seconds;
        let input = self
            .rules
            .duration
            .as_ref()
            .filter(|(id, _)| *id == rule.id)
            .map(|(_, input)| input);
        let mut choices = Vec::new();
        for seconds in PRESETS {
            let id = rule.id.clone();
            let name = if seconds == 0 {
                label("common.off")
            } else {
                tr!("components.thresholds.seconds", seconds = seconds)
            };
            choices.push(Choice::new(
                seconds.to_string(),
                name,
                input.is_none() && current == seconds,
                move |this, _, cx| {
                    this.rules.duration = None;
                    this.change_rule(&id, move |r| r.schedule.seconds = seconds, cx);
                    this.notify_rules(cx);
                },
            ));
        }
        let id = rule.id.clone();
        let custom = !PRESETS.contains(&current);
        let mut name = label("settings.rules.cores.custom");
        if custom {
            name.push_str(&format!(
                " ({})",
                tr!("components.thresholds.seconds", seconds = current)
            ));
        }
        let mut choice = Choice::new(
            "custom",
            name,
            custom || input.is_some(),
            move |this, window, cx| this.edit_grace(&id, window, cx),
        );
        choice.glyph = Some("TimerIcon");
        choices.push(choice);
        let more = input.map(|input| {
            let valid = logic::launch_seconds(&input.read(cx).value()).is_some();
            let prompt = label("settings.rules.cores.secondsPrompt");
            let placeholder = if current == 0 {
                "45".to_owned()
            } else {
                current.to_string()
            };
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(prompt.clone())
                .child(
                    self.labelled_text_field(
                        input,
                        widgets::input(input),
                        placeholder.into(),
                        prompt.into(),
                        true,
                        window,
                        cx,
                    )
                    .w(px(116.))
                    .children(self.rules_anchor("seconds-input")),
                )
                .child(
                    self.btn(
                        "rules-seconds-save",
                        label("common.marks.save"),
                        None,
                        Tone::Accent,
                    )
                    .inert_dimmed(!valid)
                    .children(self.rules_anchor("seconds-save"))
                    .on_click(cx.listener(|this, _, _, cx| this.save_grace(cx))),
                )
                .child(
                    self.btn(
                        "rules-seconds-cancel",
                        label("common.cancel"),
                        None,
                        Tone::Plain,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.rules.duration = None;
                        this.notify_rules(cx);
                    })),
                )
                .into_any_element()
        });
        self.rule_card(
            "seconds",
            "TimerIcon",
            label("settings.rules.cores.duration"),
            None,
            choices,
            more,
            cx,
        )
    }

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
            .child(self.grace_card(rule, window, cx))
            .children(
                (rule.schedule.seconds > 0)
                    .then(|| self.rule_cores_card(CoreSlot::Launch, window, cx)),
            )
            .child(self.rule_cores_card(CoreSlot::Base, window, cx))
            .child(game)
            .children(
                self.rules
                    .game_help
                    .then(|| self.rule_remark("InfoIcon", label("settings.rules.cores.hybrid"))),
            )
            .into_any_element()
    }

    fn rule_cores_card(
        &self,
        slot: CoreSlot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(open) = &self.rules[slot].cores else {
            return div().into_any_element();
        };
        let picker = &open.picker;
        // Every core stands for no limit: there is nothing to draw of it.
        let limited = !picker.is_all();
        let kept = self.rules[slot].chosen.is_some() && self.rules[slot].unfit.is_none();
        let map = self.rules[slot].map || (kept && limited);
        let named = open.presets().iter().any(|preset| picker.is_preset(preset));
        let mut choices = vec![Choice::keep(
            self.rules[slot].chosen.is_none() && !self.rules[slot].map,
            move |this, window, cx| {
                this.rules[slot].map = false;
                this.choose_cores(
                    CoreHost::Rules(slot),
                    |open| open.picker.reset(),
                    window,
                    cx,
                );
                this.choose_rule_cores(slot, None, cx);
                this.notify_rules(cx);
            },
        )];
        match slot {
            CoreSlot::Base => {}
            CoreSlot::Launch => {
                choices[0].name = label("processes.cores.all");
                choices[0].on |= kept && picker.is_all() && !self.rules[slot].map;
            }
        }
        choices.extend(
            open.presets()
                .iter()
                .enumerate()
                .filter(|(_, preset)| {
                    slot != CoreSlot::Launch || preset.threads.len() != picker.layout.len()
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
                            this.rules[slot].map = false;
                            let choose = |open: &mut CorePicker| {
                                if let Some(preset) = open.presets().get(index).cloned() {
                                    open.picker.apply_preset(&preset);
                                }
                            };
                            this.choose_cores(CoreHost::Rules(slot), choose, window, cx);
                            // The same cores again, after the map was open on them.
                            this.rule_cores_changed(slot, cx);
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
            move |this, _, cx| {
                this.rules[slot].map = true;
                this.notify_rules(cx);
            },
        ));
        let unfit = self.rules[slot].unfit.and_then(|unfit| {
            let text = match unfit {
                Unfit::Unknown => return None,
                Unfit::Missing => label("settings.rules.cores.missing"),
                Unfit::Elsewhere => label("settings.rules.cores.elsewhere"),
                Unfit::Groups => label("processes.cores.error.groups"),
            };
            Some(self.rule_remark("WarningIcon", text))
        });
        let map = map.then(|| self.rule_core_map(slot, open, window, cx));
        let more = (map.is_some() || unfit.is_some()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(unfit)
                .children(map)
                .into_any_element()
        });
        let (key, title) = match slot {
            CoreSlot::Base => ("cores", "processes.menu.cores"),
            CoreSlot::Launch => ("launch-cores", "settings.rules.cores.launchCores"),
        };
        div()
            .id(if slot == CoreSlot::Base {
                "rules-default-panel"
            } else {
                "rules-launch-panel"
            })
            .child(self.rule_card(key, "CpuIcon", label(title), None, choices, more, cx))
            .into_any_element()
    }

    /// The map with its numbers and tools, and the means.
    fn rule_core_map(
        &self,
        slot: CoreSlot,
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
                        CoreHost::Rules(slot),
                        |open| open.picker.set_means(to),
                        window,
                        cx,
                    );
                });
                self.rule_choice(
                    if slot == CoreSlot::Base {
                        "means"
                    } else {
                        "launch-means"
                    },
                    choice,
                    cx,
                )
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
