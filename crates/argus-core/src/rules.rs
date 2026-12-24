//! Rules that give programs their priorities, efficiency mode and CPU cores
//! as they start: the engine checks every new process instance against the
//! rules once, and every running one again whenever the rules change.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
use crate::actions;
use crate::actions::{ActionError, CoreChange, CoreLimits, IoPriority, MemoryPriority, Priority};
use crate::hardware::CpuInfo;
use crate::identity::ProcessBirthMs;

mod cores;
pub use cores::{CoreChoice, RuleCores, Unfit};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessRule {
    pub id: String,
    /// Executable file name, matched case-insensitively (`chrome.exe`).
    pub name: String,
    pub enabled: bool,
    pub priority: Option<Priority>,
    /// `Some(true)` turns efficiency mode on, `Some(false)` off.
    pub efficiency: Option<bool>,
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub io_priority: Option<IoPriority>,
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub memory_priority: Option<MemoryPriority>,
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "Option::is_none"
    )]
    pub cores: Option<RuleCores>,
}

/// A value of another version that does not read here asks for nothing,
/// rather than taking the rule and the settings around it along.
fn or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or(None))
}

impl ProcessRule {
    /// Whether it asks for anything.
    pub fn acts(&self) -> bool {
        self.priority.is_some()
            || self.efficiency.is_some()
            || self.io_priority.is_some()
            || self.memory_priority.is_some()
            || self.cores.is_some()
    }

    /// Whether it is on and asks for something.
    pub fn is_active(&self) -> bool {
        self.enabled && self.acts()
    }
}

/// What a rule asks of a process on this machine: its cores as the processors
/// they are here, and nothing where the processor has no such cores.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleActions {
    pub priority: Option<Priority>,
    pub efficiency: Option<bool>,
    pub io_priority: Option<IoPriority>,
    pub memory_priority: Option<MemoryPriority>,
    pub cores: Option<CoreChange>,
}

impl RuleActions {
    pub fn of(rule: &ProcessRule, cpu: Option<&CpuInfo>) -> Self {
        Self {
            priority: rule.priority,
            efficiency: rule.efficiency,
            io_priority: rule.io_priority.filter(|priority| priority.settable()),
            memory_priority: rule.memory_priority,
            cores: rule
                .cores
                .as_ref()
                .zip(cpu)
                .and_then(|(cores, cpu)| cores.change(cpu).ok()),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Whether a process left with `limits` runs where it was asked to.
    pub fn kept(&self, limits: Option<&CoreLimits>) -> bool {
        self.cores
            .as_ref()
            .zip(limits)
            .is_none_or(|(change, limits)| change.fulfilled_by(limits))
    }
}

/// What came of applying a rule to a process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOutcome {
    Applied,
    /// Something else, such as a job, keeps the process to other cores.
    Limited,
}

/// What a rule has done since Argus started (or since it was last edited).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleStats {
    pub applied: u32,
    /// Processes that something else keeps to other cores than the rule's.
    pub limited: u32,
    /// Processes it could not change without administrator rights.
    pub denied: u32,
    /// Transport or other unexpected errors; never silently replayed.
    pub failed: u32,
}

#[derive(Default)]
pub struct RuleEngine {
    rules: Vec<(ProcessRule, RuleActions)>,
    /// Active rule (index into `rules`) by lowercase executable name.
    by_name: HashMap<String, usize>,
    /// Process instances already checked.
    seen: HashSet<(u32, ProcessBirthMs)>,
    scratch_seen: HashSet<(u32, ProcessBirthMs)>,
    stats: HashMap<String, RuleStats>,
    /// Check every process on the next call, not just new ones.
    recheck: bool,
}

impl RuleEngine {
    /// Takes up `rules` as they apply on `cpu`.
    pub fn set_rules(&mut self, rules: Vec<ProcessRule>, cpu: Option<&CpuInfo>) {
        let rules: Vec<(ProcessRule, RuleActions)> = rules
            .into_iter()
            .map(|rule| {
                let actions = RuleActions::of(&rule, cpu);
                (rule, actions)
            })
            .collect();
        self.by_name.clear();
        for (i, (rule, actions)) in rules.iter().enumerate() {
            if rule.enabled && !actions.is_empty() {
                // The first rule for a name wins.
                self.by_name
                    .entry(rule.name.trim().to_lowercase())
                    .or_insert(i);
            }
        }
        // An edited rule starts counting again.
        let old: HashMap<&str, &(ProcessRule, RuleActions)> = self
            .rules
            .iter()
            .map(|rule| (rule.0.id.as_str(), rule))
            .collect();
        self.stats.retain(|id, _| {
            rules
                .iter()
                .any(|rule| rule.0.id == *id && old.get(id.as_str()) == Some(&rule))
        });
        self.rules = rules;
        self.recheck = true;
    }

    /// Matches the rules against processes that started since the last call
    /// (against all of them right after the rules changed). `execute` carries
    /// a matched rule out: the host does so outside the sampling thread, or
    /// through the privileged service.
    pub fn apply_with<'a>(
        &mut self,
        processes: impl IntoIterator<Item = (u32, ProcessBirthMs, &'a str)>,
        mut execute: impl FnMut(&RuleActions, u32, ProcessBirthMs) -> Result<RuleOutcome, ActionError>,
    ) {
        if self.by_name.is_empty() {
            // Nothing to do; adding a rule rechecks everything anyway.
            self.seen.clear();
            if self.seen.capacity() > 64 {
                self.seen.shrink_to_fit();
            }
            self.scratch_seen.clear();
            if self.scratch_seen.capacity() > 64 {
                self.scratch_seen.shrink_to_fit();
            }
            self.recheck = false;
            return;
        }
        let processes = processes.into_iter();
        self.scratch_seen.clear();
        self.scratch_seen.reserve(processes.size_hint().0);
        let mut name = String::new();
        for (pid, created, process_name) in processes {
            let key = (pid, created);
            self.scratch_seen.insert(key);
            if !self.recheck && self.seen.contains(&key) {
                continue;
            }
            name.clear();
            if process_name.is_ascii() {
                name.push_str(process_name);
                name.make_ascii_lowercase();
            } else {
                // Match the full-string mapping used for stored rules, including
                // context-sensitive letters such as Greek final sigma.
                name = process_name.to_lowercase();
            }
            let Some(&i) = self.by_name.get(&name) else {
                continue;
            };
            let (rule, actions) = &self.rules[i];
            let result = execute(actions, pid, created);
            let stats = self.stats.entry(rule.id.clone()).or_default();
            match result {
                Ok(RuleOutcome::Applied) => stats.applied += 1,
                Ok(RuleOutcome::Limited) => stats.limited += 1,
                Err(ActionError::AccessDenied) => stats.denied += 1,
                Err(ActionError::NotFound) => {}
                Err(_) => stats.failed += 1,
            }
        }
        std::mem::swap(&mut self.seen, &mut self.scratch_seen);
        self.scratch_seen.clear();
        let reserve = self.seen.len() + 32;
        if self.seen.capacity() > reserve * 2 {
            self.seen.shrink_to(reserve);
        }
        if self.scratch_seen.capacity() > reserve * 2 {
            self.scratch_seen.shrink_to(reserve);
        }
        self.recheck = false;
    }

    pub fn stats(&self) -> HashMap<String, RuleStats> {
        self.stats.clone()
    }

    /// A different executor (service started/stopped/restarted) starts a fresh
    /// accounting period and retries processes denied under the old rights.
    pub fn reset_executor(&mut self) {
        self.stats.clear();
        self.recheck = true;
    }
}

/// Carries out everything a rule asks of a process, and returns the cores it
/// is then kept to if the rule sets them. One thing refused does not keep the
/// others from being done; the first refusal is what is told.
#[cfg(windows)]
pub fn apply_rule(
    rule: &RuleActions,
    pid: u32,
    create_time: ProcessBirthMs,
) -> Result<Option<CoreLimits>, ActionError> {
    let mut refused = None;
    let mut limits = None;
    let mut tell = |result: Result<(), ActionError>| match result {
        // It is gone, and so is what is left to do.
        Err(ActionError::NotFound) => Err(ActionError::NotFound),
        Err(error) => {
            refused.get_or_insert(error);
            Ok(())
        }
        Ok(()) => Ok(()),
    };
    // Efficiency mode first: turning it on also lowers the priority, which an
    // explicit priority in the same rule then overrides.
    if let Some(on) = rule.efficiency {
        tell(actions::set_efficiency_mode(pid, create_time, on))?;
    }
    if let Some(priority) = rule.priority {
        tell(actions::set_priority(pid, create_time, priority).map(drop))?;
    }
    if let Some(priority) = rule.io_priority {
        tell(actions::set_io_priority(pid, create_time, priority).map(drop))?;
    }
    if let Some(priority) = rule.memory_priority {
        tell(actions::set_memory_priority(pid, create_time, priority).map(drop))?;
    }
    if let Some(change) = &rule.cores {
        tell(actions::set_cores(pid, create_time, change).map(|now| limits = Some(now)))?;
    }
    match refused {
        Some(error) => Err(error),
        None => Ok(limits),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CoreChoice, ProcessRule, RuleActions, RuleCores, RuleEngine, RuleOutcome, RuleStats,
    };
    use crate::ProcessBirthMs;
    use crate::actions::{ActionError, IoPriority, MemoryPriority, Priority};
    use crate::hardware::{CpuInfo, CpuThread};

    fn rule(name: &str) -> ProcessRule {
        ProcessRule {
            id: "rule".into(),
            name: name.into(),
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn unicode_case_variants_match_stored_rules_once_per_process() {
        for (saved, running) in [
            ("EDITOR.EXE", "editor.exe"),
            ("РЕДАКТОР.EXE", "Редактор.exe"),
            ("ÉDITEUR.EXE", "éditeur.exe"),
            ("ΟΣ-1.EXE", "ος-1.exe"),
        ] {
            let mut engine = RuleEngine::default();
            let rule = ProcessRule {
                efficiency: Some(true),
                ..rule(saved)
            };
            engine.set_rules(vec![rule], None);
            let mut applied = Vec::new();
            for _ in 0..2 {
                engine.apply_with(
                    [
                        (1, ProcessBirthMs::from_raw(1), saved),
                        (2, ProcessBirthMs::from_raw(2), running),
                        (3, ProcessBirthMs::from_raw(3), "unrelated.exe"),
                    ],
                    |_, pid, _| {
                        applied.push(pid);
                        Ok(RuleOutcome::Applied)
                    },
                );
            }
            assert_eq!(applied, [1, 2], "{saved} / {running}");
            assert_eq!(engine.stats()["rule"].applied, 2);
        }
    }

    #[test]
    fn a_rule_saved_before_reads_and_one_of_another_version_keeps_the_rest() {
        let before = serde_json::json!({
            "id": "a", "name": "app.exe", "enabled": true, "priority": "high", "efficiency": null
        });
        let read: ProcessRule = serde_json::from_value(before.clone()).unwrap();
        assert_eq!(read.priority, Some(Priority::High));
        assert!(read.cores.is_none());
        // What it did not have is not written either.
        assert_eq!(serde_json::to_value(&read).unwrap(), before);
        let later: ProcessRule = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "app.exe", "enabled": true, "priority": "high", "efficiency": null,
            "ioPriority": "background",
            "memoryPriority": "low",
            "cores": {"choice": {"part": "quantum"}},
            "network": "metered"
        }))
        .unwrap();
        assert_eq!(later.priority, Some(Priority::High));
        assert_eq!(later.memory_priority, Some(MemoryPriority::Low));
        assert!(later.io_priority.is_none() && later.cores.is_none());
        let whole = ProcessRule {
            io_priority: Some(IoPriority::VeryLow),
            memory_priority: Some(MemoryPriority::Medium),
            cores: Some(RuleCores {
                affinity: true,
                choice: CoreChoice::Cache { index: 1 },
            }),
            ..read
        };
        let saved = serde_json::to_string(&whole).unwrap();
        assert_eq!(serde_json::from_str::<ProcessRule>(&saved).unwrap(), whole);
    }

    #[test]
    fn a_rule_whose_cores_the_processor_lacks_does_the_rest() {
        let mut cpu = CpuInfo::default();
        cpu.threads = (0..4)
            .map(|processor| CpuThread {
                processor,
                efficient: processor > 1,
                ..Default::default()
            })
            .collect();
        let cores = |choice| {
            Some(RuleCores {
                affinity: false,
                choice,
            })
        };
        let both = ProcessRule {
            priority: Some(Priority::High),
            cores: cores(CoreChoice::LargeCache),
            ..rule("app.exe")
        };
        let actions = RuleActions::of(&both, Some(&cpu));
        assert_eq!(actions.priority, Some(Priority::High));
        assert!(actions.cores.is_none());
        let asked = |cores, cpu: Option<&CpuInfo>| {
            let mut engine = RuleEngine::default();
            engine.set_rules(
                vec![ProcessRule {
                    cores,
                    ..rule("app.exe")
                }],
                cpu,
            );
            let mut asked = 0;
            engine.apply_with(
                [(1, ProcessBirthMs::from_raw(1), "app.exe")],
                |actions, _, _| {
                    assert!(actions.cores.is_some());
                    asked += 1;
                    Ok(RuleOutcome::Applied)
                },
            );
            asked
        };
        assert_eq!(asked(cores(CoreChoice::Efficient), Some(&cpu)), 1);
        // Nothing left to ask for: the rule does not run at all.
        assert_eq!(asked(cores(CoreChoice::LargeCache), Some(&cpu)), 0);
        assert_eq!(asked(cores(CoreChoice::Efficient), None), 0);
    }

    #[test]
    fn what_came_of_a_rule_is_counted_apart() {
        let mut engine = RuleEngine::default();
        let rule = ProcessRule {
            io_priority: Some(IoPriority::Low),
            ..rule("app.exe")
        };
        engine.set_rules(vec![rule.clone()], None);
        let outcomes = [
            Ok(RuleOutcome::Applied),
            Ok(RuleOutcome::Limited),
            Err(ActionError::AccessDenied),
            Err(ActionError::Refused),
            Err(ActionError::NotFound),
        ];
        engine.apply_with(
            (0..5).map(|pid| (pid, ProcessBirthMs::from_raw(1), "app.exe")),
            |_, pid, _| outcomes[pid as usize].clone(),
        );
        let counted = RuleStats {
            applied: 1,
            limited: 1,
            denied: 1,
            failed: 1,
        };
        assert_eq!(engine.stats()["rule"], counted);
        // The same rule goes on counting, an edited one starts again.
        engine.set_rules(vec![rule.clone()], None);
        assert_eq!(engine.stats()["rule"], counted);
        engine.set_rules(
            vec![ProcessRule {
                io_priority: Some(IoPriority::VeryLow),
                ..rule
            }],
            None,
        );
        assert!(engine.stats().is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn everything_a_rule_asks_for_reaches_the_process() {
        use crate::actions::{CoreChange, Processors};
        use windows::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let (_child, pid, created) = crate::actions::tests::idle_child();
        let handle = crate::util::OwnedHandle(
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.unwrap(),
        );
        let first = Processors::of_group(0, 1);
        let rule = RuleActions {
            priority: Some(Priority::BelowNormal),
            efficiency: Some(true),
            io_priority: Some(IoPriority::Low),
            memory_priority: Some(MemoryPriority::Medium),
            cores: Some(CoreChange {
                sets: Some(first.clone()),
                affinity: None,
            }),
        };
        let limits = super::apply_rule(&rule, pid, created).unwrap();
        assert!(rule.kept(limits.as_ref()));
        assert_eq!(limits.unwrap().sets, first);
        // The rule's own priority stands over that of efficiency mode.
        assert_eq!(
            unsafe { GetPriorityClass(handle.0) },
            BELOW_NORMAL_PRIORITY_CLASS.0
        );
        assert_eq!(crate::process::io_priority(handle.0), Some(IoPriority::Low));
        assert_eq!(
            crate::process::memory_priority(handle.0),
            Some(MemoryPriority::Medium)
        );
        // Another instance under the same number is left alone.
        let other = ProcessBirthMs::from_raw(created.raw() + 1);
        assert_eq!(
            super::apply_rule(&rule, pid, other),
            Err(ActionError::NotFound)
        );
    }
}
