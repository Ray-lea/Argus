//! Rule transitions against a simulated hybrid CPU and process table.
use argus_core::ProcessBirthMs;
use argus_core::actions::{CoreChange, CoreLimits, Processors};
use argus_core::hardware::{CpuInfo, CpuThread};
use argus_core::rules::{
    CoreChoice, GameMode, ProcessRule, RuleActions, RuleCores, RuleEngine, RuleOutcome, RuleTarget,
};
use argus_view_logic::cores::{Layout, Means, Picker, Settled};
use std::cell::RefCell;
use std::collections::HashMap;

fn cpu() -> CpuInfo {
    let mut cpu = CpuInfo::default();
    cpu.threads = (0..6)
        .map(|processor| CpuThread {
            processor,
            core: u32::from(if processor < 4 {
                processor / 2
            } else {
                processor
            }),
            efficient: processor >= 4,
            ..Default::default()
        })
        .collect();
    cpu
}

fn rule(name: &str) -> ProcessRule {
    ProcessRule {
        id: name.into(),
        name: name.into(),
        enabled: true,
        ..Default::default()
    }
}

fn target(pid: u32, path: &str) -> RuleTarget {
    RuleTarget {
        pid,
        name: path.rsplit('\\').next().unwrap().into(),
        created: ProcessBirthMs::from_raw(1000),
        path: Some(path.into()),
        eligible: true,
        observed: Default::default(),
    }
}

fn affinity(choice: CoreChoice) -> RuleCores {
    RuleCores {
        affinity: true,
        choice,
    }
}
fn mask(value: u64) -> Processors {
    Processors::of_group(0, value)
}

#[derive(Default)]
struct Machine {
    engine: RuleEngine,
    limits: HashMap<u32, CoreLimits>,
    writes: usize,
    actions: Vec<RuleActions>,
}

impl Machine {
    fn tick(&mut self, targets: &[RuleTarget], now: i64, plugged: Option<bool>) {
        let table = RefCell::new((&mut self.limits, &mut self.writes));
        let access = |pid, change: Option<&CoreChange>| {
            let mut table = table.borrow_mut();
            if change.is_some() {
                *table.1 += 1
            }
            let limits = table.0.entry(pid).or_default();
            if let Some(change) = change {
                if let Some(mask) = &change.sets {
                    limits.sets = mask.clone()
                }
                if let Some(mask) = &change.affinity {
                    limits.affinity = mask.clone()
                }
            }
            limits.clone()
        };
        self.engine.apply_snapshot(
            targets,
            now,
            plugged,
            |actions, pid, _| {
                self.actions.push(actions.clone());
                access(pid, actions.cores.as_ref());
                Ok(RuleOutcome::Applied)
            },
            |pid, _, change| Ok(access(pid, change)),
        );
    }
}

#[test]
fn unchanged_unlimited_and_partly_overlapping_sets_warn() {
    let cpu = cpu();
    let layout = Layout::of(&cpu).unwrap();
    let change = affinity(CoreChoice::Performance).change(&cpu).unwrap();
    let rule = RuleActions {
        cores: Some(change.clone()),
        ..Default::default()
    };
    assert!(!rule.kept(None));
    assert!(matches!(
        layout.settled(&change, &CoreLimits::default()),
        Settled::Held(_)
    ));
    let limits = CoreLimits {
        sets: mask(3),
        affinity: mask(15),
    };
    assert!(!rule.kept(Some(&limits)));
    assert_eq!(layout.effective(&limits), vec![0, 1]);
    let picker = Picker::new(layout, Some(limits));
    assert_eq!(picker.means(), Means::Affinity);
    assert_eq!(picker.numbers(), vec![0, 1, 2, 3]);
}

#[test]
fn executable_then_name_then_nearest_folder_with_component_boundaries() {
    let mut rules = [
        r"C:\Apps\",
        r"C:\Apps\Sub\",
        "test.exe",
        r"C:\Apps\Sub\test.exe",
    ]
    .map(rule);
    for r in &mut rules {
        r.efficiency = Some(true)
    }
    rules[0].schedule.recursive = true;
    let mut m = Machine::default();
    m.engine.set_rules(rules.to_vec(), None);
    let targets = [
        r"c:\APPS\sub\Test.exe",
        r"C:\Apps\test.exe",
        r"C:\Apps\Sub\a.exe",
        r"C:\Apps\Sub\Deep\a.exe",
        r"C:\Apps-old\a.exe",
    ];
    let targets: Vec<_> = targets
        .iter()
        .enumerate()
        .map(|(i, path)| target(i as u32, path))
        .collect();
    m.tick(&targets, 1000, None);
    m.tick(&targets, 2000, None);
    for rule in rules {
        assert_eq!(m.engine.stats()[&rule.id].applied, 1)
    }
    assert!(!m.limits.contains_key(&4));
}

#[test]
fn launch_expires_from_birth_and_power_switches_only_on_edges() {
    let mut r = rule("app.exe");
    r.schedule.seconds = 5;
    r.schedule.plugged_in = Some(affinity(CoreChoice::Performance));
    r.schedule.battery = Some(affinity(CoreChoice::Efficient));
    let mut m = Machine::default();
    m.engine.set_rules(vec![r], Some(&cpu()));
    let apps = [target(1, "app.exe")];
    m.limits.entry(1).or_default().sets = mask(1);
    m.tick(&apps, 5999, Some(true));
    assert!(m.engine.launch_pending());
    assert!(m.limits[&1].is_free());
    m.tick(&apps, 6000, Some(true));
    assert!(!m.engine.launch_pending());
    assert_eq!(m.limits[&1].affinity, mask(15));
    m.tick(&apps, 7000, Some(false));
    m.tick(&apps, 8000, Some(false));
    assert_eq!(m.limits[&1].affinity, mask(48));
    assert_eq!(m.writes, 3);
    m.engine.set_rules(vec![], Some(&cpu()));
    m.tick(&apps, 9000, None);
    assert_eq!(m.limits[&1].sets, mask(1));
    assert!(m.limits[&1].affinity.is_empty());
}

#[test]
fn custom_seconds_are_positive_whole_numbers_and_keep_old_presets() {
    use argus_view_logic::rules::launch_seconds;
    for (text, seconds) in [
        ("1", 1),
        (" 45 ", 45),
        ("60", 60),
        ("120", 120),
        ("301", 301),
    ] {
        assert_eq!(launch_seconds(text), Some(seconds));
    }
    for text in ["", "0", "-1", "1.5", "45s", "4294967296"] {
        assert_eq!(launch_seconds(text), None);
    }
}

#[test]
fn launch_cores_only_apply_during_the_saved_custom_interval() {
    let mut r = rule("vlc.exe");
    r.cores = Some(affinity(CoreChoice::Efficient));
    r.schedule.launch = Some(affinity(CoreChoice::Performance));
    let mut m = Machine::default();
    let apps = [target(1, "vlc.exe")];
    m.engine.set_rules(vec![r.clone()], Some(&cpu()));
    m.tick(&apps, 1000, None);
    assert!(!m.engine.launch_pending());
    assert_eq!(m.limits[&1].affinity, mask(48));
    r.schedule.seconds = argus_view_logic::rules::launch_seconds("45").unwrap();
    let saved = serde_json::to_value(&r).unwrap();
    m.engine
        .set_rules(vec![serde_json::from_value(saved).unwrap()], Some(&cpu()));
    m.tick(&apps, 45999, None);
    assert!(m.engine.launch_pending());
    assert_eq!(m.limits[&1].affinity, mask(15));
    m.tick(&apps, 46000, None);
    assert!(!m.engine.launch_pending());
    assert_eq!(m.limits[&1].affinity, mask(48));
}

#[test]
fn custom_launch_then_default_and_pid_reuse() {
    let mut r = rule("app.exe");
    r.schedule.seconds = 5;
    r.schedule.launch = Some(affinity(CoreChoice::Performance));
    r.cores = Some(affinity(CoreChoice::Efficient));
    let mut m = Machine::default();
    m.engine.set_rules(vec![r], Some(&cpu()));
    let mut apps = [target(1, "app.exe")];
    m.tick(&apps, 3000, None);
    assert_eq!(m.limits[&1].affinity, mask(15));
    m.tick(&apps, 6000, None);
    assert_eq!(m.limits[&1].affinity, mask(48));
    apps[0].created = ProcessBirthMs::from_raw(6500);
    m.tick(&apps, 7000, None);
    assert_eq!(m.limits[&1].affinity, mask(15));
}

fn normal(name: &str) -> ProcessRule {
    let mut r = rule(name);
    r.schedule.game = GameMode::Normal;
    r
}

fn gaming() -> Machine {
    let mut r = rule("game.exe");
    r.schedule.game = GameMode::Trigger;
    let mut e = rule("chat.exe");
    e.schedule.game = GameMode::Exempt;
    let mut m = Machine::default();
    m.engine.set_rules(
        vec![
            r,
            e,
            normal("app.exe"),
            normal("browser.exe"),
            normal("system.exe"),
        ],
        Some(&cpu()),
    );
    m
}

#[test]
fn game_restores_both_masks_after_last_exit_and_respects_exclusions() {
    let mut m = gaming();
    let mut apps = [
        target(1, "app.exe"),
        target(2, "chat.exe"),
        target(3, "system.exe"),
        target(4, "game.exe"),
        target(5, "game.exe"),
    ];
    apps[2].eligible = false;
    let original = CoreLimits {
        sets: mask(3),
        affinity: mask(15),
    };
    m.limits.insert(1, original.clone());
    m.tick(&apps, 2000, None);
    assert_eq!(m.limits.len(), 1);
    assert_eq!(m.limits[&1].affinity, mask(48));
    m.tick(&apps[..4], 3000, None);
    assert_eq!(m.writes, 1);
    m.tick(&apps[..3], 4000, None);
    assert_eq!(m.limits[&1], original);
}

#[test]
fn later_manual_edits_survive_restoration() {
    let mut m = gaming();
    let apps = [target(1, "app.exe"), target(4, "game.exe")];
    m.tick(&apps, 2000, None);
    m.limits.get_mut(&1).unwrap().affinity = mask(8);
    m.tick(&apps[..1], 3000, None);
    assert_eq!(m.limits[&1].affinity, mask(8));
}

#[test]
fn no_efficiency_cores_or_multiple_groups_leave_other_apps_alone() {
    for groups in [false, true] {
        let mut cpu = cpu();
        for thread in &mut cpu.threads {
            if groups {
                thread.group = u16::from(thread.efficient)
            } else {
                thread.efficient = false
            }
        }
        let mut r = rule("game.exe");
        r.schedule.game = GameMode::Trigger;
        let mut m = Machine::default();
        m.engine.set_rules(vec![r, normal("app.exe")], Some(&cpu));
        m.tick(&[target(1, "app.exe"), target(4, "game.exe")], 2000, None);
        assert_eq!(m.writes, 0);
    }
}

#[test]
fn background_apps_started_during_a_game_keep_narrower_limits() {
    let mut m = gaming();
    let apps = [
        target(4, "game.exe"),
        target(1, "app.exe"),
        target(2, "browser.exe"),
    ];
    m.tick(&apps[..1], 1000, None);
    m.limits.entry(1).or_default().affinity = mask(16);
    m.tick(&apps, 2000, None);
    assert_eq!(m.limits[&1].affinity, mask(16));
    assert_eq!(m.limits[&2].affinity, mask(48));
    m.tick(&apps[1..], 3000, None);
    assert!(m.limits[&2].is_free());
    assert_eq!(m.writes, 2);
}

#[test]
fn a_battery_only_override_returns_to_default() {
    let mut r = rule("app.exe");
    r.schedule.battery = Some(affinity(CoreChoice::Efficient));
    r.cores = Some(affinity(CoreChoice::Performance));
    let mut m = Machine::default();
    m.engine.set_rules(vec![r], Some(&cpu()));
    let apps = [target(1, "app.exe")];
    m.tick(&apps, 1000, Some(false));
    assert_eq!(m.limits[&1].affinity, mask(48));
    m.tick(&apps, 2000, Some(true));
    assert_eq!(m.limits[&1].affinity, mask(15));
}

#[test]
fn separate_lists_switch_complete_rules_for_the_same_process() {
    use argus_core::actions::{IoPriority, MemoryPriority, Priority};
    use argus_core::rules::{PowerValues, RulePower};
    let mut ac = rule("vlc.exe");
    ac.schedule.power = RulePower::PluggedIn;
    ac.priority = Some(Priority::AboveNormal);
    ac.cores = Some(affinity(CoreChoice::Performance));
    let mut battery = rule("VLC.exe");
    battery.schedule.power = RulePower::Battery;
    battery.cores = Some(affinity(CoreChoice::Efficient));
    battery.efficiency = Some(true);
    battery.io_priority = Some(IoPriority::Low);
    battery.memory_priority = Some(MemoryPriority::Low);
    let mut apps = [target(1, "vlc.exe")];
    apps[0].observed = PowerValues {
        priority: Some(Priority::Normal),
        efficiency: Some(false),
        io_priority: Some(IoPriority::Normal),
        memory_priority: Some(MemoryPriority::Normal),
    };
    let mut m = Machine::default();
    m.engine.set_rules(vec![ac, battery], Some(&cpu()));
    m.tick(&apps, 1000, None);
    assert!(m.actions.is_empty());
    m.tick(&apps, 2000, Some(true));
    assert_eq!(m.limits[&1].affinity, mask(15));
    assert_eq!(m.actions[0].priority, Some(Priority::AboveNormal));
    apps[0].observed.priority = Some(Priority::AboveNormal);
    m.tick(&apps, 3000, Some(false));
    m.tick(&apps, 4000, Some(false));
    assert_eq!(m.limits[&1].affinity, mask(48));
    assert_eq!(m.actions.len(), 2);
    assert_eq!(m.actions[1].efficiency, Some(true));
    assert_eq!(m.actions[1].io_priority, Some(IoPriority::Low));
    assert_eq!(m.actions[1].memory_priority, Some(MemoryPriority::Low));
    apps[0].observed.priority = Some(Priority::Idle);
    m.tick(&apps, 5000, Some(true));
    assert_eq!(m.limits[&1].affinity, mask(15));
    assert_eq!(m.actions[2].priority, Some(Priority::AboveNormal));
    assert_eq!(m.actions[2].efficiency, Some(false));
    assert_eq!(m.actions[2].io_priority, Some(IoPriority::Normal));
    assert_eq!(m.actions[2].memory_priority, Some(MemoryPriority::Normal));
}

#[test]
fn leaving_a_battery_only_list_restores_limits_and_preserves_manual_priority() {
    use argus_core::actions::Priority;
    let mut battery = rule("app.exe");
    battery.schedule.power = argus_core::rules::RulePower::Battery;
    battery.cores = Some(affinity(CoreChoice::Efficient));
    battery.priority = Some(Priority::BelowNormal);
    let mut apps = [target(1, "app.exe")];
    apps[0].observed.priority = Some(Priority::Normal);
    let mut m = Machine::default();
    m.engine.set_rules(vec![battery], Some(&cpu()));
    m.tick(&apps, 1000, Some(false));
    apps[0].observed.priority = Some(Priority::BelowNormal);
    m.tick(&apps, 2000, Some(true));
    assert!(m.limits[&1].is_free());
    assert_eq!(m.actions[1].priority, Some(Priority::Normal));
    apps[0].observed.priority = Some(Priority::Normal);
    m.tick(&apps, 3000, Some(false));
    apps[0].observed.priority = Some(Priority::AboveNormal);
    m.tick(&apps, 4000, Some(true));
    assert_eq!(m.actions.len(), 3);
}

#[test]
fn preview_power_overrides_migrate_once_into_full_rules() {
    let mut r = rule("video.exe");
    r.cores = Some(affinity(CoreChoice::Performance));
    r.schedule.battery = Some(affinity(CoreChoice::Efficient));
    r.schedule.seconds = 20;
    let data = serde_json::to_value([r]).unwrap();
    let lists = argus_core::rules::read_rules(data).unwrap();
    assert_eq!(lists.len(), 3);
    assert_eq!(lists[1].cores, lists[0].cores);
    assert_eq!(lists[2].cores, Some(affinity(CoreChoice::Efficient)));
    assert_eq!(lists[2].schedule.seconds, 20);
    assert_ne!(lists[1].id, lists[2].id);
    assert_eq!(
        argus_core::rules::read_rules(serde_json::to_value(&lists).unwrap()).unwrap(),
        lists
    );
}

#[test]
fn only_an_enabled_normal_rule_opts_in() {
    let mut m = Machine::default();
    let mut game = rule("game.exe");
    game.schedule.game = GameMode::Trigger;
    let mut disabled = normal("disabled.exe");
    disabled.enabled = false;
    let mut default = rule("default.exe");
    assert_eq!(default.schedule.game, GameMode::Exempt);
    default.priority = Some(argus_core::actions::Priority::High);
    let on = normal("enabled.exe");
    let json = serde_json::to_value(&on).unwrap();
    assert_eq!(json["schedule"]["game"], "normal");
    assert_eq!(serde_json::from_value::<ProcessRule>(json).unwrap(), on);
    m.engine
        .set_rules(vec![game, disabled, default, on], Some(&cpu()));
    let apps = [
        target(1, "game.exe"),
        target(2, "disabled.exe"),
        target(3, "default.exe"),
        target(4, "enabled.exe"),
        target(5, "unlisted.exe"),
    ];
    m.tick(&apps, 2000, None);
    assert_eq!(m.writes, 1);
    assert_eq!(m.limits[&4].affinity, mask(48));
    assert_eq!(m.actions.len(), 1);
    assert_eq!(
        m.actions[0].priority,
        Some(argus_core::actions::Priority::High)
    );
    m.engine.set_rules(Vec::new(), Some(&cpu()));
    m.tick(&apps, 3000, None);
    assert!(m.limits[&4].is_free());
}

#[test]
fn verification_tracks_later_changes_without_reapplying() {
    use argus_core::actions::{ActionError, Priority};
    use argus_core::rules::{PowerValues, Reading, RuleState};
    let mut m = Machine::default();
    let mut r = rule("game.exe");
    r.priority = Some(Priority::High);
    m.engine.set_rules(vec![r], Some(&cpu()));
    let apps = [target(1, "game.exe")];
    m.tick(&apps, 1000, None);
    for (time, priority, state) in [
        (1000, Some(Priority::High), RuleState::Verified),
        (4000, Some(Priority::Normal), RuleState::Overridden),
        (11000, None, RuleState::Unknown),
        (31000, Some(Priority::High), RuleState::Verified),
        (61000, Some(Priority::Normal), RuleState::Overridden),
    ] {
        m.tick(&apps, time, None);
        m.engine.verify_due(time, |_, _, _| {
            Ok(Reading {
                values: PowerValues {
                    priority,
                    ..Default::default()
                },
                limits: None,
            })
        });
        assert_eq!(m.engine.stats()["game.exe"].live[0].state, state);
        m.engine
            .verify_due(time + 500, |_, _, _| panic!("early check"));
    }
    m.engine
        .verify_due(91000, |_, _, _| Err(ActionError::NotFound));
    assert!(m.engine.stats()["game.exe"].live.is_empty());
    assert_eq!(m.actions.len(), 1);
}

#[test]
fn verification_uses_the_current_power_and_game_phase() {
    use argus_core::rules::{Reading, RulePhase, RulePower, RuleState};
    let mut app = normal("app.exe");
    app.schedule.power = RulePower::PluggedIn;
    app.schedule.seconds = 5;
    app.cores = Some(affinity(CoreChoice::Performance));
    let mut dc = rule("app.exe");
    dc.id = "dc".into();
    dc.schedule.power = RulePower::Battery;
    dc.cores = Some(affinity(CoreChoice::Performance));
    let mut game = rule("game.exe");
    game.schedule.game = GameMode::Trigger;
    let apps = [target(1, "app.exe"), target(2, "game.exe")];
    let mut m = Machine::default();
    m.engine.set_rules(vec![app, dc, game], Some(&cpu()));
    for (at, plugged, count, id, phase, expected) in [
        (2000, true, 1, "app.exe", RulePhase::Launch, 0),
        (6000, true, 1, "app.exe", RulePhase::Normal, 15),
        (7000, true, 2, "app.exe", RulePhase::Gaming, 48),
        (8000, false, 2, "dc", RulePhase::Normal, 15),
        (9000, true, 2, "app.exe", RulePhase::Gaming, 48),
        (10000, true, 1, "app.exe", RulePhase::Normal, 15),
    ] {
        m.tick(&apps[..count], at, Some(plugged));
        let now = m.limits.get(&1).cloned().unwrap_or_default();
        m.engine.verify_due(at, |_, _, _| {
            Ok(Reading {
                limits: Some(now.clone()),
                ..Default::default()
            })
        });
        let stats = m.engine.stats();
        let check = &stats[id].live[0];
        assert_eq!(check.phase, phase);
        assert_eq!(check.state, RuleState::Verified);
        assert_eq!(now.affinity, mask(expected));
    }
}

#[test]
fn denied_partial_and_unconfirmed_settings_have_distinct_states() {
    use argus_core::actions::{ActionError, Priority};
    use argus_core::rules::{PowerValues, Reading, RuleState};
    for (denied, efficiency, state) in [
        (true, None, RuleState::Denied),
        (true, Some(true), RuleState::Partial),
        (false, Some(false), RuleState::Mismatch),
    ] {
        let mut r = rule("game.exe");
        r.priority = Some(Priority::High);
        r.efficiency = Some(true);
        let mut engine = RuleEngine::default();
        engine.set_rules(vec![r], Some(&cpu()));
        engine.apply_snapshot(
            &[target(1, "game.exe")],
            1000,
            None,
            |_, _, _| {
                if denied {
                    Err(ActionError::AccessDenied)
                } else {
                    Ok(RuleOutcome::Applied)
                }
            },
            |_, _, _| unreachable!(),
        );
        engine.verify_due(1000, |_, _, _| {
            Ok(Reading {
                values: PowerValues {
                    priority: Some(Priority::Normal),
                    efficiency,
                    ..Default::default()
                },
                limits: None,
            })
        });
        assert_eq!(engine.stats()["game.exe"].live[0].state, state);
    }
}

#[test]
fn old_settings_need_no_schedule_and_new_choices_round_trip() {
    let mut r = rule("editor.exe");
    let old = serde_json::to_value(&r).unwrap();
    assert!(old.get("schedule").is_none());
    assert_eq!(serde_json::from_value::<ProcessRule>(old).unwrap(), r);
    r.schedule.battery = Some(affinity(CoreChoice::Efficient));
    let new = serde_json::to_value(&r).unwrap();
    assert_eq!(serde_json::from_value::<ProcessRule>(new).unwrap(), r);
}
