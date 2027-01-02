//! Display what Windows reported, without making any process changes here.
use super::list::{IO_PRIORITIES, MEMORY_PRIORITIES, PRIORITIES, level};
use super::*;
use argus_core::rules::{RuleCheck, RulePhase, RuleState, RuleStats};
use widgets::Tone;

fn status(c: &RuleCheck) -> String {
    let phase = match c.phase {
        RulePhase::Gaming | RulePhase::Trigger => Some(label("settings.rules.cores.game")),
        RulePhase::Launch => Some(label("settings.rules.cores.duration")),
        RulePhase::Normal => None,
    };
    let state = label(match c.state {
        RuleState::Inactive => return phase.unwrap_or_else(|| label("settings.rules.keep")),
        RuleState::Verified => "settings.rules.check.verified",
        RuleState::Unknown => "settings.rules.check.unknown",
        RuleState::Mismatch => "settings.rules.check.mismatch",
        RuleState::Partial => "settings.rules.check.partial",
        RuleState::Denied => "settings.rules.check.denied",
        RuleState::Overridden => "settings.rules.check.changed",
    });
    if let Some(phase) = phase {
        format!("{phase} · {state}")
    } else {
        state
    }
}

pub(super) fn summary(rule: &ProcessRule, stats: Option<&RuleStats>) -> String {
    if !rule.enabled {
        return label("settings.rules.summary.disabled");
    }
    if !rule.acts() {
        return label("settings.rules.summary.noAction");
    }
    let live = stats.map_or(&[][..], |s| s.live.as_slice());
    live.iter()
        .find(|c| c.state.warning())
        .or_else(|| live.first())
        .map_or_else(|| label("settings.rules.check.idle"), status)
}

fn comparisons(c: &RuleCheck, layout: Option<&Layout>) -> Vec<String> {
    let e = &c.expected;
    let a = &c.actual.values;
    let mut lines = Vec::new();
    let missing = || label("format.missing");
    let mut field = |name: &str, want: String, got: Option<String>| {
        let different = got.as_ref() != Some(&want);
        let line = format!(
            "{}   {} → {}",
            label(name),
            want,
            got.unwrap_or_else(missing)
        );
        if different {
            lines.insert(0, line)
        } else {
            lines.push(line)
        }
    };
    if let Some(v) = &e.priority {
        field(
            "settings.rules.cpu",
            level(&PRIORITIES, v),
            a.priority.as_ref().map(|x| level(&PRIORITIES, x)),
        );
    }
    if let Some(v) = e.efficiency {
        let toggle = |on| label(if on { "common.on" } else { "common.off" });
        field("common.efficiencyMode", toggle(v), a.efficiency.map(toggle));
    }
    if let Some(v) = &e.io_priority {
        field(
            "processes.menu.ioPriority",
            level(&IO_PRIORITIES, v),
            a.io_priority.as_ref().map(|x| level(&IO_PRIORITIES, x)),
        );
    }
    if let Some(v) = &e.memory_priority {
        field(
            "processes.menu.memoryPriority",
            level(&MEMORY_PRIORITIES, v),
            a.memory_priority
                .as_ref()
                .map(|x| level(&MEMORY_PRIORITIES, x)),
        );
    }
    if let Some(change) = &e.cores {
        use argus_view_logic::cores::ranges;
        let actual = c.actual.limits.as_ref();
        let describe = |mask: &argus_core::actions::Processors| {
            if mask.is_empty() {
                label("processes.cores.all")
            } else {
                layout.map_or_else(missing, |l| ranges(&l.numbers(mask)))
            }
        };
        let mut unchanged = None;
        for (key, want, got) in [
            (
                "processes.cores.affinity.name",
                change.affinity.as_ref(),
                actual.map(|l| &l.affinity),
            ),
            (
                "processes.cores.sets.name",
                change.sets.as_ref(),
                actual.map(|l| &l.sets),
            ),
        ] {
            if let Some(mask) = want {
                field(key, describe(mask), got.map(describe));
            } else {
                unchanged = Some(format!(
                    "{}   {}",
                    label(key),
                    got.map_or_else(missing, describe)
                ));
            }
        }
        lines.extend(unchanged);
        if let (Some(layout), Some(limits)) = (layout, actual) {
            let numbers = layout.effective(limits);
            let effective = if numbers.is_empty() {
                label("processes.cores.all")
            } else {
                ranges(&numbers)
            };
            let line = format!(
                "{}   {}",
                label("settings.rules.check.effective"),
                effective
            );
            if change.fulfilled_by(limits) && !e.kept(Some(limits)) {
                lines.insert(0, line);
            } else {
                lines.push(line);
            }
        }
    }
    lines
}

impl Desktop {
    pub(super) fn verification_details(
        &self,
        rule: &ProcessRule,
        stats: Option<&RuleStats>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let live = &stats?.live;
        if !rule.enabled || !live.iter().any(|c| !c.expected.is_empty()) {
            return None;
        }
        let expanded = self.rules.detail.as_ref() == Some(&rule.id);
        let id = rule.id.clone();
        let mut details = div().flex().flex_col().gap(px(5.)).child(
            div().flex().child(
                self.btn(
                    "rules-check",
                    label("settings.rules.check.details"),
                    None,
                    Tone::Plain,
                )
                .aria_selected(expanded)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.rules.detail = (!expanded).then(|| id.clone());
                    this.notify_rules(cx);
                })),
            ),
        );
        if expanded {
            let layout = self.processor_layout();
            for check in live {
                let p = self.nav.palette;
                let mut title = format!("PID {} · {}", check.pid, status(check));
                if check.denied && check.state != RuleState::Denied {
                    title.push_str(&format!(" · {}", label("settings.rules.check.denied")));
                }
                details = details
                    .child(
                        div()
                            .text_color(if check.state.warning() { p.io } else { p.muted })
                            .child(title),
                    )
                    .children(comparisons(check, layout.as_deref()));
            }
        }
        Some(details.into_any_element())
    }

    // One notice per failing instance until recovery. Group simultaneous
    // failures of a multi-process app into one notice with all PIDs in details.
    pub(super) fn announce_rule_failures(&mut self, window: &mut Window) {
        let Some(stats) = self.held.rule_stats.get() else {
            return;
        };
        let mut current = std::collections::HashSet::new();
        let mut notices = Vec::new();
        for rule in self.held.settings.rules.iter().filter(|r| r.is_active()) {
            let Some(s) = stats.get(&rule.id) else {
                continue;
            };
            let mut sent = false;
            for c in s.live.iter().filter(|c| c.state.warning()) {
                let key = (rule.id.clone(), c.pid, c.created.raw());
                if !sent && !self.rules.warned.contains(&key) {
                    sent = true;
                    let title = format!("{} · PID {}", rule.name, c.pid);
                    let mut body = status(c);
                    if let Some(line) = comparisons(c, self.processor_layout().as_deref()).first() {
                        body.push_str(&format!(" · {line}"));
                    }
                    notices.push((rule.id.clone(), title, body));
                }
                current.insert(key);
            }
        }
        self.rules.warned = current;
        for (id, title, body) in notices {
            self.toast_titled(
                widgets::ToastKind::Error,
                Some(title),
                body,
                12000,
                vec![(
                    label("settings.rules.check.details"),
                    Rc::new(move |this, window, cx| {
                        this.open_rules(Show::Rule(id.clone()), window, cx);
                        this.rules.detail = Some(id.clone());
                        this.notify_rules(cx);
                    }),
                )],
            );
            window.refresh();
        }
    }
}
