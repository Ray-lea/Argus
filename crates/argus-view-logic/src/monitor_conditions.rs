//! Conditional display of monitor readings: a reading shows only while its
//! condition holds, judged by the battery state of the latest snapshot.
//!
//! Conditions are checked when a monitor draws its live readings, never in
//! the settings or the editor preview, so a reading that is hidden right now
//! can still be inspected and changed.

use std::collections::BTreeMap;

use argus_core::Snapshot;
use argus_core::monitors::{DesktopMonitor, MonitorGroup, Reading, ShowCondition, TaskbarMonitor};

/// Whether `condition` holds in `snapshot`.
pub fn passes(condition: ShowCondition, snapshot: Option<&Snapshot>) -> bool {
    let Some(snapshot) = snapshot else {
        return false;
    };
    let batteries = &snapshot.hardware.batteries;
    match condition {
        ShowCondition::Charging => batteries.iter().any(|battery| battery.state == "charging"),
        ShowCondition::Discharging => batteries
            .iter()
            .any(|battery| battery.state == "discharging"),
        ShowCondition::BatteryActive => batteries
            .iter()
            .any(|battery| matches!(battery.state, "charging" | "discharging")),
        ShowCondition::PluggedIn => batteries.iter().any(|battery| battery.plugged_in),
        ShowCondition::OnBattery => {
            !batteries.is_empty() && batteries.iter().all(|battery| !battery.plugged_in)
        }
    }
}

/// The condition kept for `reading`: the one of the whole pair it is a rate
/// of, or else one kept for the reading itself.
fn condition_for(
    conditions: &BTreeMap<String, ShowCondition>,
    reading: &Reading,
) -> Option<ShowCondition> {
    conditions
        .get(&reading.whole().text())
        .or_else(|| conditions.get(&reading.text()))
        .copied()
}

/// `readings` and `groups` with only those readings whose condition holds in
/// `snapshot`, with empty hand-made groups taken out. Readings keep the shape
/// they were shown in: a pair's halves stay halves when split apart.
fn visible_parts(
    readings: &[Reading],
    groups: &[MonitorGroup],
    conditions: &BTreeMap<String, ShowCondition>,
    snapshot: Option<&Snapshot>,
) -> (Vec<Reading>, Vec<MonitorGroup>) {
    if conditions.is_empty() {
        return (readings.to_vec(), groups.to_vec());
    }
    let shown = |reading: &Reading| match condition_for(conditions, reading) {
        Some(condition) => passes(condition, snapshot),
        None => true,
    };
    let metrics = readings
        .iter()
        .filter(|reading| shown(reading))
        .cloned()
        .collect();
    let groups = groups
        .iter()
        .filter_map(|group| {
            let readings: Vec<Reading> = group
                .readings
                .iter()
                .filter(|reading| shown(reading))
                .cloned()
                .collect();
            (!readings.is_empty()).then(|| MonitorGroup {
                id: group.id.clone(),
                readings,
            })
        })
        .collect();
    (metrics, groups)
}

/// A copy of `settings` with only the readings that meet their conditions in
/// `snapshot`: for drawing the desktop monitor, leaving its saved settings
/// and editor preview untouched.
pub fn visible_desktop(settings: &DesktopMonitor, snapshot: Option<&Snapshot>) -> DesktopMonitor {
    if settings.conditions.is_empty() {
        return settings.clone();
    }
    let (metrics, groups) = visible_parts(
        &settings.readings(),
        &settings.groups,
        &settings.conditions,
        snapshot,
    );
    DesktopMonitor {
        metrics,
        groups,
        ..settings.clone()
    }
}

/// As `visible_desktop`, for the taskbar monitor.
pub fn visible_taskbar(settings: &TaskbarMonitor, snapshot: Option<&Snapshot>) -> TaskbarMonitor {
    if settings.conditions.is_empty() {
        return settings.clone();
    }
    let (metrics, groups) = visible_parts(
        &settings.readings(),
        &settings.groups,
        &settings.conditions,
        snapshot,
    );
    TaskbarMonitor {
        metrics,
        groups,
        ..settings.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{passes, visible_desktop, visible_taskbar};
    use argus_core::Snapshot;
    use argus_core::hardware::{BatteryInfo, BatteryStats, Hardware};
    use argus_core::monitors::{
        DesktopMonitor, Metric, MonitorGroup, Reading, ShowCondition, TaskbarMonitor,
    };
    use std::collections::BTreeMap;

    fn battery(state: &'static str, plugged_in: bool, percent: f32) -> BatteryStats {
        BatteryStats {
            info: BatteryInfo::default().into(),
            state,
            plugged_in,
            percent,
            ..Default::default()
        }
    }

    fn snapshot(states: &[(&'static str, bool, f32)]) -> Snapshot {
        Snapshot {
            hardware: Hardware {
                batteries: states
                    .iter()
                    .map(|(state, plugged, percent)| battery(state, *plugged, *percent))
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn battery_active_hides_only_when_plugged_in_and_full() {
        let full = Some(snapshot(&[("full", true, 100.)]));
        let charging = Some(snapshot(&[("charging", true, 64.)]));
        let discharging = Some(snapshot(&[("discharging", false, 63.)]));
        let idle = Some(snapshot(&[("idle", true, 80.)]));
        let condition = ShowCondition::BatteryActive;

        assert!(!passes(condition, full.as_ref()));
        assert!(!passes(condition, idle.as_ref()));
        assert!(passes(condition, charging.as_ref()));
        assert!(passes(condition, discharging.as_ref()));
        assert!(!passes(condition, None));
    }

    #[test]
    fn charging_and_discharging_are_distinct() {
        let charging = Some(snapshot(&[("charging", true, 50.)]));
        let discharging = Some(snapshot(&[("discharging", false, 49.)]));
        assert!(passes(ShowCondition::Charging, charging.as_ref()));
        assert!(!passes(ShowCondition::Charging, discharging.as_ref()));
        assert!(passes(ShowCondition::Discharging, discharging.as_ref()));
        assert!(!passes(ShowCondition::Discharging, charging.as_ref()));
    }

    #[test]
    fn power_conditions_need_a_battery() {
        let desktop = Some(snapshot(&[]));
        let ac = Some(snapshot(&[("full", true, 100.)]));
        let dc = Some(snapshot(&[("discharging", false, 40.)]));
        assert!(!passes(ShowCondition::PluggedIn, desktop.as_ref()));
        assert!(!passes(ShowCondition::OnBattery, desktop.as_ref()));
        assert!(passes(ShowCondition::PluggedIn, ac.as_ref()));
        assert!(!passes(ShowCondition::OnBattery, ac.as_ref()));
        assert!(passes(ShowCondition::OnBattery, dc.as_ref()));
        assert!(!passes(ShowCondition::PluggedIn, dc.as_ref()));
    }

    #[test]
    fn hidden_readings_disappear_from_both_monitors_and_their_groups() {
        let sample = snapshot(&[("full", true, 100.)]);
        let mut conditions = BTreeMap::new();
        conditions.insert("battery".into(), ShowCondition::BatteryActive);
        conditions.insert("cpu".into(), ShowCondition::Charging);

        let mut desktop = DesktopMonitor::default();
        desktop.metrics = [Metric::Cpu, Metric::Battery, Metric::Memory]
            .map(Reading::from)
            .to_vec();
        desktop.conditions = conditions.clone();
        let visible = visible_desktop(&desktop, Some(&sample));
        assert_eq!(visible.readings(), vec![Reading::from(Metric::Memory)]);
        // The saved settings stay complete so the reading can come back.
        assert_eq!(desktop.metrics.len(), 3);

        let mut taskbar = TaskbarMonitor::default();
        taskbar.metrics = desktop.metrics.clone();
        taskbar.conditions = conditions;
        taskbar.groups = vec![
            MonitorGroup::new("cpu", vec![Reading::from(Metric::Cpu)]),
            MonitorGroup::new("other", vec![Reading::from(Metric::Battery)]),
            MonitorGroup::new("memory", vec![Reading::from(Metric::Memory)]),
        ];
        let visible = visible_taskbar(&taskbar, Some(&sample));
        assert_eq!(visible.readings(), vec![Reading::from(Metric::Memory)]);
        assert_eq!(visible.groups.len(), 1);
        assert_eq!(visible.groups[0].id, "memory");
    }

    #[test]
    fn conditions_survive_a_settings_round_trip() {
        let mut settings = TaskbarMonitor::default();
        settings
            .conditions
            .insert("battery".into(), ShowCondition::BatteryActive);
        settings
            .conditions
            .insert("cpu".into(), ShowCondition::PluggedIn);
        settings.sanitize();
        let json = serde_json::to_string(&settings).unwrap();
        let back: TaskbarMonitor = serde_json::from_str(&json).unwrap();
        assert_eq!(back.conditions, settings.conditions);
    }

    #[test]
    fn a_pair_condition_covers_both_rates_kept_apart() {
        let charging = snapshot(&[("charging", true, 50.)]);
        let full = snapshot(&[("full", true, 100.)]);
        let half = |text: &str| Reading::parse(text).unwrap();
        let mut taskbar = TaskbarMonitor::default();
        taskbar.metrics = vec![Reading::from(Metric::Cpu), Reading::from(Metric::Network)];
        taskbar.groups = vec![
            MonitorGroup::new("cpu", vec![Reading::from(Metric::Cpu)]),
            MonitorGroup::new("sent", vec![half("out:network")]),
            MonitorGroup::new("got", vec![half("in:network")]),
        ];
        taskbar
            .conditions
            .insert("network".into(), ShowCondition::Charging);

        let visible = visible_taskbar(&taskbar, Some(&charging));
        assert_eq!(visible.readings().len(), 3);
        assert_eq!(visible.groups.len(), 3);
        assert_eq!(visible.groups[1].readings, vec![half("out:network")]);

        let visible = visible_taskbar(&taskbar, Some(&full));
        assert_eq!(visible.readings(), vec![Reading::from(Metric::Cpu)]);
        assert_eq!(visible.groups.len(), 1);
        assert_eq!(visible.groups[0].id, "cpu");
    }
}
