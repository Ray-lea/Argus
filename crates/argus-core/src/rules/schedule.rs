//! Resolve paths and temporary CPU limits on the rule worker. Sampling never
//! opens a process or waits for a launch timer.
use super::*;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RulePower {
    #[default]
    Normal,
    PluggedIn,
    Battery,
}

impl From<Option<bool>> for RulePower {
    fn from(plugged: Option<bool>) -> Self {
        match plugged {
            Some(true) => Self::PluggedIn,
            Some(false) => Self::Battery,
            None => Self::Normal,
        }
    }
}

/// Earlier previews stored the two power choices on the normal rule.
/// Split them once on read so either list can be edited independently.
pub fn read_rules<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<ProcessRule>, D::Error> {
    let mut rules = Vec::<ProcessRule>::deserialize(d)?;
    if rules
        .iter()
        .any(|r| r.schedule.plugged_in.is_some() || r.schedule.battery.is_some())
    {
        split_rules(&mut rules);
    }
    Ok(rules)
}

/// Seed both lists once. Shared edits never overwrite a customized list.
pub fn split_rules(rules: &mut Vec<ProcessRule>) {
    let mut ids: std::collections::HashSet<_> = rules.iter().map(|r| r.id.clone()).collect();
    let mut extra = Vec::new();
    for rule in rules
        .iter_mut()
        .filter(|r| r.schedule.power == RulePower::Normal)
    {
        for (power, suffix, cores) in [
            (RulePower::PluggedIn, "ac", rule.schedule.plugged_in.take()),
            (RulePower::Battery, "battery", rule.schedule.battery.take()),
        ] {
            let mut scoped = rule.clone();
            scoped.schedule.power = power;
            if cores.is_some() {
                scoped.cores = cores
            }
            scoped.id = format!("{}-{suffix}", rule.id);
            while !ids.insert(scoped.id.clone()) {
                scoped.id.push('-')
            }
            extra.push(scoped);
        }
    }
    rules.extend(extra);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GameMode {
    Normal,
    Trigger,
    #[default]
    Exempt,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RuleSchedule {
    pub power: RulePower,
    pub recursive: bool,
    #[serde(
        deserialize_with = "super::or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub plugged_in: Option<RuleCores>,
    #[serde(
        deserialize_with = "super::or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub battery: Option<RuleCores>,
    pub seconds: u32,
    #[serde(
        deserialize_with = "super::or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub launch: Option<RuleCores>,
    #[serde(deserialize_with = "read_game")]
    pub game: GameMode,
}

fn read_game<'de, D: serde::Deserializer<'de>>(d: D) -> Result<GameMode, D::Error> {
    Ok(super::or_none(d)?.unwrap_or_default())
}

impl RuleSchedule {
    pub(super) fn is_empty(&self) -> bool {
        self == &Self::default()
    }
    pub(super) fn acts(&self) -> bool {
        self.plugged_in.is_some()
            || self.battery.is_some()
            || self.seconds != 0
            || self.game != GameMode::Exempt
    }
}

#[derive(Clone, Default)]
pub struct RuleTarget {
    pub pid: u32,
    pub created: ProcessBirthMs,
    pub name: Arc<str>,
    pub path: Option<Arc<str>>,
    /// A known non-system app in our interactive session.
    pub eligible: bool,
    /// Sampled before applying a power list. Only explicit changes are owned.
    pub observed: PowerValues,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerValues {
    pub priority: Option<Priority>,
    pub efficiency: Option<bool>,
    pub io_priority: Option<IoPriority>,
    pub memory_priority: Option<MemoryPriority>,
}

#[derive(Default, Clone, Copy)]
struct PowerEdits {
    priority: Option<(Priority, Priority)>,
    efficiency: Option<(bool, bool)>,
    io: Option<(IoPriority, IoPriority)>,
    memory: Option<(MemoryPriority, MemoryPriority)>,
}

impl PowerEdits {
    /// When the next list omits a field, release it unless another program
    /// has changed it since. Shared rules keep their usual one-shot behavior.
    fn switch(&mut self, scoped: bool, observed: PowerValues, actions: &mut RuleActions) {
        fn field<T: Copy + Eq>(
            owned: &mut Option<(T, T)>,
            seen: Option<T>,
            next: &mut Option<T>,
            scoped: bool,
        ) {
            let old = owned
                .take()
                .filter(|(initial, last)| seen.is_some_and(|v| v == *last || v == *initial));
            if let Some(value) = *next {
                if scoped && let Some(initial) = old.map(|p| p.0).or(seen) {
                    *owned = Some((initial, value));
                }
            } else if let Some((initial, _)) = old {
                *next = Some(initial);
            }
        }
        // Windows lowers priority when efficiency mode is enabled.
        let mut priority = actions
            .priority
            .or_else(|| actions.efficiency.filter(|v| *v).map(|_| Priority::Idle));
        field(&mut self.priority, observed.priority, &mut priority, scoped);
        if actions.efficiency != Some(true) {
            actions.priority = priority
        }
        field(
            &mut self.efficiency,
            observed.efficiency,
            &mut actions.efficiency,
            scoped,
        );
        field(
            &mut self.io,
            observed.io_priority,
            &mut actions.io_priority,
            scoped,
        );
        field(
            &mut self.memory,
            observed.memory_priority,
            &mut actions.memory_priority,
            scoped,
        );
    }
}

pub(super) fn normalize(name: &str) -> String {
    let path = name.replace('/', "\\");
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_lowercase()
}

#[derive(Default)]
struct Choices {
    ac: Option<CoreChange>,
    battery: Option<CoreChange>,
    launch: Option<CoreChange>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Base,
    Ac,
    Battery,
    Launch,
    Gaming,
}

#[derive(Default)]
struct Instance {
    watch: Option<Box<verification::Watch>>,
    index: Option<usize>,
    has_path: bool,
    phase: Phase,
    pending_base: bool,
    edits: PowerEdits,
    saved: Option<(CoreLimits, CoreLimits)>,
    seen: bool,
    initialized: bool,
    power: RulePower,
    fresh: bool,
}

#[derive(Default)]
pub(super) struct Scheduler {
    live: HashMap<(u32, ProcessBirthMs), Instance>,
    choices: Vec<Choices>,
    efficient: Option<CoreChange>,
    pub(super) launching: bool,
    pub(super) watching: bool,
}

impl Scheduler {
    pub(super) fn configure(
        &mut self,
        rules: &[(ProcessRule, RuleActions)],
        cpu: Option<&CpuInfo>,
    ) {
        // Windows cannot reliably restore an unrestricted multi-group affinity.
        let cpu = cpu.filter(|cpu| {
            cpu.threads
                .first()
                .is_some_and(|first| cpu.threads.iter().all(|t| t.group == first.group))
        });
        let resolve = |choice: &RuleCores| cpu.and_then(|cpu| choice.change(cpu).ok());
        let all = RuleCores {
            choice: CoreChoice::All,
            affinity: true,
        };
        self.efficient = resolve(&RuleCores {
            choice: CoreChoice::Efficient,
            affinity: true,
        });
        self.choices = rules
            .iter()
            .map(|(rule, _)| {
                let s = &rule.schedule;
                Choices {
                    ac: if s.power == RulePower::PluggedIn {
                        rule.cores.as_ref()
                    } else {
                        s.plugged_in.as_ref()
                    }
                    .and_then(resolve),
                    battery: if s.power == RulePower::Battery {
                        rule.cores.as_ref()
                    } else {
                        s.battery.as_ref()
                    }
                    .and_then(resolve),
                    launch: resolve(s.launch.as_ref().unwrap_or(&all)),
                }
            })
            .collect();
    }
}

fn matched(
    target: &RuleTarget,
    by_name: &HashMap<String, usize>,
    rules: &[(ProcessRule, RuleActions)],
) -> Option<usize> {
    let path = target.path.as_deref().map(normalize);
    if let Some(i) = path
        .as_ref()
        .and_then(|path| by_name.get(path))
        .or_else(|| by_name.get(&target.name.to_lowercase()))
    {
        return Some(*i);
    }
    let path = path?;
    for (depth, (end, _)) in path.rmatch_indices('\\').enumerate() {
        if let Some(&i) = by_name.get(&path[..=end])
            && (depth == 0 || rules[i].0.schedule.recursive)
        {
            return Some(i);
        }
    }
    None
}

fn delta(from: &CoreLimits, to: &CoreLimits) -> CoreChange {
    CoreChange {
        sets: (from.sets != to.sets).then(|| to.sets.clone()),
        affinity: (from.affinity != to.affinity).then(|| to.affinity.clone()),
    }
}

type ResultOfRule = Result<RuleOutcome, ActionError>;

impl Instance {
    /// Re-read before each transition. If another actor changed either mask,
    /// relinquish ownership instead of restoring over their edit.
    fn transition(
        &mut self,
        next: Option<&CoreChange>,
        mut access: impl FnMut(Option<&CoreChange>) -> Result<CoreLimits, ActionError>,
    ) -> ResultOfRule {
        if next.is_none() && self.saved.is_none() {
            return Ok(RuleOutcome::Applied);
        }
        let current = access(None)?;
        let original = if let Some((original, last)) = self.saved.take() {
            if last != current {
                self.pending_base = false;
                return Ok(RuleOutcome::Limited);
            }
            original
        } else {
            current.clone()
        };
        // Leave an existing E-core subset alone. In particular, starting a
        // game must not broaden a background app's tighter affinity.
        if self.phase == Phase::Gaming
            && let Some(efficient) = next.and_then(|c| c.affinity.as_ref())
            && ((!current.affinity.is_empty() && current.affinity.is_subset(efficient))
                || (current.affinity.is_empty()
                    && !current.sets.is_empty()
                    && current.sets.is_subset(efficient)))
        {
            self.saved = Some((original, current));
            return Ok(RuleOutcome::Applied);
        }
        let desired = match next {
            Some(change) => CoreLimits {
                sets: change.sets.clone().unwrap_or_default(),
                affinity: change.affinity.clone().unwrap_or_default(),
            },
            None => original.clone(),
        };
        let actual = if current == desired {
            current
        } else {
            match access(Some(&delta(&current, &desired))) {
                Ok(now) => now,
                Err(error) => {
                    // A two-mask write can fail after its first step.
                    if let Ok(now) = access(None)
                        && now != original
                    {
                        self.saved = Some((original, now));
                    }
                    return Err(error);
                }
            }
        };
        let kept = actual == desired;
        if next.is_some() || !kept {
            self.saved = Some((original, actual))
        }
        Ok(if kept {
            RuleOutcome::Applied
        } else {
            RuleOutcome::Limited
        })
    }
}

impl RuleEngine {
    /// Only the rule worker performs these reads. No verification path
    /// calls execute or retries an action that another program changed.
    pub fn verify_due(
        &mut self,
        now: i64,
        mut read: impl FnMut(u32, ProcessBirthMs, &RuleActions) -> Result<Reading, ActionError>,
    ) {
        for stats in self.stats.values_mut() {
            stats.live.clear()
        }
        self.schedule.watching = false;
        for row in self.schedule.live.values_mut() {
            let (Some(index), Some(watch)) = (row.index, row.watch.as_mut()) else {
                continue;
            };
            if !watch.check(now, &mut read) {
                row.watch = None;
                continue;
            }
            self.schedule.watching |= watch.due != i64::MAX;
            self.stats
                .entry(self.rules[index].0.id.clone())
                .or_default()
                .live
                .push(watch.report.clone());
        }
        for stats in self.stats.values_mut() {
            stats.live.sort_by_key(|c| c.pid);
        }
    }

    pub fn verification_pending(&self) -> bool {
        self.schedule.watching
    }

    pub fn launch_pending(&self) -> bool {
        self.schedule.launching
    }

    pub fn restore(
        &mut self,
        mut access: impl FnMut(
            u32,
            ProcessBirthMs,
            Option<&CoreChange>,
        ) -> Result<CoreLimits, ActionError>,
    ) {
        for ((pid, created), mut instance) in self.schedule.live.drain() {
            let _ = instance.transition(None, |change| access(pid, created, change));
        }
    }

    pub fn apply_snapshot(
        &mut self,
        targets: &[RuleTarget],
        now_ms: i64,
        plugged: Option<bool>,
        mut execute: impl FnMut(&RuleActions, u32, ProcessBirthMs) -> ResultOfRule,
        mut access: impl FnMut(
            u32,
            ProcessBirthMs,
            Option<&CoreChange>,
        ) -> Result<CoreLimits, ActionError>,
    ) {
        let scheduler = &mut self.schedule;
        scheduler.launching = false;
        if self.by_name.is_empty() && scheduler.live.is_empty() {
            return;
        }
        // Resolve every trigger before changing anything, independent of row order.
        let mut trigger = None;
        let power = RulePower::from(plugged);
        let scoped = self.by_name.get(&power);
        let normal = self.by_name.get(&RulePower::Normal);
        for t in targets {
            let state = scheduler.live.entry((t.pid, t.created)).or_default();
            if self.recheck
                || !state.initialized
                || state.power != power
                || state.has_path != t.path.is_some()
            {
                state.power = power;
                let index = scoped
                    .and_then(|index| matched(t, index, &self.rules))
                    .or_else(|| {
                        if power == RulePower::Normal {
                            return None;
                        }
                        normal.and_then(|index| matched(t, index, &self.rules))
                    });
                state.fresh = self.recheck || !state.initialized || index != state.index;
                state.index = index;
                state.has_path = t.path.is_some();
            }
            state.seen = true;
            state.initialized = true;
            if t.eligible
                && let Some(i) = state.index
                && self.rules[i].0.schedule.game == GameMode::Trigger
            {
                trigger = Some(i)
            }
        }
        for t in targets {
            let state = scheduler.live.get_mut(&(t.pid, t.created)).unwrap();
            let fresh = std::mem::take(&mut state.fresh);
            let entry = state.index.map(|i| (&self.rules[i], &scheduler.choices[i]));
            let game = entry.map(|((r, _), _)| r.schedule.game);
            let (phase, next) = if trigger.is_some()
                && t.eligible
                && game == Some(GameMode::Normal)
                && scheduler.efficient.is_some()
            {
                (Phase::Gaming, scheduler.efficient.as_ref())
            } else if let Some(((rule, _), choices)) = entry {
                let seconds = rule.schedule.seconds;
                if seconds != 0
                    && now_ms.saturating_sub(t.created.raw()) < i64::from(seconds) * 1000
                    && choices.launch.is_some()
                {
                    scheduler.launching = true;
                    (Phase::Launch, choices.launch.as_ref())
                } else {
                    match plugged {
                        Some(true) if choices.ac.is_some() => (Phase::Ac, choices.ac.as_ref()),
                        Some(false) if choices.battery.is_some() => {
                            (Phase::Battery, choices.battery.as_ref())
                        }
                        _ => (Phase::Base, None),
                    }
                }
            } else {
                (Phase::Base, None)
            };
            if !fresh && phase == state.phase {
                continue;
            }
            let gaming = phase == Phase::Gaming;
            state.phase = phase;
            let mut actions = RuleActions::default();
            let mut edits = state.edits;
            if fresh {
                if let Some(((_, base), _)) = entry {
                    actions = base.clone()
                }
                let scoped = entry.is_some_and(|((r, _), _)| r.schedule.power != RulePower::Normal);
                edits.switch(scoped, t.observed, &mut actions);
                state.pending_base = !scoped && actions.cores.is_some() && next.is_some();
                if next.is_some() || scoped {
                    actions.cores = None
                }
            }
            let temporary = next.is_some() || state.saved.is_some();
            let mut result = state.transition(next, |change| access(t.pid, t.created, change));
            if next.is_none() && state.pending_base && result == Ok(RuleOutcome::Applied) {
                actions.cores = entry.and_then(|((_, base), _)| base.cores.clone());
                state.pending_base = false;
            }
            if !actions.is_empty() {
                let applied = execute(&actions, t.pid, t.created);
                if applied.is_ok() {
                    state.edits = edits
                }
                if applied != Ok(RuleOutcome::Applied) {
                    result = applied
                }
            }
            state.watch = entry.map(|((rule, base), _)| {
                let mut expected = base.clone();
                let phase = match state.phase {
                    Phase::Launch => RulePhase::Launch,
                    Phase::Gaming => RulePhase::Gaming,
                    _ if rule.schedule.game == GameMode::Trigger && t.eligible => {
                        RulePhase::Trigger
                    }
                    _ => RulePhase::Normal,
                };
                if let Some(change) = next {
                    expected.cores = Some(change.clone());
                    // Game mode intentionally preserves an existing E-core subset.
                    if gaming
                        && result == Ok(RuleOutcome::Applied)
                        && let Some((_, last)) = &state.saved
                    {
                        expected.cores = Some(CoreChange {
                            sets: Some(last.sets.clone()),
                            affinity: Some(last.affinity.clone()),
                        });
                    }
                }
                Box::new(verification::Watch::new(
                    t,
                    expected,
                    phase,
                    result == Err(ActionError::AccessDenied),
                    now_ms,
                ))
            });
            if actions.is_empty() && !temporary {
                continue;
            }
            let Some(index) = state.index else {
                continue;
            };
            let stats = self
                .stats
                .entry(self.rules[index].0.id.clone())
                .or_default();
            match result {
                Ok(RuleOutcome::Applied) => stats.applied += 1,
                Ok(RuleOutcome::Limited) => stats.limited += 1,
                Err(ActionError::AccessDenied) => stats.denied += 1,
                Err(ActionError::NotFound) => {}
                Err(_) => stats.failed += 1,
            }
        }
        scheduler.live.retain(|&(pid, created), state| {
            if std::mem::take(&mut state.seen) {
                return !self.by_name.is_empty();
            }
            // A row can disappear for a sample even if its process survived.
            // Verify the birth time before releasing the last saved limits.
            if state.saved.is_some() {
                let _ = state.transition(None, |change| access(pid, created, change));
            }
            false
        });
        self.recheck = false;
    }
}
