//! The settings commands waiting their turn (`admission`), and those that
//! save a group of settings as a whole: the update settings, the background
//! intervals and the process rules.
//!
//! A command for a group carries every setting of it. Made when the change is
//! asked for, while another change to the group still waits, it would carry
//! the group as it was before that change, and undo it once sent. Those
//! commands are made as they are sent instead (`SettingsEdit`), from the
//! settings the commands before them answered with.
//!
//! A quit the host asks for waits for them to be saved (`quit`).

use std::collections::VecDeque;
use std::time::Duration;

use argus_core::rules::ProcessRule;

use crate::app_command::{AppCommand, RequestMeta};
use crate::settings::{Settings, UpdateChannel, UpdateRoute};

/// Makes the command that saves a change to a group of settings, from the
/// settings held as it is sent: none when they hold the change already.
pub(in crate::frontend) type SettingsEdit = Box<dyn FnOnce(&Settings) -> Result<AppCommand, Held>>;

/// What a change finds the settings held as it is sent hold already, so
/// that it saves nothing. Told from those settings rather than from the ones
/// held when it was asked for: a change still waiting before it may make it
/// the same again, or take away what it would repeat (a rule removed and
/// added again).
#[derive(Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Held {
    /// The values asked for.
    Same,
    /// A rule for the same program, by its id: shown in place of a new one.
    Rule(String),
    /// The rule for the program `name`, asked for while a settings command
    /// was in flight: opened now, from the rules the commands before it
    /// answered with (`open_rule`).
    Open(String),
}

/// A settings command waiting for the one in flight to answer.
// Only the few changes made while one is in flight wait here.
#[allow(clippy::large_enum_variant)]
enum Queued {
    /// Made when asked for: it carries only what it changes.
    Command(AppCommand, RequestMeta),
    /// Made as it is sent.
    Edit(SettingsEdit),
}

/// The settings commands waiting for the one in flight to answer, in the
/// order they were asked for (`Desktop::settings_queue`).
#[derive(Default)]
pub(in crate::frontend) struct SettingsQueue(VecDeque<Queued>);

impl SettingsQueue {
    /// A command that waits its turn as it is.
    pub(in crate::frontend) fn push(&mut self, command: AppCommand, meta: RequestMeta) {
        self.0.push_back(Queued::Command(command, meta));
    }

    /// A change to a group of settings, asked for with `held` the settings
    /// held: the command to send at once (or what they hold already), or
    /// none while a settings command is `in_flight`. The change then waits
    /// its turn, and its command is made once the ones before it have
    /// answered (`next`).
    pub(in crate::frontend) fn ask(
        &mut self,
        edit: SettingsEdit,
        held: &Settings,
        in_flight: bool,
    ) -> Option<Result<AppCommand, Held>> {
        if !in_flight {
            return Some(edit(held));
        }
        self.0.push_back(Queued::Edit(edit));
        None
    }

    /// The next command to send, made from `held`: the settings the commands
    /// before it answered with; or what a change finds they hold already.
    pub(in crate::frontend) fn next(
        &mut self,
        held: &Settings,
    ) -> Option<Result<(AppCommand, RequestMeta), Held>> {
        Some(match self.0.pop_front()? {
            Queued::Command(command, meta) => Ok((command, meta)),
            Queued::Edit(edit) => edit(held).map(|command| (command, RequestMeta::default())),
        })
    }

    /// Keep monitor changes already moved here visible over a settings reply
    /// or a failed monitor save, without taking them out of the queue.
    pub(in crate::frontend) fn apply_monitor_patches(&self, settings: &mut Settings) {
        for queued in &self.0 {
            match queued {
                Queued::Command(AppCommand::SetDesktopMonitor(patch), _) => {
                    patch.clone().apply(&mut settings.desktop_monitor);
                }
                Queued::Command(AppCommand::SetTaskbarMonitor(patch), _) => {
                    patch.clone().apply(&mut settings.taskbar_monitor);
                }
                Queued::Command(AppCommand::SetThresholds(patch), _) => {
                    patch.clone().apply(&mut settings.thresholds);
                }
                _ => {}
            }
        }
    }

    /// How many wait their turn.
    pub(in crate::frontend) fn waiting(&self) -> usize {
        self.0.len()
    }
}

/// How long a quit waits for the settings changes made before it.
pub(in crate::frontend) const QUIT_WAIT: Duration = Duration::from_secs(2);

/// What a quit the host asked for does now (`Desktop::quit_when_settled`).
#[derive(Debug, PartialEq, Eq)]
pub(in crate::frontend) enum Quit {
    /// Every settings change made before it has answered.
    Now,
    /// A settings command is in flight, or changes wait their turn.
    Wait,
    /// Waited `QUIT_WAIT` already: quits without them.
    Leave,
}

/// Whether a quit asked for `waited` ago goes now, with a settings command
/// `in_flight` and `waiting` changes still to send. The changes go out only
/// as the commands before them answer, so quitting at once would lose them;
/// a command that takes long (a history folder moving) is not waited out.
pub(in crate::frontend) fn quit(in_flight: bool, waiting: usize, waited: Duration) -> Quit {
    if !in_flight && waiting == 0 {
        Quit::Now
    } else if waited < QUIT_WAIT {
        Quit::Wait
    } else {
        Quit::Leave
    }
}

/// One of the update settings, which a single command saves together.
pub(in crate::frontend) enum UpdateChange {
    Check(bool),
    Channel(UpdateChannel),
    Route(UpdateRoute),
    Proxy(String),
}

/// Saves the update settings with `change` made to them; nothing when they
/// are so already (the proxy typed again, say).
pub(in crate::frontend) fn update_settings(change: UpdateChange) -> SettingsEdit {
    Box::new(move |held: &Settings| {
        let mut check = held.update_check;
        let mut channel = held.update_channel;
        let mut route = held.update_route;
        let mut proxy = held.update_proxy.clone();
        match change {
            UpdateChange::Check(to) => check = to,
            UpdateChange::Channel(to) => channel = to,
            UpdateChange::Route(to) => route = to,
            UpdateChange::Proxy(to) => proxy = to,
        }
        if (check, channel, route, proxy.as_str())
            == (
                held.update_check,
                held.update_channel,
                held.update_route,
                held.update_proxy.as_str(),
            )
        {
            return Err(Held::Same);
        }
        Ok(AppCommand::SetUpdateSettings {
            check,
            channel,
            route,
            proxy,
        })
    })
}

/// Saves the proxy typed in the box; nothing for an empty box. The proxy
/// saved typed again saves nothing either, told as it is sent.
pub(in crate::frontend) fn typed_proxy(typed: &str) -> Option<SettingsEdit> {
    let proxy = typed.trim();
    (!proxy.is_empty()).then(|| update_settings(UpdateChange::Proxy(proxy.to_owned())))
}

/// Saves the CPU power calibration factor typed in the box; nothing for text
/// that is not a number within the allowed range (`settings::power_calibration`).
/// Like other decimal boxes it takes the regional decimal separator and an
/// invariant point (`regional::parse_decimal`). The factor saved typed again
/// saves nothing, told as it is sent.
pub(in crate::frontend) fn typed_power_calibration(typed: &str) -> Option<SettingsEdit> {
    let factor = crate::regional::parse_decimal(typed)? as f32;
    let factor = crate::settings::power_calibration(factor)?;
    Some(power_calibration(factor))
}

/// Saves the CPU power calibration factor; nothing when the settings hold it
/// already.
fn power_calibration(factor: f32) -> SettingsEdit {
    Box::new(move |held: &Settings| {
        if held.power_calibration == factor {
            Err(Held::Same)
        } else {
            Ok(AppCommand::SetPowerCalibration { factor })
        }
    })
}

/// Saves the background intervals with `ms` as how often the data is sampled
/// while the window is `away`: "minimized", or hidden in the tray.
pub(in crate::frontend) fn background_intervals(away: &'static str, ms: u64) -> SettingsEdit {
    Box::new(move |held: &Settings| {
        let mut minimized = held.minimized_interval;
        let mut tray = held.tray_interval;
        if away == "minimized" {
            minimized = ms;
        } else {
            tray = ms;
        }
        Ok(AppCommand::SetBackgroundIntervals { minimized, tray })
    })
}

/// Saves the process rules as `change` changes them.
pub(in crate::frontend) fn rules(
    change: impl FnOnce(&mut Vec<ProcessRule>) + 'static,
) -> SettingsEdit {
    Box::new(move |held: &Settings| {
        let mut rules = held.rules.clone();
        change(&mut rules);
        Ok(AppCommand::SetRules { rules })
    })
}

/// The rule in `rules` for the program `name`, as the rules engine matches
/// names.
pub(in crate::frontend) fn rule_for<'a>(
    rules: &'a [ProcessRule],
    name: &str,
) -> Option<&'a ProcessRule> {
    rules
        .iter()
        .find(|rule| argus_view_logic::model::same_executable_name(&rule.name, name))
}

/// The rule for the program `name` to show at once, in place of adding one
/// for it: none while a settings command is `in_flight`, the rules then
/// being about to change (the program's rule removed, say). Whether the
/// program has one is told as the new one is sent (`add_rule`).
pub(in crate::frontend) fn rule_shown_now<'a>(
    rules: &'a [ProcessRule],
    name: &str,
    in_flight: bool,
) -> Option<&'a ProcessRule> {
    if in_flight {
        None
    } else {
        rule_for(rules, name)
    }
}

/// Opens the rule for the program `name` (`Desktop::add_rule_for`) once the
/// settings commands in flight and waiting before it have answered: the
/// rules are about to change, and only then is it told whether the program
/// has one to show, or whether to add one, asking first for a name many
/// programs share. Saves nothing itself.
pub(in crate::frontend) fn open_rule(name: &str) -> SettingsEdit {
    let name = name.to_owned();
    Box::new(move |_: &Settings| Err(Held::Open(name)))
}

/// Saves the process rules with `rule` added, unless the rules hold one for
/// the same program as it is sent: one asked for before it, or one there
/// already that no change before it took away.
pub(in crate::frontend) fn add_rule(rule: ProcessRule) -> SettingsEdit {
    Box::new(move |held: &Settings| {
        if let Some(kept) = rule_for(&held.rules, &rule.name) {
            return Err(Held::Rule(kept.id.clone()));
        }
        let mut rules = held.rules.clone();
        rules.push(rule);
        Ok(AppCommand::SetRules { rules })
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{
        AppCommand, Held, ProcessRule, QUIT_WAIT, Quit, RequestMeta, Settings, SettingsQueue,
        UpdateChange, UpdateChannel, UpdateRoute, add_rule, background_intervals, quit, rules,
        typed_power_calibration, update_settings,
    };

    /// What the host does with the commands made here: each saves its group
    /// as a whole.
    fn carry_out(settings: &mut Settings, command: AppCommand) {
        match command {
            AppCommand::SetUpdateSettings {
                check,
                channel,
                route,
                proxy,
            } => {
                settings.update_check = check;
                settings.update_channel = channel;
                settings.update_route = route;
                settings.update_proxy = proxy;
            }
            AppCommand::SetBackgroundIntervals { minimized, tray } => {
                settings.minimized_interval = minimized;
                settings.tray_interval = tray;
            }
            AppCommand::SetRules { rules } => settings.rules = rules,
            AppCommand::SetCloseToTray { enabled } => settings.close_to_tray = enabled,
            _ => unreachable!("not a command these tests make"),
        }
    }

    /// The settings command in flight (the history moving, say) has
    /// answered: those waiting are sent one by one, each once the one before
    /// has answered with the settings it saved. Returns what the changes
    /// that sent nothing found held already.
    fn answered(queue: &mut SettingsQueue, held: &mut Settings) -> Vec<super::Held> {
        let mut found = Vec::new();
        while let Some(next) = queue.next(held) {
            match next {
                Ok((command, _)) => carry_out(held, command),
                Err(already) => found.push(already),
            }
        }
        found
    }

    fn rule(id: &str, name: &str) -> ProcessRule {
        ProcessRule {
            id: id.into(),
            name: name.into(),
            enabled: true,
            efficiency: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn changes_to_one_group_that_wait_together_all_last() {
        let mut held = Settings::default();
        let mut queue = SettingsQueue::default();
        for edit in [
            update_settings(UpdateChange::Channel(UpdateChannel::Beta)),
            update_settings(UpdateChange::Route(UpdateRoute::Direct)),
            background_intervals("minimized", 10_000),
            background_intervals("tray", 30_000),
        ] {
            assert!(queue.ask(edit, &held, true).is_none());
        }
        answered(&mut queue, &mut held);
        assert_eq!(
            (held.update_channel, held.update_route),
            (UpdateChannel::Beta, UpdateRoute::Direct)
        );
        assert_eq!(
            (held.minimized_interval, held.tray_interval),
            (10_000, 30_000)
        );
    }

    #[test]
    fn rule_changes_that_wait_together_all_last() {
        let mut held = Settings {
            rules: vec![rule("a", "a.exe"), rule("b", "b.exe"), rule("c", "c.exe")],
            ..Settings::default()
        };
        let mut queue = SettingsQueue::default();
        let edits = [
            rules(|rules| rules[0].enabled = false),
            rules(|rules| {
                for rule in rules.iter_mut().filter(|rule| rule.id == "b") {
                    rule.enabled = false;
                }
            }),
            rules(|rules| rules.retain(|rule| rule.id != "c")),
            add_rule(rule("d", "d.exe")),
            // The same program again, asked for before the first was saved.
            add_rule(rule("e", "D.EXE")),
        ];
        for edit in edits {
            assert!(queue.ask(edit, &held, true).is_none());
        }
        // The second shows the first in its place.
        assert_eq!(
            answered(&mut queue, &mut held),
            [super::Held::Rule("d".into())]
        );
        let left = held
            .rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.enabled))
            .collect::<Vec<_>>();
        assert_eq!(left, [("a", false), ("b", false), ("d", true)]);
    }

    /// A rule removed while another settings command is in flight, and one
    /// for the same program added at once: the program has a rule as the
    /// addition is asked for, none as it is sent, so the new rule is saved.
    /// With nothing in flight, a rule for a program that has one shows it.
    #[test]
    fn a_rule_removed_and_added_again_is_saved() {
        let mut held = Settings {
            rules: vec![rule("a", "a.exe")],
            ..Settings::default()
        };
        let mut queue = SettingsQueue::default();
        let removed = rules(|rules| rules.retain(|rule| rule.id != "a"));
        assert!(queue.ask(removed, &held, true).is_none());
        // Asked for with the removal waiting: no rule is shown in its place.
        assert!(super::rule_shown_now(&held.rules, "A.exe", true).is_none());
        assert!(
            queue
                .ask(add_rule(rule("a2", "A.exe")), &held, true)
                .is_none()
        );
        assert!(answered(&mut queue, &mut held).is_empty());
        let left = held
            .rules
            .iter()
            .map(|rule| (rule.id.as_str(), rule.name.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(left, [("a2", "A.exe")]);
        let shown = super::rule_shown_now(&held.rules, "a.exe", false);
        assert_eq!(shown.map(|rule| rule.id.as_str()), Some("a2"));
        assert!(matches!(
            queue.ask(add_rule(rule("a3", "a.exe")), &held, false),
            Some(Err(super::Held::Rule(id))) if id == "a2"
        ));
    }

    /// The rule for node.exe, a name many programs share, opened from the
    /// process list while an unrelated settings command is in flight: nothing
    /// is added, and nothing asked, before that command has answered. Then
    /// the rule node.exe has is looked for in the rules it answered with, and
    /// shown, without asking whether to add one.
    #[test]
    fn a_rule_opened_while_another_command_is_in_flight_is_looked_for_first() {
        let mut held = Settings {
            rules: vec![rule("n", "node.exe")],
            ..Settings::default()
        };
        let mut queue = SettingsQueue::default();
        assert!(
            queue
                .ask(super::open_rule("Node.exe"), &held, true)
                .is_none()
        );
        // The command in flight answered: closing to the tray turned off.
        carry_out(&mut held, AppCommand::SetCloseToTray { enabled: false });
        let Some(Err(super::Held::Open(name))) = queue.next(&held) else {
            panic!("the rule is opened, nothing saved");
        };
        // `Desktop::add_rule_for` looks for it with nothing in flight now.
        let found = super::rule_for(&held.rules, &name);
        assert_eq!(found.map(|rule| rule.id.as_str()), Some("n"));
        assert!(queue.next(&held).is_none());
        assert_eq!(held.rules.len(), 1);
    }

    /// The saved proxy A, then B typed while another settings command is in
    /// flight, and A again: A is the proxy held as it is typed, not the one
    /// held as it is sent after B, so it is saved. With nothing in flight,
    /// the saved proxy typed again saves nothing.
    #[test]
    fn the_proxy_typed_back_is_saved_after_another() {
        let saved = "http://proxy-a.example:8080";
        let mut held = Settings {
            update_proxy: saved.into(),
            ..Settings::default()
        };
        let mut queue = SettingsQueue::default();
        assert!(super::typed_proxy("  ").is_none());
        let again = super::typed_proxy(saved).unwrap();
        assert!(matches!(
            queue.ask(again, &held, false),
            Some(Err(super::Held::Same))
        ));
        for typed in ["http://proxy-b.example:8080", saved] {
            let edit = super::typed_proxy(typed).unwrap();
            assert!(queue.ask(edit, &held, true).is_none());
        }
        assert!(answered(&mut queue, &mut held).is_empty());
        assert_eq!(held.update_proxy, saved);
    }

    /// A change that failed changed nothing held: the one after it saves its
    /// own change alone.
    #[test]
    fn a_change_after_one_that_failed_takes_none_of_it_along() {
        let mut held = Settings::default();
        let mut queue = SettingsQueue::default();
        let first = queue.ask(
            update_settings(UpdateChange::Channel(UpdateChannel::Beta)),
            &held,
            false,
        );
        assert!(matches!(
            first,
            Some(Ok(AppCommand::SetUpdateSettings { .. }))
        ));
        assert!(
            queue
                .ask(
                    update_settings(UpdateChange::Route(UpdateRoute::Direct)),
                    &held,
                    true
                )
                .is_none()
        );
        answered(&mut queue, &mut held);
        assert_eq!(
            (held.update_channel, held.update_route),
            (UpdateChannel::Stable, UpdateRoute::Direct)
        );
    }

    /// Commands made when asked for and changes made as they are sent keep
    /// the order they were asked for in.
    #[test]
    fn waiting_commands_go_in_the_order_asked() {
        let held = Settings::default();
        let mut queue = SettingsQueue::default();
        queue.push(
            AppCommand::SetCloseToTray { enabled: false },
            RequestMeta::default(),
        );
        assert!(
            queue
                .ask(background_intervals("tray", 30_000), &held, true)
                .is_none()
        );
        queue.push(
            AppCommand::SetCloseToTray { enabled: true },
            RequestMeta::default(),
        );
        let mut sent = Vec::new();
        while let Some(next) = queue.next(&held) {
            sent.push(next.unwrap().0.command_name());
        }
        assert_eq!(
            sent,
            [
                "set_close_to_tray",
                "set_background_intervals",
                "set_close_to_tray"
            ]
        );
    }

    #[test]
    fn queued_threshold_is_visible_when_editing_the_other_limit() {
        use crate::settings::{Limit, ThresholdsPatch};

        let mut held = Settings::default();
        let mut queue = SettingsQueue::default();
        let high = Limit {
            high: Some(75.),
            ..Default::default()
        };
        queue.push(
            AppCommand::SetThresholds(ThresholdsPatch {
                limits: [("cpu".to_owned(), Some(high))].into(),
                ..Default::default()
            }),
            RequestMeta::default(),
        );
        queue.apply_monitor_patches(&mut held);
        let next = Limit {
            critical: Some(95.),
            ..held.thresholds.0["cpu"]
        };
        assert_eq!(next.high, Some(75.));
        assert_eq!(queue.waiting(), 1);
    }

    #[test]
    fn queued_monitor_patches_survive_rollback_in_order() {
        use crate::settings::{DesktopMonitorPatch, TaskbarMonitorPatch};

        let mut held = Settings::default();
        let mut queue = SettingsQueue::default();
        for color in ["#112233", "#445566"] {
            queue.push(
                AppCommand::SetTaskbarMonitor(TaskbarMonitorPatch {
                    value_color: Some(color.into()),
                    ..Default::default()
                }),
                RequestMeta::default(),
            );
        }
        queue.push(
            AppCommand::SetDesktopMonitor(DesktopMonitorPatch {
                value_color: Some("#778899".into()),
                ..Default::default()
            }),
            RequestMeta::default(),
        );
        queue.apply_monitor_patches(&mut held);
        assert_eq!(held.taskbar_monitor.value_color, "#445566");
        assert_eq!(held.desktop_monitor.value_color, "#778899");
        assert_eq!(queue.waiting(), 3);

        // A newer patch still in the monitor queue wins over both.
        TaskbarMonitorPatch {
            value_color: Some("#AABBCC".into()),
            ..Default::default()
        }
        .apply(&mut held.taskbar_monitor);
        assert_eq!(held.taskbar_monitor.value_color, "#AABBCC");

        // With no newer patches, the restored host value stays restored.
        let mut restored = Settings::default();
        let baseline = restored.taskbar_monitor.value_color.clone();
        SettingsQueue::default().apply_monitor_patches(&mut restored);
        assert_eq!(restored.taskbar_monitor.value_color, baseline);
    }

    /// A quit waits while the settings changes made before it are saved: the
    /// command in flight, then those that waited their turn. A command that
    /// takes long (a history folder moving) holds it back no longer than
    /// `QUIT_WAIT`.
    #[test]
    fn a_quit_waits_for_the_settings_asked_for_before_it() {
        let held = Settings::default();
        let mut queue = SettingsQueue::default();
        assert_eq!(quit(false, queue.waiting(), Duration::ZERO), Quit::Now);
        // Turning update checks off while another settings command is in
        // flight: the change waits its turn.
        assert!(
            queue
                .ask(update_settings(UpdateChange::Check(false)), &held, true)
                .is_none()
        );
        assert_eq!(quit(true, queue.waiting(), Duration::ZERO), Quit::Wait);
        // The command in flight answered, and the change went out in turn.
        assert!(queue.next(&held).is_some());
        assert_eq!(quit(true, queue.waiting(), QUIT_WAIT / 2), Quit::Wait);
        assert_eq!(quit(false, queue.waiting(), QUIT_WAIT / 2), Quit::Now);
        assert_eq!(quit(true, queue.waiting(), QUIT_WAIT), Quit::Leave);
    }

    /// The factor typed in the calibration box: a number in the allowed
    /// range, rounded to two decimals; nothing for anything else, and the
    /// factor the settings hold already asks to save nothing.
    #[test]
    fn typed_power_calibration_is_used_within_its_bounds() {
        let held = Settings::default();
        let saved = |text: &str| -> Option<f32> {
            let edit = typed_power_calibration(text)?;
            match edit(&held) {
                Ok(AppCommand::SetPowerCalibration { factor }) => Some(factor),
                Err(Held::Same) => Some(held.power_calibration),
                _ => panic!("not a calibration command"),
            }
        };
        assert_eq!(saved("2"), Some(2.0));
        assert_eq!(saved(" 1.5 "), Some(1.5));
        assert_eq!(saved("１．５"), Some(1.5));
        assert_eq!(saved("1"), Some(1.0));
        assert_eq!(saved("10"), Some(10.0));
        assert_eq!(saved("0.1"), Some(0.1));
        assert_eq!(saved("2.004"), Some(2.0));
        assert_eq!(saved("0.09"), None);
        assert_eq!(saved("10.5"), None);
        assert_eq!(saved(""), None);
        assert_eq!(saved("abc"), None);
        assert_eq!(saved("NaN"), None);
        assert_eq!(saved("inf"), None);
    }
}
